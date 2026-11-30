use super::*;
use mail_auth::hickory_resolver::{
    config::{NameServerConfig, ResolverConfig, ResolverOpts},
    proto::{
        op::Message,
        rr::{rdata::TXT, RData, Record},
    },
};
use std::collections::HashMap;

// Serve only the published test keys. Every DNS lookup stays on loopback.
async fn fixture_dns(
    keys: HashMap<String, String>,
) -> (MessageAuthenticator, tokio::task::JoinHandle<()>) {
    let socket = tokio::net::UdpSocket::bind("127.0.0.1:0").await.unwrap();
    let addr = socket.local_addr().unwrap();
    let task = tokio::spawn(async move {
        let mut buffer = [0u8; 4096];
        loop {
            let (len, peer) = socket.recv_from(&mut buffer).await.unwrap();
            let req = Message::from_vec(&buffer[..len]).unwrap();
            let mut res = Message::response(req.metadata.id, req.metadata.op_code);
            res.metadata.recursion_available = true;
            for query in req.queries {
                res.add_query(query.clone());
                if let Some(key) = keys.get(&query.name.to_string().to_ascii_lowercase()) {
                    res.add_answer(Record::from_rdata(
                        query.name,
                        300,
                        RData::TXT(TXT::try_new(key.as_bytes().chunks(220)).unwrap()),
                    ));
                }
            }
            socket.send_to(&res.to_vec().unwrap(), peer).await.unwrap();
        }
    });
    let mut upstream = NameServerConfig::udp(addr.ip());
    upstream.connections[0].port = addr.port();
    let resolver = MessageAuthenticator::new(
        ResolverConfig::from_parts(None, vec![], vec![upstream]),
        ResolverOpts::default(),
    )
    .unwrap();
    (resolver, task)
}

#[tokio::test]
async fn signed_results_require_the_right_provider_author_and_unchanged_original() {
    use SenderDomainAuth::*;
    let keys = ["qa._domainkey.receiver.test.", "qa._domainkey.author.test."]
        .into_iter()
        .map(|k| (k.to_string(), DNS.to_string()))
        .collect();
    let (resolver, server) = fixture_dns(keys).await;
    let reference = AuthenticatedMessage::parse(ARC_PASS.as_bytes()).unwrap();
    assert_eq!(
        resolver.verify_arc(&reference).await.result(),
        &DkimResult::Pass
    );
    for (raw, from, sealer, service, expected) in [
        (
            ARC_PASS,
            "desk@author.test",
            "receiver.test",
            "mx.receiver.test",
            ProviderDmarcPass,
        ),
        (
            ARC_FAIL,
            "desk@author.test",
            "receiver.test",
            "mx.receiver.test",
            ProviderDmarcFail,
        ),
        (
            ARC_PASS,
            "desk@author.test",
            "another.test",
            "mx.receiver.test",
            Unknown,
        ),
        (
            ARC_PASS,
            "desk@author.test",
            "receiver.test",
            "mx.other.test",
            Unknown,
        ),
        (
            ARC_PASS,
            "other@author.test",
            "receiver.test",
            "mx.receiver.test",
            Unknown,
        ),
        (
            DKIM,
            "desk@author.test",
            "receiver.test",
            "mx.receiver.test",
            AlignedDkimPass,
        ),
    ] {
        assert_eq!(
            verify_bytes(raw.as_bytes(), from, &resolver, sealer, service).await,
            expected
        );
    }
    for raw in [
        ARC_PASS.replace("Meeting confirmed.", "Meeting cancelled."),
        ARC_FAIL.replace("dmarc=fail", "dmarc=pass"),
        format!("From: second@author.test\r\n{DKIM}"),
        "From: desk@author.test\r\nAuthentication-Results: mx.receiver.test; dmarc=pass header.from=author.test\r\n\r\nMeeting confirmed.".into(),
    ] {
        assert_eq!(verify_bytes(raw.as_bytes(),"desk@author.test",&resolver,"receiver.test","mx.receiver.test").await,Unknown);
    }
    server.abort();
}

#[test]
fn sealed_provider_results_accept_gmail_and_exchange_formats_and_reject_ambiguity() {
    for (value, receiver, expected) in [
        ("i=1; mx.google.com; dmarc=pass (p=none) header.from=author.test", "mx.google.com", Some(true)),
        ("i=2; mx.microsoft.com 1; spf=pass smtp.mailfrom=author.test; dmarc=fail action=none header.from=author.test", "mx.microsoft.com", Some(false)),
        ("i=1; mx.google.com; dmarc=pass header.from=other.test","mx.google.com",None),
        ("i=1; mx.google.com; dmarc=pass header.from=author.test; dmarc=fail header.from=author.test","mx.google.com",None),
        ("i=1; mx.google.com; spf=pass (dmarc=pass header.from=author.test)","mx.google.com",None),
        ("i=1; mx.microsoft.com 1; dmarc=bestguesspass header.from=author.test","mx.microsoft.com",None),
    ] { assert_eq!(sealed_dmarc(value.as_bytes(),receiver,"author.test"),expected); }
}

#[tokio::test]
async fn gmail_and_graph_originals_deliver_the_same_verifiable_bytes() {
    use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};

    let http = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}/messages/", http.local_addr().unwrap());
    let task = tokio::spawn(async move {
        let encoded = URL_SAFE_NO_PAD.encode(DKIM);
        for (path, status, body) in [
            (
                "/messages/id%2F1?format=raw&fields=raw",
                200,
                format!(r#"{{"raw":"{encoded}"}}"#),
            ),
            ("/messages/id%2F1/$value", 200, DKIM.to_string()),
            (
                "/messages/no?format=raw&fields=raw",
                200,
                r#"{"raw":"!"}"#.to_owned(),
            ),
            ("/messages/gone/$value", 404, String::new()),
        ] {
            let (stream, _) = http.accept().await.unwrap();
            let (rx, mut tx) = stream.into_split();
            let mut lines = BufReader::new(rx).lines();
            assert_eq!(
                lines.next_line().await.unwrap().unwrap(),
                format!("GET {path} HTTP/1.1")
            );
            let mut authorized = false;
            while let Some(line) = lines.next_line().await.unwrap() {
                if line.is_empty() {
                    break;
                }
                authorized |= line.eq_ignore_ascii_case("authorization: bearer fixture-token");
            }
            assert!(authorized);
            tx.write_all(format!("HTTP/1.1 {status} Response\r\nConnection: close\r\nContent-Length: {}\r\n\r\n{body}", body.len()).as_bytes()).await.unwrap();
        }
    });
    let (dns, server) =
        fixture_dns([("qa._domainkey.author.test.".to_owned(), DNS.to_owned())].into()).await;
    let client = Client::new();
    for (gmail, domain, service) in [
        (true, "google.com", "mx.google.com"),
        (false, "microsoft.com", "mx.microsoft.com"),
    ] {
        let raw = fetch_original(&client, &base, "id/1", "fixture-token", gmail)
            .await
            .unwrap();
        assert_eq!(raw, DKIM.as_bytes());
        assert_eq!(
            verify_bytes(&raw, "desk@author.test", &dns, domain, service).await,
            SenderDomainAuth::AlignedDkimPass
        );
    }
    assert!(fetch_original(&client, &base, "no", "fixture-token", true)
        .await
        .is_err());
    assert!(
        fetch_original(&client, &base, "gone", "fixture-token", false)
            .await
            .is_err()
    );
    task.await.unwrap();
    server.abort();
}

#[tokio::test]
#[ignore = "requires the published mail-auth ARC reference message and its historical keys"]
async fn published_gmail_reference_message() {
    check_published_reference(
        "WAFTMAIL_PUBLIC_ARC_VECTOR",
        "google.com",
        "mx.google.com",
        SenderDomainAuth::ProviderDmarcFail,
    )
    .await;
}

#[tokio::test]
#[ignore = "requires the Xen public mailing list message and Microsoft ARC selector key"]
async fn published_microsoft_reference_message() {
    check_published_reference(
        "WAFTMAIL_PUBLIC_OUTLOOK_VECTOR",
        "microsoft.com",
        "mx.microsoft.com",
        SenderDomainAuth::ProviderDmarcPass,
    )
    .await;
}

async fn check_published_reference(
    env: &str,
    sealer: &str,
    service: &str,
    expected: SenderDomainAuth,
) {
    let path = std::env::var(env).expect("path to the archived mail and its public DNS records");
    let fixture = std::fs::read_to_string(path).unwrap().replace("\r\n", "\n");
    let (records, email) = fixture.split_once("\n\n").unwrap();
    let keys = records
        .lines()
        .map(|line| {
            let (name, value) = line.split_once(' ').unwrap();
            (format!("{name}."), value.to_owned())
        })
        .collect();
    let (resolver, server) = fixture_dns(keys).await;
    let raw = email.replace('\n', "\r\n");
    let author = AuthenticatedMessage::parse(raw.as_bytes())
        .unwrap()
        .from
        .remove(0);
    assert_eq!(
        verify_bytes(raw.as_bytes(), &author, &resolver, sealer, service).await,
        expected
    );
    server.abort();
    if sealer == "microsoft.com" && std::env::var_os("WAFTMAIL_CHECK_LIVE_PUBLIC_DNS").is_some() {
        let _ = rustls::crypto::ring::default_provider().install_default();
        let live = MessageAuthenticator::new_cloudflare_tls().unwrap();
        let result = tokio::time::timeout(
            Duration::from_secs(15),
            verify_bytes(raw.as_bytes(), &author, &live, sealer, service),
        )
        .await
        .expect("public DNS lookup");
        assert_eq!(result, expected);
        println!("Live encrypted DNS verified the Microsoft-sealed public reference message.");
    }
}

// Public keys and inert .test signatures generated independently using dkimpy.
// The private key is never stored or required to reproduce verification.
const DNS: &str = "v=DKIM1; k=rsa; p=MIIBIjANBgkqhkiG9w0BAQEFAAOCAQ8AMIIBCgKCAQEAwkJAKaXneiUgcYev544fX2zgmLvo78M+KfFrDLN0Ct8nJlZeOyKRlAv5RZ7JvMOVDEGB56Kb4NO10kTe6GF8Un1SzZjN12WvxmaDSztV+3vmLsa3DLbu0oZZxq7PxIjHvHT/SjnNX4aZ1miZGC8h3VQsS3cn7xQNxeoiL+u+JIYFBmNwveC5fStotkm8+XhTyGLK/jbr4KvMyEZBr+TqhhmvpQMBtRPPRHGXGaf71kWyWeWir8JmeTY3Emy7diI6ngXYpyE9lvgvextKSWLqEItJsi1De9EXI8MeBVIHhsFsvMRtZbzT4Fl2RkZ5a6r3NnbOcBzESbfI1MTwzTW15QIDAQAB";

const DKIM: &str = concat!(
    "DKIM-Signature: v=1; a=rsa-sha256; c=relaxed/simple; d=author.test;\r\n",
    " i=@author.test; q=dns/txt; s=qa; t=1795955323; h=from : subject;\r\n",
    " bh=p2FS1KQREQ7pYRHBtFIeo4PblfMK7Ge5ZHJo8At1VJI=;\r\n",
    " b=giq2wKTr3I8NfygZb5zr/kEjogErPGwghvKlcXqosqsKLJQjRKlUVyk78qsfhz3D3pV52\r\n",
    " Uk2aIdK7R/udNTznaTHgiVH60i0qCy2V4kbnNRJHimyi6IKjAyX9yzgoNpC+HVFOaGSsumq\r\n",
    " gSYzIQSLEZZ9p74pQLHjgYp9pg7O89NOzpgP73ADUEJT5akxwS1Gl0/so4B47Ul49gXaz+V\r\n",
    " xPj4924Mra4vbShqU/W8r8hLlTjv1JDf6y/1Ekbuc6NJjID8YqaSs+XLAHT9BEpr1Zv3eKy\r\n",
    " 1dwllFyfGE5eLhuj/ZIH1066ZUI7BV9Jkmvtt/7oXgwDq2HLHE8YG30sPOMg==\r\n",
    "From: Desk <desk@author.test>\r\n",
    "To: reader@example.test\r\n",
    "Subject: Calendar confirmation\r\n",
    "Date: Sat, 8 Nov 2025 12:00:00 +0000\r\n",
    "\r\n",
    "Meeting confirmed.\r\n",
);

const ARC_PASS: &str = concat!(
    "ARC-Seal: i=1; cv=none; a=rsa-sha256; d=receiver.test; s=qa;\r\n",
    " t=1731000000;\r\n",
    " b=bJmyrWSUSV8mr8c1FzNa83oWlRpUNdqlRGmIJgvzVn5+2PgG4KmYPgj4/cGcJNdM4J00u\r\n",
    " IpX0EQwFc0/k4zaHlshhRJ8rZZj3Okcss5wIrLCZXLkqQCTN0ea+ke8rFAM/ur04baLwg+8\r\n",
    " 5Pkm1E5w92Hi7s/k6v3DmeBsPTbRSqq+f6TlKxEJfxsBx2yAmqb8oFH3SBK6KsFyre58N7p\r\n",
    " aSRSUmJzaiyA4BlrASYjMiUmIyBR/T7E8kxCwVELbx31e/MP7RxyWp+QTj2qk9W5sN6eSwY\r\n",
    " Ph6dGhXmI5QnAo4nbbLy1gFhmk45pe3dR8pVbi8BgO1tkTXyXDvlEHkewHPQ==\r\n",
    "ARC-Message-Signature: i=1; a=rsa-sha256; c=relaxed/relaxed;\r\n",
    " d=receiver.test; s=qa; t=1731000000; h=from : subject;\r\n",
    " bh=p2FS1KQREQ7pYRHBtFIeo4PblfMK7Ge5ZHJo8At1VJI=;\r\n",
    " b=atSOXhuASlNYbdQzsfj3cD4a+EeSy+xiAa5mJcTXhV4L1jZA2Vsn2qooJLY379fGscVdI\r\n",
    " rE2sJQPEUAkNlcZfowyGsoILEeJoMlZyNkcDdHysy805YjHweBGhla0v657WzDj/uB13zPK\r\n",
    " Za16kF3Vd6r2IRWi66BOeb6QJeHLi9/AUlxanOh5eTaKQQO+qd370c/ZkEqze4WBS7GXQSL\r\n",
    " kk7nM/rUs28dV6Mx4LNk1lIiAJ/pfmDgWI7DJVSMJdByT1F+/aUh/MTcq7gS2SRc4oVnUwD\r\n",
    " CYHYHwFKY2+7b5xPDrqSKJOOZtd50IOM3tWu1oJaNygPsSwcMqSI4PoNDNfA==\r\n",
    "ARC-Authentication-Results: i=1; mx.receiver.test;\r\n",
    " dmarc=pass header.from=author.test\r\n",
    "Authentication-Results: mx.receiver.test; dmarc=pass header.from=author.test\r\n",
    "From: Desk <desk@author.test>\r\n",
    "To: reader@example.test\r\n",
    "Subject: Calendar confirmation\r\n",
    "Date: Sat, 8 Nov 2025 12:00:00 +0000\r\n",
    "\r\n",
    "Meeting confirmed.\r\n",
);

const ARC_FAIL: &str = concat!(
    "ARC-Seal: i=1; cv=none; a=rsa-sha256; d=receiver.test; s=qa;\r\n",
    " t=1731000000;\r\n",
    " b=ttKibsVLne5VLzh6ApeTyag9a3CVpSBf/jvrGe97JIVRiSRfnX5hBXtdXPjOKhmAG+JTT\r\n",
    " 1PmzhUYXNmp5ZvE1+SOYjfIt0iZieAEW1YFIXBIps1wfZL4G1cznXl93PxcIWpvTzBaUPea\r\n",
    " qoafFE8WmU70GpK1IQ3x143X4piu2liWQg6OjWdffWRW3lj/4igBnBvjcATmqKG7fcDfE6p\r\n",
    " mUcRYBmQwdRlrIOO1CoCNH9/B8j6ho8QqvCHFmTLvKh5xHEpGACcSZj+/FlD8kmnVEohhZc\r\n",
    " 7WFhrWYc8mQ+2m+fRpQEUKQFVfnQ5M8GIe6RL31zg/J2fHfoaYlZxqKd5eZw==\r\n",
    "ARC-Message-Signature: i=1; a=rsa-sha256; c=relaxed/relaxed;\r\n",
    " d=receiver.test; s=qa; t=1731000000; h=from : subject;\r\n",
    " bh=p2FS1KQREQ7pYRHBtFIeo4PblfMK7Ge5ZHJo8At1VJI=;\r\n",
    " b=atSOXhuASlNYbdQzsfj3cD4a+EeSy+xiAa5mJcTXhV4L1jZA2Vsn2qooJLY379fGscVdI\r\n",
    " rE2sJQPEUAkNlcZfowyGsoILEeJoMlZyNkcDdHysy805YjHweBGhla0v657WzDj/uB13zPK\r\n",
    " Za16kF3Vd6r2IRWi66BOeb6QJeHLi9/AUlxanOh5eTaKQQO+qd370c/ZkEqze4WBS7GXQSL\r\n",
    " kk7nM/rUs28dV6Mx4LNk1lIiAJ/pfmDgWI7DJVSMJdByT1F+/aUh/MTcq7gS2SRc4oVnUwD\r\n",
    " CYHYHwFKY2+7b5xPDrqSKJOOZtd50IOM3tWu1oJaNygPsSwcMqSI4PoNDNfA==\r\n",
    "ARC-Authentication-Results: i=1; mx.receiver.test;\r\n",
    " dmarc=fail header.from=author.test\r\n",
    "Authentication-Results: mx.receiver.test; dmarc=fail header.from=author.test\r\n",
    "From: Desk <desk@author.test>\r\n",
    "To: reader@example.test\r\n",
    "Subject: Calendar confirmation\r\n",
    "Date: Sat, 8 Nov 2025 12:00:00 +0000\r\n",
    "\r\n",
    "Meeting confirmed.\r\n",
);
