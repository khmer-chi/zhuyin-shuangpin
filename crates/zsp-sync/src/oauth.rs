//! Sign in with Google on a desktop (macOS, Windows): Google's installed-app flow.
//!
//! The system browser opens Google's sign-in page; Google redirects back to a one-shot
//! HTTP listener on `http://127.0.0.1:<random port>/`, and the authorization code is
//! exchanged (with PKCE) for an ID token, which `Client::login` turns into a session.
//!
//! Google's "Desktop app" OAuth clients come with a client secret that Google documents
//! as not confidential (it ships inside every copy of the app), but the token endpoint
//! still asks for it. It is not in git: the build reads it from the environment variable
//! `ZSP_GOOGLE_DESKTOP_SECRET` or the file `secrets/google-desktop-client-secret` at the
//! repository root (see build.rs). Without it the sign-in ends in `MissingSecret`.

use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use base64::engine::general_purpose::URL_SAFE_NO_PAD as B64URL;
use base64::Engine as _;
use sha2::{Digest, Sha256};

/// The "desktop" OAuth client of the Cloud project zhuyin-shuangpin (listed in the sync
/// server's GOOGLE_CLIENT_IDS).
pub const GOOGLE_DESKTOP_CLIENT_ID: &str = "999109964231-pkcvrjshfv7kd35omphnbjpo89kvvl8k.apps.googleusercontent.com";

/// The desktop client's secret baked in at build time, if one was configured.
pub fn google_client_secret() -> Option<&'static str> {
    Some(env!("ZSP_GOOGLE_DESKTOP_SECRET_BUILT")).filter(|s| !s.is_empty())
}

#[derive(Debug, PartialEq, Eq)]
pub enum SignInError {
    /// the user closed the page, pressed cancel, or `cancel()` was called
    Cancelled,
    /// nobody came back to the listener in time
    TimedOut,
    /// this build has no client secret for the desktop client (see the module docs)
    MissingSecret,
    /// couldn't open the browser or reach Google
    Network(String),
    /// Google refused (bad code, misconfigured client, …)
    Refused(String),
}

impl std::fmt::Display for SignInError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            SignInError::Cancelled => write!(f, "登入已取消"),
            SignInError::TimedOut => write!(f, "登入逾時，請再試一次"),
            SignInError::MissingSecret => write!(f, "這個版本沒有設定 Google 桌面用戶端密鑰，無法登入"),
            SignInError::Network(e) => write!(f, "連不上 Google：{e}"),
            SignInError::Refused(e) => write!(f, "Google 拒絕登入：{e}"),
        }
    }
}

impl std::error::Error for SignInError {}

pub struct Config {
    pub client_id: String,
    pub client_secret: Option<String>,
    pub auth_endpoint: String,
    pub token_endpoint: String,
    /// how long to wait for the browser to come back
    pub timeout: Duration,
}

impl Config {
    pub fn google() -> Self {
        Config {
            client_id: GOOGLE_DESKTOP_CLIENT_ID.into(),
            client_secret: google_client_secret().map(str::to_string),
            auth_endpoint: "https://accounts.google.com/o/oauth2/v2/auth".into(),
            token_endpoint: "https://oauth2.googleapis.com/token".into(),
            timeout: Duration::from_secs(300),
        }
    }
}

static CANCEL: AtomicBool = AtomicBool::new(false);

/// Stop a `sign_in` that is waiting for the browser (from another thread).
pub fn cancel() {
    CANCEL.store(true, Ordering::SeqCst);
}

fn random_b64(n: usize) -> String {
    let mut b = vec![0u8; n];
    getrandom::getrandom(&mut b).expect("system random source");
    B64URL.encode(b)
}

/// PKCE S256 challenge (RFC 7636).
pub fn pkce_challenge(verifier: &str) -> String {
    B64URL.encode(Sha256::digest(verifier.as_bytes()))
}

fn encode(s: &str) -> String {
    let mut out = String::new();
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || b"-._~".contains(&b) {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

fn decode(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'+' => out.push(b' '),
            b'%' => match s.get(i + 1..i + 3).and_then(|h| u8::from_str_radix(h, 16).ok()) {
                Some(v) => {
                    out.push(v);
                    i += 2;
                }
                None => out.push(b'%'),
            },
            b => out.push(b),
        }
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// Query parameters of a request target such as "/?code=…&state=…".
fn query(target: &str) -> Vec<(String, String)> {
    let q = target.split_once('?').map_or("", |(_, q)| q);
    q.split('&')
        .filter(|p| !p.is_empty())
        .map(|p| {
            let (k, v) = p.split_once('=').unwrap_or((p, ""));
            (decode(k), decode(v))
        })
        .collect()
}

/// The sign-in page URL for `redirect`.
pub fn auth_url(cfg: &Config, redirect: &str, challenge: &str, state: &str) -> String {
    let params = [
        ("client_id", cfg.client_id.as_str()),
        ("redirect_uri", redirect),
        ("response_type", "code"),
        ("scope", "openid"),
        ("code_challenge", challenge),
        ("code_challenge_method", "S256"),
        ("state", state),
        ("prompt", "select_account"),
    ];
    let q: Vec<String> = params.iter().map(|(k, v)| format!("{k}={}", encode(v))).collect();
    format!("{}?{}", cfg.auth_endpoint, q.join("&"))
}

const PAGE_OK: &str = "登入完成，可以關閉這個分頁，回到注音雙拼。";
const PAGE_CANCELLED: &str = "登入已取消，可以關閉這個分頁。";

fn respond(stream: &mut TcpStream, status: &str, message: &str) {
    let body = format!(
        "<!doctype html><meta charset=utf-8><meta name=viewport content=\"width=device-width\">\
         <title>注音雙拼</title><body style=\"font:18px -apple-system,'Segoe UI','Microsoft JhengHei UI',sans-serif;\
         text-align:center;margin-top:20vh\"><p>{message}</p></body>"
    );
    let _ = write!(
        stream,
        "HTTP/1.1 {status}\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
    let _ = stream.flush();
}

/// The request target of one HTTP request ("/?code=…"), if it reads like one.
fn read_target(stream: &mut TcpStream) -> Option<String> {
    stream.set_nonblocking(false).ok()?;
    stream.set_read_timeout(Some(Duration::from_secs(5))).ok()?;
    let mut buf = Vec::new();
    let mut chunk = [0u8; 2048];
    while !buf.windows(4).any(|w| w == b"\r\n\r\n") && buf.len() < 16 * 1024 {
        match stream.read(&mut chunk) {
            Ok(0) | Err(_) => break,
            Ok(n) => buf.extend_from_slice(&chunk[..n]),
        }
    }
    let text = String::from_utf8_lossy(&buf);
    let mut parts = text.lines().next()?.split(' ');
    (parts.next()? == "GET").then(|| parts.next().map(str::to_string))?
}

/// What came back to the listener.
enum Callback {
    Code(String),
    Error(String),
}

fn wait_for_callback(listener: &TcpListener, state: &str, deadline: Instant) -> Result<Callback, SignInError> {
    loop {
        if CANCEL.load(Ordering::SeqCst) {
            return Err(SignInError::Cancelled);
        }
        if Instant::now() > deadline {
            return Err(SignInError::TimedOut);
        }
        let mut stream = match listener.accept() {
            Ok((s, _)) => s,
            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                std::thread::sleep(Duration::from_millis(100));
                continue;
            }
            Err(e) => return Err(SignInError::Network(e.to_string())),
        };
        let Some(target) = read_target(&mut stream) else { continue };
        let q = query(&target);
        let get = |name: &str| q.iter().find(|(k, _)| k == name).map(|(_, v)| v.clone());
        if get("state").as_deref() != Some(state) {
            // favicon, a stale tab, or someone else: not ours
            respond(&mut stream, "404 Not Found", "");
            continue;
        }
        if let Some(e) = get("error") {
            respond(&mut stream, "200 OK", PAGE_CANCELLED);
            return Ok(Callback::Error(e));
        }
        if let Some(code) = get("code").filter(|c| !c.is_empty()) {
            respond(&mut stream, "200 OK", PAGE_OK);
            return Ok(Callback::Code(code));
        }
        respond(&mut stream, "400 Bad Request", "");
    }
}

fn exchange(cfg: &Config, code: &str, verifier: &str, redirect: &str) -> Result<String, SignInError> {
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .http_status_as_error(false)
        .timeout_global(Some(Duration::from_secs(20)))
        .build()
        .into();
    let mut form = vec![
        ("code", code),
        ("client_id", cfg.client_id.as_str()),
        ("redirect_uri", redirect),
        ("grant_type", "authorization_code"),
        ("code_verifier", verifier),
    ];
    if let Some(s) = &cfg.client_secret {
        form.push(("client_secret", s));
    }
    let mut res = agent.post(&cfg.token_endpoint).send_form(form).map_err(|e| SignInError::Network(e.to_string()))?;
    let text = res.body_mut().read_to_string().map_err(|e| SignInError::Network(e.to_string()))?;
    let v: serde_json::Value = serde_json::from_str(&text).unwrap_or_default();
    if let Some(t) = v["id_token"].as_str() {
        return Ok(t.to_string());
    }
    let desc = v["error_description"].as_str().or(v["error"].as_str()).unwrap_or("no id_token").to_string();
    if cfg.client_secret.is_none() && desc.contains("client_secret") {
        return Err(SignInError::MissingSecret);
    }
    Err(SignInError::Refused(desc))
}

/// Run the whole sign-in and return the provider's ID token. Blocks until the browser
/// comes back, `cancel()` is called, or `cfg.timeout` passes. `open` shows the URL in
/// the browser (`open_browser` for the system default).
pub fn sign_in(cfg: &Config, open: impl FnOnce(&str) -> std::io::Result<()>) -> Result<String, SignInError> {
    CANCEL.store(false, Ordering::SeqCst);
    let listener = TcpListener::bind(("127.0.0.1", 0)).map_err(|e| SignInError::Network(e.to_string()))?;
    listener.set_nonblocking(true).map_err(|e| SignInError::Network(e.to_string()))?;
    let port = listener.local_addr().map_err(|e| SignInError::Network(e.to_string()))?.port();
    let redirect = format!("http://127.0.0.1:{port}/");
    let verifier = random_b64(32);
    let state = random_b64(16);
    open(&auth_url(cfg, &redirect, &pkce_challenge(&verifier), &state))
        .map_err(|e| SignInError::Network(format!("無法打開瀏覽器：{e}")))?;
    match wait_for_callback(&listener, &state, Instant::now() + cfg.timeout)? {
        Callback::Error(e) if e == "access_denied" => Err(SignInError::Cancelled),
        Callback::Error(e) => Err(SignInError::Refused(e)),
        Callback::Code(code) => exchange(cfg, &code, &verifier, &redirect),
    }
}

/// Open `url` with the system's default browser.
pub fn open_browser(url: &str) -> std::io::Result<()> {
    #[cfg(target_os = "macos")]
    let mut cmd = std::process::Command::new("/usr/bin/open");
    #[cfg(windows)]
    let mut cmd = {
        // url.dll takes the rest of the command line as the URL, so no shell quoting issues
        let mut c = std::process::Command::new("rundll32.exe");
        c.arg("url.dll,FileProtocolHandler");
        c
    };
    #[cfg(not(any(target_os = "macos", windows)))]
    let mut cmd = std::process::Command::new("xdg-open");
    cmd.arg(url).spawn().map(|_| ())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn percent_coding_round_trips() {
        let s = "4/0Ab_c-d.e~f g&h=i+j%";
        assert_eq!(decode(&encode(s)), s);
        assert_eq!(decode("a+b%2Fc%zz"), "a b/c%zz");
        let q = query("/?state=x%2By&code=4%2F0A&scope=openid");
        assert_eq!(q[0], ("state".into(), "x+y".into()));
        assert_eq!(q[1], ("code".into(), "4/0A".into()));
    }

    #[test]
    fn pkce_challenge_is_unpadded_base64url_sha256() {
        assert_eq!(
            pkce_challenge("dBjftJeZ4CVP-mB92K27uhbUlnFdgQaJBVlWrRGCRpA"),
            "rW2ECLp8bbtuzAM24919K7YoUpZrJH55zHOP1pQzYT8" // openssl dgst -sha256 -binary | base64
        );
    }

    fn get(url: &str) -> String {
        let rest = url.strip_prefix("http://").unwrap();
        let (host, path) = rest.split_once('/').unwrap();
        let mut s = TcpStream::connect(host).unwrap();
        write!(s, "GET /{path} HTTP/1.1\r\nHost: {host}\r\n\r\n").unwrap();
        let mut out = String::new();
        s.read_to_string(&mut out).unwrap();
        out
    }

    /// A one-request fake token endpoint; returns its URL and the request body it got.
    fn fake_token_server(reply: &'static str) -> (String, std::thread::JoinHandle<String>) {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/token", l.local_addr().unwrap());
        let h = std::thread::spawn(move || {
            let (mut s, _) = l.accept().unwrap();
            let mut buf = Vec::new();
            let mut chunk = [0u8; 4096];
            loop {
                let n = s.read(&mut chunk).unwrap();
                buf.extend_from_slice(&chunk[..n]);
                let text = String::from_utf8_lossy(&buf).to_string();
                if let Some((head, body)) = text.split_once("\r\n\r\n") {
                    let len: usize = head
                        .lines()
                        .find_map(|l| l.to_ascii_lowercase().strip_prefix("content-length:").map(|v| v.trim().parse().unwrap()))
                        .unwrap_or(0);
                    if body.len() >= len {
                        write!(s, "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{reply}", reply.len())
                            .unwrap();
                        return body.to_string();
                    }
                }
            }
        });
        (url, h)
    }

    fn test_config(token_endpoint: String, secret: Option<&str>) -> Config {
        Config {
            client_id: "cid".into(),
            client_secret: secret.map(str::to_string),
            auth_endpoint: "https://accounts.example/auth".into(),
            token_endpoint,
            timeout: Duration::from_secs(10),
        }
    }

    /// Plays the browser: checks the sign-in URL, then follows Google's redirect with `extra`.
    fn browser(extra: &'static str, page: std::sync::mpsc::Sender<String>) -> impl FnOnce(&str) -> std::io::Result<()> {
        move |url: &str| {
            assert!(url.starts_with("https://accounts.example/auth?client_id=cid&redirect_uri=http%3A%2F%2F127.0.0.1%3A"));
            assert!(url.contains("code_challenge_method=S256") && url.contains("scope=openid"));
            let q = query(url);
            let v = |n: &str| q.iter().find(|(k, _)| k == n).unwrap().1.clone();
            let (redirect, state) = (v("redirect_uri"), v("state"));
            std::thread::spawn(move || {
                // noise first: a favicon request and a forged state are ignored
                assert!(get(&format!("{redirect}favicon.ico")).starts_with("HTTP/1.1 404"));
                assert!(get(&format!("{redirect}?state=forged&code=evil")).starts_with("HTTP/1.1 404"));
                page.send(get(&format!("{redirect}?state={}&{extra}", encode(&state)))).unwrap();
            });
            Ok(())
        }
    }

    // One test runs the flows in sequence: `CANCEL` is process-wide.
    #[test]
    fn loopback_flows() {
        // success: the code comes back, is exchanged with the PKCE verifier and secret
        let (endpoint, server) = fake_token_server(r#"{"id_token":"the.id.token","access_token":"x"}"#);
        let (tx, rx) = std::sync::mpsc::channel();
        let t = sign_in(&test_config(endpoint, Some("s3cret")), browser("code=4%2F0Abc&scope=openid", tx));
        assert_eq!(t.as_deref(), Ok("the.id.token"));
        assert!(rx.recv().unwrap().contains(PAGE_OK));
        let body = server.join().unwrap();
        assert!(body.contains("code=4%2F0Abc") && body.contains("client_secret=s3cret"), "{body}");
        assert!(body.contains("code_verifier=") && body.contains("grant_type=authorization_code"));

        // no secret configured and Google insists on one
        let (endpoint, server) =
            fake_token_server(r#"{"error":"invalid_request","error_description":"client_secret is missing."}"#);
        let (tx, _rx) = std::sync::mpsc::channel();
        assert_eq!(sign_in(&test_config(endpoint, None), browser("code=c", tx)), Err(SignInError::MissingSecret));
        assert!(!server.join().unwrap().contains("client_secret"));

        // the user pressed cancel on Google's page
        let (tx, rx) = std::sync::mpsc::channel();
        let r = sign_in(&test_config("http://127.0.0.1:9/".into(), None), browser("error=access_denied", tx));
        assert_eq!(r, Err(SignInError::Cancelled));
        assert!(rx.recv().unwrap().contains(PAGE_CANCELLED));

        // cancelled from the app while waiting
        std::thread::spawn(|| {
            std::thread::sleep(Duration::from_millis(300));
            cancel();
        });
        let r = sign_in(&test_config("http://127.0.0.1:9/".into(), None), |_| Ok(()));
        assert_eq!(r, Err(SignInError::Cancelled));

        // nobody comes back
        let mut cfg = test_config("http://127.0.0.1:9/".into(), None);
        cfg.timeout = Duration::from_millis(200);
        assert_eq!(sign_in(&cfg, |_| Ok(())), Err(SignInError::TimedOut));
    }
}
