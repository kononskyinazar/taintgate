//! `gate-server login`: MCP OAuth (dynamic registration + PKCE) against the real Market connector.
//! Tokens live only in `~/.taintgate/token.json`; nothing here prints or logs them.

use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::io::{Read, Write};
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::path::PathBuf;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

const ISSUER: &str = "https://ai.monoecom.tech";
const RESOURCE: &str = "https://ai.monoecom.tech/mcp";
const REDIRECT: &str = "http://127.0.0.1:8976/callback";

pub async fn login() -> Result<(), String> {
    let meta = metadata().await;
    let client = match load("client.json") {
        Ok((c, _)) => c,
        Err(_) => register(&endpoint(&meta, "registration_endpoint", "/oauth/register")).await?,
    };
    let client_id = client_id(&client)?;
    let (verifier, state) = (random(32)?, random(16)?);
    let url = authorize_url(
        &endpoint(&meta, "authorization_endpoint", "/oauth/authorize"),
        &client_id,
        &state,
        &challenge(&verifier),
    );
    let listener = TcpListener::bind("127.0.0.1:8976")
        .await
        .map_err(|e| format!("listen on 127.0.0.1:8976: {e}"))?;
    println!("Opening the browser to log in. If it does not open, visit:\n{url}");
    let _ = std::process::Command::new("open").arg(&url).status();
    let code = tokio::time::timeout(
        std::time::Duration::from_secs(300),
        callback(&listener, &state),
    )
    .await
    .map_err(|_| "no browser callback within 5 minutes")??;
    let token = post_form(
        &endpoint(&meta, "token_endpoint", "/oauth/token"),
        &[
            ("grant_type", "authorization_code"),
            ("code", &code),
            ("redirect_uri", REDIRECT),
            ("client_id", &client_id),
            ("code_verifier", &verifier),
            ("resource", RESOURCE),
        ],
    )
    .await?;
    save("token.json", &token)?;
    println!("Logged in. Token saved to ~/.taintgate/token.json");
    Ok(())
}

/// The current access token, refreshed first if it has expired.
#[expect(dead_code, reason = "R1-02's upstream client calls it")]
pub async fn access_token() -> Result<String, String> {
    let (token, saved_at) = load("token.json")?;
    if expired(&token, saved_at, unix_now()) {
        return refresh().await;
    }
    access(&token)
}

/// Swaps the refresh token for a new access token; also the caller's move on a 401.
#[expect(dead_code, reason = "R1-02's upstream client calls it")]
pub async fn refresh() -> Result<String, String> {
    let (client, _) = load("client.json")?;
    let (old, _) = load("token.json")?;
    let refresh_token = old["refresh_token"]
        .as_str()
        .ok_or("token.json has no refresh_token; run gate-server login")?;
    let mut new = post_form(
        &endpoint(&metadata().await, "token_endpoint", "/oauth/token"),
        &[
            ("grant_type", "refresh_token"),
            ("refresh_token", refresh_token),
            ("client_id", &client_id(&client)?),
            ("resource", RESOURCE),
        ],
    )
    .await
    .map_err(|e| format!("{e}; run gate-server login"))?;
    // Servers that don't rotate refresh tokens omit it; keep the old one.
    if new["refresh_token"].is_null() {
        new["refresh_token"] = old["refresh_token"].clone();
    }
    save("token.json", &new)?;
    access(&new)
}

async fn register(url: &str) -> Result<Value, String> {
    let r = reqwest::Client::new()
        .post(url)
        .json(&json!({
            "client_name": "TaintGate (local dev)",
            "redirect_uris": [REDIRECT],
            "grant_types": ["authorization_code", "refresh_token"],
            "response_types": ["code"],
            "token_endpoint_auth_method": "none",
        }))
        .send()
        .await
        .map_err(|e| format!("register client: {e}"))?;
    if !r.status().is_success() {
        return Err(format!("register client: {}", r.status()));
    }
    let client: Value = r
        .json()
        .await
        .map_err(|e| format!("register client: {e}"))?;
    client_id(&client)?;
    save("client.json", &client)?;
    Ok(client)
}

async fn callback(listener: &TcpListener, state: &str) -> Result<String, String> {
    loop {
        let (mut s, _) = listener
            .accept()
            .await
            .map_err(|e| format!("accept callback: {e}"))?;
        let mut buf = [0u8; 8192];
        let n = s.read(&mut buf).await.unwrap_or(0);
        let req = String::from_utf8_lossy(&buf[..n]);
        let line = req.lines().next().unwrap_or("");
        // Browsers also open speculative connections and ask for /favicon.ico.
        if !line.starts_with("GET /callback?") {
            continue;
        }
        let code = parse_callback(line, state);
        let msg = match code {
            Ok(_) => "Logged in to TaintGate. You can close this tab.",
            Err(_) => "TaintGate login failed. See the terminal.",
        };
        let _ = s
            .write_all(format!("HTTP/1.1 200 OK\r\ncontent-type: text/plain; charset=utf-8\r\nconnection: close\r\n\r\n{msg}").as_bytes())
            .await;
        return code;
    }
}

/// Errors carry only the status and the OAuth `error` code, never the body, which may hold tokens.
async fn post_form(url: &str, params: &[(&str, &str)]) -> Result<Value, String> {
    let r = reqwest::Client::new()
        .post(url)
        .header("content-type", "application/x-www-form-urlencoded")
        .body(query(params))
        .send()
        .await
        .map_err(|e| format!("POST {url}: {e}"))?;
    let status = r.status();
    let body: Value = r.json().await.unwrap_or_default();
    if !status.is_success() {
        return Err(format!(
            "POST {url}: {status} {}",
            body["error"].as_str().unwrap_or("")
        ));
    }
    access(&body)?;
    Ok(body)
}

async fn metadata() -> Value {
    let url = format!("{ISSUER}/.well-known/oauth-authorization-server");
    match reqwest::get(url).await {
        Ok(r) if r.status().is_success() => r.json().await.unwrap_or_default(),
        _ => Value::Null,
    }
}

fn endpoint(meta: &Value, key: &str, default_path: &str) -> String {
    meta[key]
        .as_str()
        .map_or_else(|| format!("{ISSUER}{default_path}"), String::from)
}

fn client_id(client: &Value) -> Result<String, String> {
    client["client_id"]
        .as_str()
        .map(String::from)
        .ok_or_else(|| "client.json has no client_id".into())
}

fn access(token: &Value) -> Result<String, String> {
    token["access_token"]
        .as_str()
        .map(String::from)
        .ok_or_else(|| "token response has no access_token; run gate-server login".into())
}

fn dir() -> Result<PathBuf, String> {
    let d = PathBuf::from(std::env::var("HOME").map_err(|_| "HOME is not set")?).join(".taintgate");
    std::fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(&d)
        .map_err(|e| format!("create {}: {e}", d.display()))?;
    Ok(d)
}

/// Returns the file and its mtime, which stands in for the issue time (`expires_in` is relative).
fn load(name: &str) -> Result<(Value, u64), String> {
    let path = dir()?.join(name);
    let err =
        |e: &dyn std::fmt::Display| format!("read {}: {e}; run gate-server login", path.display());
    let f = std::fs::File::open(&path).map_err(|e| err(&e))?;
    let mtime = f
        .metadata()
        .and_then(|m| m.modified())
        .map_err(|e| err(&e))?;
    let v = serde_json::from_reader(f).map_err(|e| err(&e))?;
    let secs = mtime
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    Ok((v, secs))
}

/// Write-then-rename so a crash mid-refresh never leaves a half-written token.json.
fn save(name: &str, v: &Value) -> Result<(), String> {
    let d = dir()?;
    let tmp = d.join(format!("{name}.tmp"));
    let _ = std::fs::remove_file(&tmp);
    let err = |e: std::io::Error| format!("write {}: {e}", d.join(name).display());
    std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(&tmp)
        .and_then(|mut f| f.write_all(v.to_string().as_bytes()))
        .map_err(err)?;
    std::fs::rename(&tmp, d.join(name)).map_err(err)
}

fn random(n: usize) -> Result<String, String> {
    let mut b = vec![0u8; n];
    std::fs::File::open("/dev/urandom")
        .and_then(|mut f| f.read_exact(&mut b))
        .map_err(|e| format!("read /dev/urandom: {e}"))?;
    Ok(b64url(&b))
}

fn unix_now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .expect("clock after 1970")
        .as_secs()
}

fn b64url(bytes: &[u8]) -> String {
    const A: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
    let mut out = String::new();
    for c in bytes.chunks(3) {
        let n = c
            .iter()
            .enumerate()
            .fold(0u32, |n, (i, &b)| n | u32::from(b) << (16 - 8 * i));
        for i in 0..=c.len() {
            out.push(A[(n >> (18 - 6 * i) & 63) as usize] as char);
        }
    }
    out
}

fn challenge(verifier: &str) -> String {
    b64url(&Sha256::digest(verifier.as_bytes()))
}

fn enc(s: &str) -> String {
    s.bytes()
        .map(|b| match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' => {
                (b as char).to_string()
            }
            _ => format!("%{b:02X}"),
        })
        .collect()
}

fn dec(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        let hex = s
            .get(i + 1..i + 3)
            .and_then(|h| u8::from_str_radix(h, 16).ok());
        match (b[i], hex) {
            (b'%', Some(h)) => {
                out.push(h);
                i += 3;
            }
            (b'+', _) => {
                out.push(b' ');
                i += 1;
            }
            (c, _) => {
                out.push(c);
                i += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn query(params: &[(&str, &str)]) -> String {
    params
        .iter()
        .map(|(k, v)| format!("{k}={}", enc(v)))
        .collect::<Vec<_>>()
        .join("&")
}

fn authorize_url(endpoint: &str, client_id: &str, state: &str, challenge: &str) -> String {
    let q = query(&[
        ("response_type", "code"),
        ("client_id", client_id),
        ("redirect_uri", REDIRECT),
        ("scope", "mcp"),
        ("state", state),
        ("code_challenge", challenge),
        ("code_challenge_method", "S256"),
        ("resource", RESOURCE),
    ]);
    format!("{endpoint}?{q}")
}

/// `request_line` is the HTTP request line the browser sends to the loopback redirect.
fn parse_callback(request_line: &str, state: &str) -> Result<String, String> {
    let q = request_line
        .split(' ')
        .nth(1)
        .and_then(|p| p.strip_prefix("/callback?"))
        .ok_or("unexpected callback request")?;
    let get = |k: &str| {
        q.split('&')
            .find_map(|kv| kv.strip_prefix(k)?.strip_prefix('='))
            .map(dec)
    };
    if get("state").as_deref() != Some(state) {
        return Err("callback state mismatch".into());
    }
    if let Some(e) = get("error") {
        return Err(format!("authorization failed: {e}"));
    }
    get("code").ok_or_else(|| "callback has no code".into())
}

/// A minute early so the token doesn't lapse mid-request. No `expires_in`: rely on the 401.
fn expired(token: &Value, saved_at: u64, now: u64) -> bool {
    token["expires_in"]
        .as_u64()
        .is_some_and(|ttl| now.saturating_add(60) > saved_at.saturating_add(ttl))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn login_pkce_matches_rfc7636_appendix_b() {
        let octets = [
            116, 24, 223, 180, 151, 153, 224, 37, 79, 250, 96, 125, 216, 173, 187, 186, 22, 212,
            37, 77, 105, 214, 191, 240, 91, 88, 5, 88, 83, 132, 141, 121,
        ];
        let verifier = b64url(&octets);
        assert_eq!(verifier, "dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk");
        assert_eq!(
            challenge(&verifier),
            "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM"
        );
        assert_eq!(
            (b64url(b"f"), b64url(b"fo"), b64url(b"foo")),
            ("Zg".into(), "Zm8".into(), "Zm9v".into())
        );
    }

    #[test]
    fn login_authorize_url_has_every_param_percent_encoded() {
        let url = authorize_url(
            "https://ai.monoecom.tech/oauth/authorize",
            "mcp-client",
            "s t",
            "abc",
        );
        let (base, query) = url.split_once('?').unwrap();
        assert_eq!(base, "https://ai.monoecom.tech/oauth/authorize");
        let mut params: Vec<&str> = query.split('&').collect();
        params.sort();
        assert_eq!(
            params,
            [
                "client_id=mcp-client",
                "code_challenge=abc",
                "code_challenge_method=S256",
                "redirect_uri=http%3A%2F%2F127.0.0.1%3A8976%2Fcallback",
                "resource=https%3A%2F%2Fai.monoecom.tech%2Fmcp",
                "response_type=code",
                "scope=mcp",
                "state=s%20t",
            ]
        );
    }

    #[test]
    fn login_callback_returns_code_and_checks_state() {
        let line = "GET /callback?code=a%2Fb+c&state=xyz HTTP/1.1";
        assert_eq!(parse_callback(line, "xyz").unwrap(), "a/b c");
        assert!(parse_callback(line, "other").unwrap_err().contains("state"));
        assert!(parse_callback("GET /callback?state=xyz HTTP/1.1", "xyz").is_err());
        assert!(parse_callback(
            "GET /callback?error=access_denied&state=xyz HTTP/1.1",
            "xyz"
        )
        .unwrap_err()
        .contains("access_denied"));
    }

    #[test]
    fn login_token_expiry_counts_from_save_time_with_a_margin() {
        let t = json!({"expires_in": 3600});
        assert!(!expired(&t, 1000, 1000));
        assert!(!expired(&t, 1000, 4500));
        assert!(expired(&t, 1000, 4541));
        assert!(
            !expired(&json!({}), 0, u64::MAX),
            "no expires_in: rely on 401"
        );
    }
}
