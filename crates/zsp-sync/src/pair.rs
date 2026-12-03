//! Moving the recovery code to a new device without typing it.
//!
//! Two ways, both shown as a QR code:
//!
//! * **Pairing** (`ZSP:P:…`): the new device makes a one-time X25519 key pair and shows
//!   the public half. A device that already has the code scans it, encrypts the code to
//!   that key and leaves the ciphertext on the server (`/v1/pair/{id}`); the new device
//!   picks it up. The server relays only ciphertext, and the public key travels through
//!   the camera, never through the server, so the server can't swap it for its own.
//!   Both devices must be signed in to the same account, and the slot lives 10 minutes.
//! * **Code** (`ZSP:C:…`): the recovery code itself, for a phone to scan off a computer
//!   screen (computers can't scan). Nothing goes through the server.

use super::{random, Client, Error, RecoveryCode, ALPHABET, CODE_BYTES};
use chacha20poly1305::aead::{Aead, KeyInit};
use chacha20poly1305::{ChaCha20Poly1305, Nonce};
use hkdf::Hkdf;
use sha2::Sha256;
use x25519_dalek::{PublicKey, StaticSecret};

const PAIR_PREFIX: &str = "ZSP:P:";
const CODE_PREFIX: &str = "ZSP:C:";
const ID_BYTES: usize = 16;

fn b32(bytes: &[u8]) -> String {
    let (mut bits, mut n, mut out) = (0u32, 0, String::new());
    for &b in bytes {
        bits = (bits << 8) | b as u32;
        n += 8;
        while n >= 5 {
            n -= 5;
            out.push(ALPHABET[((bits >> n) & 31) as usize] as char);
        }
    }
    if n > 0 {
        out.push(ALPHABET[((bits << (5 - n)) & 31) as usize] as char);
    }
    out
}

fn unb32(text: &str) -> Option<Vec<u8>> {
    let (mut bits, mut n, mut out) = (0u32, 0, Vec::new());
    for c in text.chars() {
        let v = ALPHABET.iter().position(|&a| a as char == c.to_ascii_uppercase())? as u32;
        bits = (bits << 5) | v;
        n += 5;
        if n >= 8 {
            n -= 8;
            out.push((bits >> n) as u8);
        }
    }
    Some(out)
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn unhex(text: &str) -> Option<Vec<u8>> {
    if text.len() % 2 != 0 {
        return None;
    }
    (0..text.len()).step_by(2).map(|i| u8::from_str_radix(text.get(i..i + 2)?, 16).ok()).collect()
}

/// The new device's side of a pairing. Keep it in memory only; `to_state`/`from_state`
/// let a platform shell hold it as a string between FFI calls.
pub struct PairRequest {
    id: [u8; ID_BYTES],
    secret: StaticSecret,
}

impl PairRequest {
    pub fn new() -> Self {
        PairRequest { id: random(), secret: StaticSecret::from(random::<32>()) }
    }

    fn public(&self) -> PublicKey {
        PublicKey::from(&self.secret)
    }

    pub fn id_hex(&self) -> String {
        hex(&self.id)
    }

    /// What the QR code shows.
    pub fn qr_text(&self) -> String {
        format!("{PAIR_PREFIX}{}", b32(&[self.id.as_slice(), self.public().as_bytes()].concat()))
    }

    pub fn to_state(&self) -> String {
        format!("{}{}", hex(&self.id), hex(self.secret.as_bytes()))
    }

    pub fn from_state(state: &str) -> Option<Self> {
        let b = unhex(state)?;
        if b.len() != ID_BYTES + 32 {
            return None;
        }
        let secret: [u8; 32] = b[ID_BYTES..].try_into().ok()?;
        Some(PairRequest { id: b[..ID_BYTES].try_into().ok()?, secret: StaticSecret::from(secret) })
    }

    fn open(&self, sealed: &[u8]) -> Result<RecoveryCode, Error> {
        if sealed.len() < 32 {
            return Err(Error::BadCode);
        }
        let eph = PublicKey::from(<[u8; 32]>::try_from(&sealed[..32]).expect("32 bytes"));
        let shared = self.secret.diffie_hellman(&eph);
        let plain = cipher(shared.as_bytes(), &self.id, eph.as_bytes(), self.public().as_bytes())
            .decrypt(Nonce::from_slice(&[0; 12]), &sealed[32..])
            .map_err(|_| Error::BadCode)?;
        <[u8; CODE_BYTES]>::try_from(plain.as_slice()).map(RecoveryCode).map_err(|_| Error::BadCode)
    }
}

impl Default for PairRequest {
    fn default() -> Self {
        Self::new()
    }
}

/// A fresh key per message (new ephemeral key every time), so a fixed nonce is fine.
fn cipher(shared: &[u8], id: &[u8], eph: &[u8], to: &[u8]) -> ChaCha20Poly1305 {
    let mut key = [0u8; 32];
    Hkdf::<Sha256>::new(Some(b"zhuyin-shuangpin pairing v1"), shared)
        .expand(&[id, eph, to].concat(), &mut key)
        .expect("32 bytes is a valid HKDF length");
    ChaCha20Poly1305::new(&key.into())
}

/// What a scanned QR code turned out to be.
pub enum Scanned {
    /// another device asks for the code: send it with `Client::pair_send`
    Pair { id: [u8; ID_BYTES], to: PublicKey },
    /// the recovery code itself
    Code(RecoveryCode),
}

pub fn parse_qr(text: &str) -> Option<Scanned> {
    let text = text.trim();
    if let Some(rest) = text.strip_prefix(PAIR_PREFIX) {
        let b = unb32(rest)?;
        if b.len() != ID_BYTES + 32 {
            return None;
        }
        let to: [u8; 32] = b[ID_BYTES..].try_into().ok()?;
        return Some(Scanned::Pair { id: b[..ID_BYTES].try_into().ok()?, to: PublicKey::from(to) });
    }
    text.strip_prefix(CODE_PREFIX).and_then(|c| RecoveryCode::parse(c).ok()).map(Scanned::Code)
}

impl RecoveryCode {
    /// What a computer shows for a phone to scan.
    pub fn qr_text(&self) -> String {
        format!("{CODE_PREFIX}{}", self.to_display().replace('-', ""))
    }
}

fn seal(code: &RecoveryCode, id: &[u8; ID_BYTES], to: &PublicKey) -> Vec<u8> {
    let eph = StaticSecret::from(random::<32>());
    let eph_pub = PublicKey::from(&eph);
    let shared = eph.diffie_hellman(to);
    let ct = cipher(shared.as_bytes(), id, eph_pub.as_bytes(), to.as_bytes())
        .encrypt(Nonce::from_slice(&[0; 12]), code.0.as_slice())
        .expect("encryption");
    [eph_pub.as_bytes().as_slice(), &ct].concat()
}

fn pair_error(e: Error) -> Error {
    match e {
        Error::Server(404, _) => Error::PairExpired,
        Error::Server(403, _) => Error::OtherAccount,
        e => e,
    }
}

impl Client {
    /// New device: open the slot (call before showing the QR code).
    pub fn pair_open(&self, req: &PairRequest) -> Result<(), Error> {
        self.send::<serde_json::Value>("POST", "/v1/pair", Some(serde_json::json!({ "id": req.id_hex() })))
            .map(|_| ())
            .map_err(pair_error)
    }

    /// New device: the code, once the other device has sent it; `None` while waiting.
    pub fn pair_poll(&self, req: &PairRequest) -> Result<Option<RecoveryCode>, Error> {
        let v: serde_json::Value = self.send("GET", &format!("/v1/pair/{}", req.id_hex()), None).map_err(pair_error)?;
        match v["blob"].as_str() {
            Some(b) => {
                use base64::Engine as _;
                let sealed = base64::engine::general_purpose::STANDARD.decode(b).map_err(|_| Error::BadCode)?;
                req.open(&sealed).map(Some)
            }
            None => Ok(None),
        }
    }

    /// Device with the code: answer a scanned pairing QR code.
    pub fn pair_send(&self, id: &[u8; ID_BYTES], to: &PublicKey, code: &RecoveryCode) -> Result<(), Error> {
        use base64::Engine as _;
        let blob = base64::engine::general_purpose::STANDARD.encode(seal(code, id, to));
        self.send::<serde_json::Value>("PUT", &format!("/v1/pair/{}", hex(id)), Some(serde_json::json!({ "blob": blob })))
            .map(|_| ())
            .map_err(pair_error)
    }
}

/// QR code modules for `text`, row by row (`true` = dark), and the side length.
/// Medium error correction; draw with a quiet zone of 4 modules around it.
pub fn qr_modules(text: &str) -> Option<(usize, Vec<bool>)> {
    let code = qrcode::QrCode::with_error_correction_level(text.as_bytes(), qrcode::EcLevel::M).ok()?;
    let width = code.width();
    let modules = code.to_colors().into_iter().map(|c| c == qrcode::Color::Dark).collect();
    Some((width, modules))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pairing_moves_the_code_and_nothing_else_can_open_it() {
        let code = RecoveryCode::generate();
        let req = PairRequest::new();
        let qr = req.qr_text();
        assert!(qr.starts_with("ZSP:P:") && qr.len() < 90, "{qr}");
        let Some(Scanned::Pair { id, to }) = parse_qr(&qr) else { panic!("not a pairing code") };
        let sealed = seal(&code, &id, &to);
        assert_eq!(req.open(&sealed).unwrap(), code);
        // the state string survives the trip through the platform shell
        assert_eq!(PairRequest::from_state(&req.to_state()).unwrap().open(&sealed).unwrap(), code);
        // another request (another device, or the server) can't open it
        assert!(PairRequest::new().open(&sealed).is_err());
        let mut bad = sealed.clone();
        *bad.last_mut().unwrap() ^= 1;
        assert!(req.open(&bad).is_err());
    }

    #[test]
    fn code_qr_round_trips() {
        let code = RecoveryCode::generate();
        let Some(Scanned::Code(c)) = parse_qr(&code.qr_text()) else { panic!("not a code") };
        assert_eq!(c, code);
        assert!(parse_qr("https://example.com").is_none());
        assert!(parse_qr("ZSP:P:1234").is_none());
        let (w, m) = qr_modules(&code.qr_text()).unwrap();
        assert_eq!(m.len(), w * w);
    }

    /// Needs the local server, like `two_devices_sync_through_the_server`.
    #[test]
    #[ignore]
    fn pairing_through_the_server() {
        let base = std::env::var("ZSP_SYNC_URL").unwrap_or_else(|_| "http://localhost:8788".into());
        let who = format!("rust-pair-{}", std::process::id());
        let mac = Client::new(&base, &Client::login_dev(&base, &who).unwrap());
        let phone = Client::new(&base, &Client::login_dev(&base, &who).unwrap());
        let stranger = Client::new(&base, &Client::login_dev(&base, &format!("{who}-x")).unwrap());
        let code = RecoveryCode::generate();

        let req = PairRequest::new();
        mac.pair_open(&req).unwrap();
        assert_eq!(mac.pair_poll(&req).unwrap(), None);
        let Some(Scanned::Pair { id, to }) = parse_qr(&req.qr_text()) else { panic!() };
        assert!(matches!(stranger.pair_send(&id, &to, &code), Err(Error::OtherAccount)));
        phone.pair_send(&id, &to, &code).unwrap();
        assert_eq!(mac.pair_poll(&req).unwrap(), Some(code.clone()));
        assert!(matches!(mac.pair_poll(&req), Err(Error::PairExpired)), "read once");
        assert!(matches!(phone.pair_send(&id, &to, &code), Err(Error::PairExpired)));
        mac.delete_account().unwrap();
        stranger.delete_account().unwrap();
    }
}
