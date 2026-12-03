//! End-to-end encrypted sync of the user dictionary.
//!
//! The first device makes a recovery code (160 random bits, shown as 32
//! characters). Every device of the account needs the same code; the encryption
//! key is derived from it and never leaves the device. The server (`sync/`) only
//! stores the ciphertext and a version number.
//!
//! One sync = download, decrypt, merge into the local dictionary, and upload the
//! merged copy if the server's copy was missing something. If another device
//! uploaded in between, the server refuses the stale write and we start over.

use base64::engine::general_purpose::STANDARD as B64;
use base64::Engine as _;
use chacha20poly1305::aead::{Aead, KeyInit};
use chacha20poly1305::{XChaCha20Poly1305, XNonce};
use hkdf::Hkdf;
use serde::{Deserialize, Serialize};
use sha2::Sha256;
use zsp_core::UserDict;

#[cfg(feature = "desktop-oauth")]
pub mod oauth;
pub mod pair;
pub use pair::{parse_qr, qr_modules, PairRequest, Scanned};

const CODE_BYTES: usize = 20;
/// Crockford base32: no I, L, O, U.
const ALPHABET: &[u8; 32] = b"0123456789ABCDEFGHJKMNPQRSTVWXYZ";
/// Blob header, so the format can change later.
const MAGIC: &[u8; 4] = b"ZSP1";

#[derive(Debug)]
pub enum Error {
    /// the recovery code is mistyped
    BadCode,
    /// the server copy was made with a different recovery code (or is damaged)
    WrongKey,
    /// 401: log in again
    NotLoggedIn,
    /// 402: syncing needs the paid sync plan (the server has REQUIRE_SUBSCRIPTION on)
    PaymentRequired,
    /// pairing: the other device's QR code expired (10 minutes) or was already used
    PairExpired,
    /// pairing: the two devices are signed in to different accounts
    OtherAccount,
    Network(String),
    Server(u16, String),
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Error::BadCode => write!(f, "復原碼不正確"),
            Error::WrongKey => write!(f, "雲端資料是用另一組復原碼加密的"),
            Error::NotLoggedIn => write!(f, "請重新登入"),
            Error::PaymentRequired => write!(f, "同步需要訂閱同步方案"),
            Error::PairExpired => write!(f, "這個 QR code 已過期，請在另一台裝置重新開啟"),
            Error::OtherAccount => write!(f, "兩台裝置登入的不是同一個帳號"),
            Error::Network(e) => write!(f, "連不上同步伺服器：{e}"),
            Error::Server(s, e) => write!(f, "同步伺服器錯誤 {s}：{e}"),
        }
    }
}

impl std::error::Error for Error {}

fn random<const N: usize>() -> [u8; N] {
    let mut b = [0u8; N];
    getrandom::getrandom(&mut b).expect("system random source");
    b
}

/// The account's secret: shown once as a recovery code, stored on each device.
#[derive(Clone, PartialEq, Eq)]
pub struct RecoveryCode([u8; CODE_BYTES]);

impl std::fmt::Debug for RecoveryCode {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("RecoveryCode(…)") // keep it out of logs
    }
}

impl RecoveryCode {
    pub fn generate() -> Self {
        RecoveryCode(random())
    }

    /// "XXXX-XXXX-…" (8 groups of 4).
    pub fn to_display(&self) -> String {
        let mut bits = 0u32;
        let mut n = 0;
        let mut out = String::new();
        for &b in &self.0 {
            bits = (bits << 8) | b as u32;
            n += 8;
            while n >= 5 {
                n -= 5;
                if !out.is_empty() && out.replace('-', "").len() % 4 == 0 {
                    out.push('-');
                }
                out.push(ALPHABET[((bits >> n) & 31) as usize] as char);
            }
        }
        out
    }

    /// Accepts any case, with or without dashes/spaces; I/L read as 1 and O as 0.
    pub fn parse(text: &str) -> Result<Self, Error> {
        let mut bytes = Vec::with_capacity(CODE_BYTES);
        let (mut bits, mut n) = (0u32, 0);
        for c in text.chars().filter(|c| !matches!(c, '-' | ' ' | '\t' | '\n')) {
            let c = match c.to_ascii_uppercase() {
                'I' | 'L' => '1',
                'O' => '0',
                c => c,
            };
            let v = ALPHABET.iter().position(|&a| a as char == c).ok_or(Error::BadCode)? as u32;
            bits = (bits << 5) | v;
            n += 5;
            if n >= 8 {
                n -= 8;
                bytes.push((bits >> n) as u8);
            }
        }
        bytes.try_into().map(RecoveryCode).map_err(|_| Error::BadCode)
    }

    fn cipher(&self) -> XChaCha20Poly1305 {
        let mut key = [0u8; 32];
        Hkdf::<Sha256>::new(Some(b"zhuyin-shuangpin sync"), &self.0)
            .expand(b"user dictionary v1", &mut key)
            .expect("32 bytes is a valid HKDF length");
        XChaCha20Poly1305::new(&key.into())
    }

    pub fn encrypt(&self, plain: &[u8]) -> Vec<u8> {
        let nonce: [u8; 24] = random();
        let ct = self.cipher().encrypt(XNonce::from_slice(&nonce), plain).expect("encryption");
        [MAGIC.as_slice(), &nonce, &ct].concat()
    }

    pub fn decrypt(&self, blob: &[u8]) -> Result<Vec<u8>, Error> {
        if blob.len() < MAGIC.len() + 24 || &blob[..4] != MAGIC {
            return Err(Error::WrongKey);
        }
        let (nonce, ct) = blob[4..].split_at(24);
        self.cipher().decrypt(XNonce::from_slice(nonce), ct).map_err(|_| Error::WrongKey)
    }
}

#[derive(Deserialize)]
struct Remote {
    version: u64,
    blob: Option<String>,
}

#[derive(Serialize)]
struct Put<'a> {
    version: u64,
    blob: &'a str,
}

/// The account's sync plan, as the server sees it (`GET /v1/me`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Entitlement {
    /// an active subscription (or one in a billing grace period)
    pub subscribed: bool,
    /// ms since the epoch: when the active subscription (or the latest lapsed one) ends
    pub expires: Option<u64>,
    /// "apple", "google" (or "dev" on a local test server)
    pub platform: Option<String>,
    pub product_id: Option<String>,
    /// whether the server needs a subscription for syncing at all
    #[serde(default)]
    pub required: bool,
}

impl Entitlement {
    /// Syncing is allowed: subscribed, or the server doesn't ask for it.
    pub fn may_sync(&self) -> bool {
        self.subscribed || !self.required
    }
}

/// What a sync did.
#[derive(Debug, PartialEq, Eq)]
pub struct Report {
    /// the server had words this device didn't
    pub downloaded: bool,
    /// this device had words the server didn't
    pub uploaded: bool,
}

pub struct Client {
    base: String,
    token: String,
    agent: ureq::Agent,
}

/// HTTP agent: status codes are returned, not errors; 20 s timeout; on Windows, TLS from
/// the system (SChannel + its certificate store).
pub(crate) fn agent() -> ureq::Agent {
    let config = ureq::Agent::config_builder()
        .http_status_as_error(false)
        .timeout_global(Some(std::time::Duration::from_secs(20)));
    #[cfg(windows)]
    let config = config.tls_config(
        ureq::tls::TlsConfig::builder()
            .provider(ureq::tls::TlsProvider::NativeTls)
            .root_certs(ureq::tls::RootCerts::PlatformVerifier)
            .build(),
    );
    config.build().into()
}

impl Client {
    pub fn new(base: &str, token: &str) -> Self {
        let agent = agent();
        Client { base: base.trim_end_matches('/').to_string(), token: token.to_string(), agent }
    }

    /// Exchange a Google / Apple ID token (from the platform's sign-in UI) for a session token.
    pub fn login(base: &str, provider: &str, id_token: &str) -> Result<String, Error> {
        Self::login_body(base, serde_json::json!({ "provider": provider, "id_token": id_token }))
    }

    /// Local development server only (DEV_LOGIN=1).
    pub fn login_dev(base: &str, subject: &str) -> Result<String, Error> {
        Self::login_body(base, serde_json::json!({ "provider": "dev", "subject": subject }))
    }

    fn login_body(base: &str, body: serde_json::Value) -> Result<String, Error> {
        let c = Client::new(base, "");
        let v: serde_json::Value = c.send("POST", "/v1/login", Some(body))?;
        v["token"].as_str().map(str::to_string).ok_or_else(|| Error::Server(200, "no token".into()))
    }

    fn send<T: serde::de::DeserializeOwned>(&self, method: &str, path: &str, body: Option<serde_json::Value>) -> Result<T, Error> {
        let url = format!("{}{}", self.base, path);
        let auth = format!("Bearer {}", self.token);
        let res = match (method, body) {
            ("GET", _) => self.agent.get(&url).header("authorization", &auth).call(),
            ("DELETE", _) => self.agent.delete(&url).header("authorization", &auth).call(),
            ("PUT", Some(b)) => self.agent.put(&url).header("authorization", &auth).send_json(b),
            (_, b) => self.agent.post(&url).header("authorization", &auth).send_json(b.unwrap_or_default()),
        };
        let mut res = res.map_err(|e| Error::Network(e.to_string()))?;
        let status = res.status().as_u16();
        let text = res.body_mut().read_to_string().map_err(|e| Error::Network(e.to_string()))?;
        match status {
            200..=299 | 409 => serde_json::from_str(&text).map_err(|e| Error::Server(status, e.to_string())),
            401 => Err(Error::NotLoggedIn),
            402 => Err(Error::PaymentRequired),
            _ => Err(Error::Server(status, text)),
        }
    }

    /// Download, merge into `local`, upload if needed. `local` holds the merged result.
    pub fn sync(&self, code: &RecoveryCode, local: &mut UserDict) -> Result<Report, Error> {
        let mut downloaded = false;
        for _ in 0..5 {
            let remote: Remote = self.send("GET", "/v1/dict", None)?;
            let theirs = match &remote.blob {
                Some(b) => {
                    let blob = B64.decode(b).map_err(|_| Error::WrongKey)?;
                    let text = String::from_utf8(code.decrypt(&blob)?).map_err(|_| Error::WrongKey)?;
                    UserDict::from_json(&text).map_err(|_| Error::WrongKey)?
                }
                None => UserDict::default(),
            };
            if !local.covers(&theirs) {
                local.merge(&theirs);
                downloaded = true;
            }
            if remote.blob.is_some() && theirs.covers(local) {
                return Ok(Report { downloaded, uploaded: false });
            }
            let blob = B64.encode(code.encrypt(local.to_json().as_bytes()));
            let put = serde_json::to_value(Put { version: remote.version, blob: &blob }).expect("json");
            let v: serde_json::Value = self.send("PUT", "/v1/dict", Some(put))?;
            if v.get("error").is_none() {
                return Ok(Report { downloaded, uploaded: true });
            }
            // another device wrote first: merge its copy too
        }
        Err(Error::Server(409, "too many concurrent writes".into()))
    }

    /// Whether the account already has a synced dictionary (so this is not the first
    /// device, and the existing recovery code is needed).
    pub fn has_data(&self) -> Result<bool, Error> {
        self.send::<Remote>("GET", "/v1/dict", None).map(|r| r.blob.is_some())
    }

    /// The account's subscription state.
    pub fn me(&self) -> Result<Entitlement, Error> {
        self.send("GET", "/v1/me", None)
    }

    /// Report an App Store purchase (StoreKit 2 `Transaction.jwsRepresentation`); the server
    /// verifies Apple's signature and returns the updated state. Finish the transaction after.
    pub fn report_apple(&self, signed_transaction: &str) -> Result<Entitlement, Error> {
        self.send("POST", "/v1/purchase/apple", Some(serde_json::json!({ "signedTransaction": signed_transaction })))
    }

    /// Report a Google Play subscription purchase; the server checks it with Google.
    /// Acknowledge the purchase after this succeeds.
    pub fn report_google(&self, product_id: &str, purchase_token: &str) -> Result<Entitlement, Error> {
        let body = serde_json::json!({ "productId": product_id, "purchaseToken": purchase_token });
        self.send("POST", "/v1/purchase/google", Some(body))
    }

    /// Local development server only (DEV_LOGIN=1): give this account a subscription until
    /// `expires` (ms since the epoch), or for 30 days.
    pub fn grant_dev(&self, expires: Option<u64>) -> Result<Entitlement, Error> {
        let body = expires.map_or_else(|| serde_json::json!({}), |e| serde_json::json!({ "expires": e }));
        self.send("POST", "/v1/purchase/dev", Some(body))
    }

    pub fn logout(&self) -> Result<(), Error> {
        self.send::<serde_json::Value>("POST", "/v1/logout", None).map(|_| ())
    }

    /// Delete the account and everything stored for it.
    pub fn delete_account(&self) -> Result<(), Error> {
        self.send::<serde_json::Value>("DELETE", "/v1/account", None).map(|_| ())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recovery_code_round_trips_and_forgives_typos() {
        let c = RecoveryCode::generate();
        let shown = c.to_display();
        assert_eq!(shown.len(), 32 + 7);
        assert_eq!(RecoveryCode::parse(&shown).unwrap(), c);
        let sloppy = shown.to_lowercase().replace('-', " ").replace('1', "l").replace('0', "o");
        assert_eq!(RecoveryCode::parse(&sloppy).unwrap(), c);
        assert!(RecoveryCode::parse(&shown[..30]).is_err());
        assert!(RecoveryCode::parse("UUUU").is_err());
    }

    #[test]
    fn entitlement_json() {
        let e: Entitlement = serde_json::from_str(
            r#"{"subscribed":true,"expires":1800000000000,"platform":"apple","product_id":"im.taiwan.zhuyin.sync.yearly","required":true}"#,
        )
        .unwrap();
        assert!(e.subscribed && e.may_sync());
        assert_eq!(e.expires, Some(1_800_000_000_000));
        let none: Entitlement =
            serde_json::from_str(r#"{"subscribed":false,"expires":null,"platform":null,"product_id":null}"#).unwrap();
        assert!(!none.required && none.may_sync(), "a server without `required` doesn't block");
        assert!(!Entitlement { required: true, ..none }.may_sync());
    }

    #[test]
    fn encryption_needs_the_same_code() {
        let (a, b) = (RecoveryCode::generate(), RecoveryCode::generate());
        let blob = a.encrypt("課金".as_bytes());
        assert_ne!(&blob[28..], "課金".as_bytes());
        assert_eq!(a.decrypt(&blob).unwrap(), "課金".as_bytes());
        assert!(matches!(b.decrypt(&blob), Err(Error::WrongKey)));
        let mut bad = blob.clone();
        *bad.last_mut().unwrap() ^= 1;
        assert!(matches!(a.decrypt(&bad), Err(Error::WrongKey)));
    }

    /// Needs the local server: `cd sync && npx wrangler dev --port 8788`, then
    /// `ZSP_SYNC_URL=http://localhost:8788 cargo test -p zsp-sync -- --ignored`.
    #[test]
    #[ignore]
    fn two_devices_sync_through_the_server() {
        let base = std::env::var("ZSP_SYNC_URL").unwrap_or_else(|_| "http://localhost:8788".into());
        let who = format!("rust-{}", std::process::id());
        let code = RecoveryCode::generate();
        let phone = Client::new(&base, &Client::login_dev(&base, &who).unwrap());
        let mac = Client::new(&base, &Client::login_dev(&base, &who).unwrap());
        let k = |z: &str| vec![z.to_string()];

        // the paid plan: a server with REQUIRE_SUBSCRIPTION=1 refuses to sync without it
        let me = phone.me().unwrap();
        assert!(!me.subscribed);
        assert_eq!(me.platform, None);
        if me.required {
            assert!(!me.may_sync());
            assert!(matches!(phone.has_data(), Err(Error::PaymentRequired)));
        }
        let me = mac.grant_dev(None).unwrap();
        assert!(me.subscribed && me.may_sync());
        assert_eq!(me.platform.as_deref(), Some("dev"));
        assert_eq!(phone.me().unwrap(), me, "same account");
        assert!(matches!(phone.report_apple("not-a-jws"), Err(Error::Server(400, _))));

        assert!(!phone.has_data().unwrap());
        let (mut p, mut m) = (UserDict::default(), UserDict::default());
        p.learn("課金", &k("ㄎㄜˋㄐㄧㄣ"));
        m.learn("美", &k("ㄇㄟˇ"));
        assert_eq!(phone.sync(&code, &mut p).unwrap(), Report { downloaded: false, uploaded: true });
        assert!(mac.has_data().unwrap());
        assert_eq!(mac.sync(&code, &mut m).unwrap(), Report { downloaded: true, uploaded: true });
        assert_eq!(phone.sync(&code, &mut p).unwrap(), Report { downloaded: true, uploaded: false });
        assert_eq!(p.count("美", &k("ㄇㄟˇ")), 1);
        assert_eq!(m.count("課金", &k("ㄎㄜˋㄐㄧㄣ")), 1);

        // forget on the Mac; the phone's copy must not bring it back
        m.forget("美", &k("ㄇㄟˇ"));
        mac.sync(&code, &mut m).unwrap();
        phone.sync(&code, &mut p).unwrap();
        assert_eq!(p.count("美", &k("ㄇㄟˇ")), 0);

        // nothing new: no upload
        assert_eq!(mac.sync(&code, &mut m).unwrap(), Report { downloaded: false, uploaded: false });

        // a device with another code can't read it and must not overwrite it
        let mut other = UserDict::default();
        assert!(matches!(mac.sync(&RecoveryCode::generate(), &mut other), Err(Error::WrongKey)));

        mac.delete_account().unwrap();
        assert!(matches!(phone.sync(&code, &mut p), Err(Error::NotLoggedIn)));
    }
}
