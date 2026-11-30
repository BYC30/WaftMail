use once_cell::sync::Lazy;
use regex::Regex;
use std::collections::BTreeSet;

#[derive(serde::Deserialize)]
struct Vendor {
    name: String,
    #[serde(with = "serde_regex")]
    host: Regex,
    #[serde(with = "serde_regex")]
    path: Regex,
}

#[derive(serde::Deserialize)]
#[serde(rename_all = "camelCase")]
struct TrackerRules {
    #[serde(with = "serde_regex")]
    tiny_dimension: Regex,
    vendors: Vec<Vendor>,
}

static RULES: Lazy<TrackerRules> = Lazy::new(|| {
    serde_json::from_str(include_str!("../../src/lib/trackerRules.json"))
        .expect("valid bundled tracker rules")
});

fn image_url(raw: &str) -> Option<url::Url> {
    let raw = raw.trim();
    let url = if raw.starts_with("//") {
        url::Url::parse(&format!("https:{raw}"))
    } else {
        url::Url::parse(raw)
    }
    .ok()?;
    matches!(url.scheme(), "http" | "https").then_some(url)
}

#[derive(Debug, Clone)]
pub struct TrackerScanResult {
    pub count: i64,
    pub vendors: Vec<String>,
}

pub fn scan_trackers(html: &str) -> TrackerScanResult {
    let mut vendors = BTreeSet::new();
    let mut count = 0;
    if html.as_bytes().contains(&b'<') {
        let doc = dom_query::Document::from(html);
        for element in doc.select("img, picture source[srcset]").iter() {
            let src = element.attr_or("src", "");
            let srcset = element.attr_or("srcset", "");
            let urls = std::iter::once(src.as_ref()).chain(
                srcset
                    .split(',')
                    .filter_map(|c| c.split_whitespace().next()),
            );
            let mut external = false;
            let mut matched = false;
            for url in urls.filter_map(image_url) {
                external = true;
                if let Some(rule) = RULES.vendors.iter().find(|r| {
                    r.host
                        .is_match(url.host_str().unwrap_or("").trim_end_matches('.'))
                        && r.path.is_match(url.path())
                }) {
                    vendors.insert(rule.name.clone());
                    matched = true;
                }
            }
            let tiny = ["width", "height"].iter().all(|attr| {
                RULES
                    .tiny_dimension
                    .is_match(&element.attr_or(attr, "").trim().to_ascii_lowercase())
            });
            if external && tiny && !matched {
                vendors.insert("微型远程图片".to_owned());
            }
            if matched || (external && tiny) {
                count += 1;
            }
        }
    }
    TrackerScanResult {
        count,
        vendors: vendors.into_iter().collect(),
    }
}

static OTP_CONTEXT_RE: Lazy<Regex> = Lazy::new(|| {
    Regex::new(
        r"(?i)(?:\b(?:verif(?:y|ication)|one[- ]time|otp|pass\s?code|security code|2fa|two-factor|login code|auth(?:entication)? code)\b|验证码|动态码|校验码|安全码|登录码|一次性密码)",
    )
    .unwrap()
});

static OTP_CODE_NEAR_RE: Lazy<Regex> = Lazy::new(|| {
    Regex::new(
        r"(?i)(?:code|otp|passcode|pin|验证码|动态码|校验码|安全码)\s*(?:is|为|是|:|：)?\s*[\r\n\s]*([0-9]{4,8})\b",
    )
    .unwrap()
});

static OTP_STANDALONE_RE: Lazy<Regex> =
    Lazy::new(|| Regex::new(r"\b([0-9]{6}|[0-9]{4})\b").unwrap());

pub fn extract_otp_code(subject: &str, text_body: &str) -> Option<String> {
    let combined = format!("{subject}\n{text_body}");
    if !OTP_CONTEXT_RE.is_match(&combined) {
        return None;
    }

    if let Some(caps) = OTP_CODE_NEAR_RE.captures(&combined) {
        if let Some(code) = caps.get(1) {
            return Some(code.as_str().to_string());
        }
    }

    // Fallback: look for a standalone 6-digit code in subject or first 500 chars
    let prefix: String = combined.chars().take(600).collect();
    for caps in OTP_STANDALONE_RE.captures_iter(&prefix) {
        if let Some(m) = caps.get(1) {
            let val = m.as_str();
            // Avoid matching common years like 2024..2029 as 4-digit OTP
            if !(val.len() == 4 && val.starts_with("20")) {
                return Some(val.to_string());
            }
        }
    }
    None
}

fn is_cjk(c: char) -> bool {
    matches!(
        c as u32,
        0x4E00..=0x9FFF | 0x3400..=0x4DBF | 0xF900..=0xFAFF
    )
}

/// Expands text with CJK character bigrams & unigrams so SQLite FTS5 `unicode61`
/// matches Chinese substrings accurately alongside Latin prefix search.
pub fn tokenize_for_fts(input: &str) -> String {
    let mut out = String::with_capacity(input.len() + 64);
    out.push_str(input);

    let mut cjk_run: Vec<char> = Vec::new();
    let flush_cjk = |run: &mut Vec<char>, buf: &mut String| {
        if run.is_empty() {
            return;
        }
        buf.push(' ');
        if run.len() == 1 {
            buf.push(run[0]);
        } else {
            for w in run.windows(2) {
                buf.push(w[0]);
                buf.push(w[1]);
                buf.push(' ');
            }
        }
        run.clear();
    };

    for ch in input.chars() {
        if is_cjk(ch) {
            cjk_run.push(ch);
        } else {
            flush_cjk(&mut cjk_run, &mut out);
        }
    }
    flush_cjk(&mut cjk_run, &mut out);
    out
}

/// Formats an FTS5 MATCH query with CJK bigram expansion & prefix matching for Latin tokens.
pub fn build_fts_query(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return String::new();
    }

    let mut clauses: Vec<String> = Vec::new();
    let mut ascii_buf = String::new();
    let mut cjk_run: Vec<char> = Vec::new();

    let flush_ascii = |buf: &mut String, out: &mut Vec<String>| {
        if !buf.is_empty() {
            let clean: String = buf
                .chars()
                .filter(|c| c.is_alphanumeric() || *c == '_' || *c == '-' || *c == '@' || *c == '.')
                .collect();
            if !clean.is_empty() {
                if clean.contains('@') || clean.contains('.') || clean.contains('-') {
                    out.push(format!("\"{}\"", clean.replace('"', "")));
                } else {
                    out.push(format!("{clean}*"));
                }
            }
            buf.clear();
        }
    };

    let flush_cjk = |run: &mut Vec<char>, out: &mut Vec<String>| {
        if run.is_empty() {
            return;
        }
        if run.len() == 1 {
            out.push(run[0].to_string());
        } else {
            for w in run.windows(2) {
                let mut bigram = String::new();
                bigram.push(w[0]);
                bigram.push(w[1]);
                out.push(bigram);
            }
        }
        run.clear();
    };

    for ch in trimmed.chars() {
        if is_cjk(ch) {
            flush_ascii(&mut ascii_buf, &mut clauses);
            cjk_run.push(ch);
        } else if ch.is_whitespace() {
            flush_ascii(&mut ascii_buf, &mut clauses);
            flush_cjk(&mut cjk_run, &mut clauses);
        } else {
            flush_cjk(&mut cjk_run, &mut clauses);
            ascii_buf.push(ch);
        }
    }
    flush_ascii(&mut ascii_buf, &mut clauses);
    flush_cjk(&mut cjk_run, &mut clauses);

    clauses.join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ordinary_images_and_tracking_links_do_not_count_as_pixels() {
        let html = r#"<img src="https://cdn.example.invalid/logo.png" width="160" height="40">
            <img src="https://cdn.example.invalid/banner.jpg" width="600" height="120">
            <img src="https://cdn.example.invalid/divider" width="1" height="60">
            <img src="https://cdn.example.invalid/chart" width="1%" height="1%">
            <a href="https://awstrack.me/news">Newsletter</a>"#;
        assert_eq!(scan_trackers(html).count, 0);
        assert_eq!(scan_trackers("<img src='https://img.example.invalid/p' width='1' height='1'>").count, 1);
    }

    #[test]
    fn detects_multiple_tracker_vendors() {
        let html = r#"
            <html><body>
              <img src="https://t.hubspotemail.net/e2t/o/abc" width="1" height="1" />
              <img src="https://email.mg1.substack.com/o/def" />
              <img src="https://example.com/pixel.png" width="1" height="1" />
              <img src="https://cdn.example.com/hero.jpg" width="600" height="300" />
            </body></html>
        "#;
        let res = scan_trackers(html);
        assert_eq!(res.count, 3);
        assert!(res.vendors.contains(&"HubSpot".to_string()));
        assert!(res.vendors.contains(&"Substack".to_string()));
        assert!(res.vendors.contains(&"微型远程图片".to_string()));
    }

    #[test]
    fn extracts_english_and_chinese_otp() {
        assert_eq!(
            extract_otp_code(
                "Your GitHub verification code",
                "Your one-time verification code is 492817."
            ),
            Some("492817".to_string())
        );
        assert_eq!(
            extract_otp_code(
                "【waftmail】登录验证码",
                "您正在登录，验证码为：849201，5分钟内有效。"
            ),
            Some("849201".to_string())
        );
        assert_eq!(
            extract_otp_code("2026 Q4 Roadmap", "Meeting at 14:00 in room 302."),
            None
        );
    }
}
