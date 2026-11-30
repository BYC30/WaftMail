use keyring::Entry;
use serde::{Deserialize, Serialize};

const SERVICE_NAME: &str = "app.waftmail.desktop";
pub fn ai_endpoint(base: &str) -> Result<url::Url, String> {
    let url = url::Url::parse(base.trim()).map_err(|_| "AI 服务地址无效")?;
    if !url.username().is_empty()
        || url.password().is_some()
        || url.query().is_some()
        || url.fragment().is_some()
        || url.host().is_none()
        || !(url.scheme() == "https" || url.scheme() == "http" && loopback(&url))
    {
        return Err("AI 服务需使用 HTTPS，本机服务可使用 HTTP".into());
    }
    Ok(url)
}

fn loopback(url: &url::Url) -> bool {
    match url.host() {
        Some(url::Host::Domain("localhost")) => true,
        Some(url::Host::Ipv4(ip)) => ip.is_loopback(),
        Some(url::Host::Ipv6(ip)) => ip.is_loopback(),
        _ => false,
    }
}

pub fn local_ai(base: &str) -> bool {
    ai_endpoint(base).is_ok_and(|u| loopback(&u))
}

fn ai_entry(provider: &str, base: &str) -> Result<Entry, String> {
    use sha2::{Digest, Sha256};
    let parsed = ai_endpoint(base)?;
    let canonical = parsed
        .as_str()
        .trim_end_matches('/')
        .trim_end_matches("/chat/completions");
    let id = format!(
        "ai:{:x}",
        Sha256::digest(format!("{provider}\\n{canonical}").as_bytes())
    );
    Entry::new(SERVICE_NAME, &id).map_err(|e| e.to_string())
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AccountSecret {
    pub password: Option<String>,
    pub access_token: Option<String>,
    pub refresh_token: Option<String>,
    pub expires_at: Option<i64>,
    pub client_id: Option<String>,
}

pub fn save_secret(account_id: &str, secret: &AccountSecret) -> Result<(), String> {
    let entry = Entry::new(SERVICE_NAME, account_id)
        .map_err(|e| format!("Keychain init failed: {e}"))?;
    let json = serde_json::to_string(secret).map_err(|e| e.to_string())?;
    entry
        .set_password(&json)
        .map_err(|e| format!("Failed to store credential in Keychain: {e}"))
}

pub fn load_secret(account_id: &str) -> Result<AccountSecret, String> {
    let entry = Entry::new(SERVICE_NAME, account_id)
        .map_err(|e| format!("Keychain init failed: {e}"))?;
    let json = entry
        .get_password()
        .map_err(|e| format!("Credential not found in Keychain: {e}"))?;
    serde_json::from_str(&json).map_err(|e| format!("Corrupted credential payload: {e}"))
}

pub fn delete_secret(account_id: &str) -> Result<(), String> {
    let entry = Entry::new(SERVICE_NAME, account_id)
        .map_err(|e| format!("Keychain init failed: {e}"))?;
    match entry.delete_credential() {
        Ok(()) => Ok(()),
        Err(keyring::Error::NoEntry) => Ok(()),
        Err(e) => Err(format!("Failed to delete Keychain credential: {e}")),
    }
}

pub fn save_ai_api_key(provider: &str, base: &str, api_key: &str) -> Result<(), String> {
    let entry = ai_entry(provider, base)?;
    entry
        .set_password(api_key)
        .map_err(|e| format!("Failed to store AI API key in Keychain: {e}"))
}

pub fn load_ai_api_key(provider: &str, base: &str) -> Option<String> {
    let entry = ai_entry(provider, base).ok()?;
    entry
        .get_password()
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
}

pub fn delete_ai_api_key(provider: &str, base: &str) -> Result<(), String> {
    let entry = ai_entry(provider, base)?;
    match entry.delete_credential() {
        Ok(()) => Ok(()),
        Err(keyring::Error::NoEntry) => Ok(()),
        Err(e) => Err(format!("Failed to delete AI API key: {e}")),
    }
}

fn translation_entry(provider: &str) -> Result<Entry, String> {
    Entry::new(SERVICE_NAME, &format!("translate:{provider}")).map_err(|e| e.to_string())
}

pub fn save_translation_api_key(provider: &str, api_key: &str) -> Result<(), String> {
    let entry = translation_entry(provider)?;
    entry
        .set_password(api_key)
        .map_err(|e| format!("Failed to store translation API key in Keychain: {e}"))
}

pub fn load_translation_api_key(provider: &str) -> Option<String> {
    let entry = translation_entry(provider).ok()?;
    entry
        .get_password()
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
}

pub fn delete_translation_api_key(provider: &str) -> Result<(), String> {
    let entry = translation_entry(provider)?;
    match entry.delete_credential() {
        Ok(()) => Ok(()),
        Err(keyring::Error::NoEntry) => Ok(()),
        Err(e) => Err(format!("Failed to delete translation API key: {e}")),
    }
}
