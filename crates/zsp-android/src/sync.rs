//! Encrypted sync of the learned words (`zsp-sync`) for the 同步 screen.
//!
//! Every network call blocks; Kotlin runs them off the main thread. Results are
//! tab-separated: "ok" and the payload, or an error kind and a message for the user.
//! Kinds: bad_code, wrong_key, not_logged_in, payment_required, pair_expired, other_account,
//! not_our_qr, network, server, not_ready.

use zsp_core::UserDict;
use zsp_sync::{Client, Entitlement, Error, RecoveryCode};

use crate::Ime;

fn fail(e: &Error) -> String {
    let kind = match e {
        Error::BadCode => "bad_code",
        Error::WrongKey => "wrong_key",
        Error::NotLoggedIn => "not_logged_in",
        Error::PaymentRequired => "payment_required",
        Error::PairExpired => "pair_expired",
        Error::OtherAccount => "other_account",
        Error::Network(_) => "network",
        Error::Server(..) => "server",
    };
    let msg: String = e.to_string().replace(['\t', '\n', '\r'], " ").chars().take(200).collect();
    format!("{kind}\t{msg}")
}

fn done(r: Result<(), Error>) -> String {
    r.map_or_else(|e| fail(&e), |_| "ok".to_string())
}

/// Exchange a Google ID token for a session token: "ok\t<token>".
pub fn login(base: &str, provider: &str, id_token: &str) -> String {
    Client::login(base, provider, id_token).map_or_else(|e| fail(&e), |t| format!("ok\t{t}"))
}

/// A fresh recovery code, as shown to the user ("XXXX-XXXX-…").
pub fn new_code() -> String {
    RecoveryCode::generate().to_display()
}

/// A typed recovery code in its display form, or None if it is mistyped.
pub fn normalize_code(text: &str) -> Option<String> {
    RecoveryCode::parse(text).ok().map(|c| c.to_display())
}

/// New device: a pairing request "<state>\t<qr text>"; keep the state in memory only.
pub fn pair_new() -> String {
    let r = zsp_sync::PairRequest::new();
    format!("{}\t{}", r.to_state(), r.qr_text())
}

/// New device: open the slot on the server: "ok".
pub fn pair_open(base: &str, token: &str, state: &str) -> String {
    match zsp_sync::PairRequest::from_state(state) {
        Some(r) => done(Client::new(base, token).pair_open(&r)),
        None => fail(&Error::BadCode),
    }
}

/// New device: "ok\t<code>" once sent, "ok\t" while waiting.
pub fn pair_poll(base: &str, token: &str, state: &str) -> String {
    match zsp_sync::PairRequest::from_state(state) {
        Some(r) => Client::new(base, token)
            .pair_poll(&r)
            .map_or_else(|e| fail(&e), |c| format!("ok\t{}", c.map(|c| c.to_display()).unwrap_or_default())),
        None => fail(&Error::BadCode),
    }
}

/// A scanned QR code: another device's pairing request is answered with `code` ("ok\tsent");
/// a recovery code is returned ("ok\tcode\t<code>"); anything else is "not_our_qr".
pub fn scan(base: &str, token: &str, qr: &str, code: Option<&str>) -> String {
    match zsp_sync::parse_qr(qr) {
        Some(zsp_sync::Scanned::Code(c)) => format!("ok\tcode\t{}", c.to_display()),
        Some(zsp_sync::Scanned::Pair { id, to }) => match code.map(RecoveryCode::parse) {
            Some(Ok(c)) => Client::new(base, token).pair_send(&id, &to, &c).map_or_else(|e| fail(&e), |_| "ok\tsent".into()),
            _ => "no_code\t這台裝置還沒有復原碼，請改掃另一台裝置上的 QR code".into(),
        },
        None => "not_our_qr\t這不是注音雙拼的 QR code".into(),
    }
}

/// The QR text that carries the recovery code itself.
pub fn code_qr_text(code: &str) -> Option<String> {
    RecoveryCode::parse(code).ok().map(|c| c.qr_text())
}

/// QR modules: "<width>\t<'1'/'0' × width²>".
pub fn qr_modules(text: &str) -> Option<String> {
    zsp_sync::qr_modules(text).map(|(w, m)| format!("{w}\t{}", m.iter().map(|&d| if d { '1' } else { '0' }).collect::<String>()))
}

/// "ok\t1" if the account already has synced data (another device made the code).
pub fn has_data(base: &str, token: &str) -> String {
    Client::new(base, token).has_data().map_or_else(|e| fail(&e), |b| format!("ok\t{}", b as u8))
}

/// Sync a copy of the user dictionary: "ok\t<downloaded 0/1>\t<uploaded 0/1>", and
/// the merged copy when it has words the device didn't (to hand to `Ime::absorb`).
pub fn sync(base: &str, token: &str, code: &str, mut local: UserDict) -> (String, Option<UserDict>) {
    let code = match RecoveryCode::parse(code) {
        Ok(c) => c,
        Err(e) => return (fail(&e), None),
    };
    match Client::new(base, token).sync(&code, &mut local) {
        Ok(r) => (format!("ok\t{}\t{}", r.downloaded as u8, r.uploaded as u8), r.downloaded.then_some(local)),
        Err(e) => (fail(&e), None),
    }
}

/// "ok\t<subscribed 0/1>\t<expires ms, 0 if none>\t<platform>\t<product id>\t<required 0/1>".
fn plan(r: Result<Entitlement, Error>) -> String {
    match r {
        Ok(e) => format!(
            "ok\t{}\t{}\t{}\t{}\t{}",
            e.subscribed as u8,
            e.expires.unwrap_or(0),
            e.platform.unwrap_or_default(),
            e.product_id.unwrap_or_default(),
            e.required as u8
        ),
        Err(e) => fail(&e),
    }
}

/// The account's sync plan (see `plan`).
pub fn me(base: &str, token: &str) -> String {
    plan(Client::new(base, token).me())
}

/// Report a Play subscription purchase for the server to check with Google; the plan after.
pub fn report_google(base: &str, token: &str, product_id: &str, purchase_token: &str) -> String {
    plan(Client::new(base, token).report_google(product_id, purchase_token))
}

pub fn logout(base: &str, token: &str) -> String {
    done(Client::new(base, token).logout())
}

pub fn delete_account(base: &str, token: &str) -> String {
    done(Client::new(base, token).delete_account())
}

impl Ime {
    /// Merge synced words into the live dictionary and save user.json. The network
    /// part runs on a copy, so typing isn't blocked meanwhile; merging is order-free,
    /// so words learned during the sync are kept. True if anything changed.
    pub fn absorb(&mut self, synced: &UserDict) -> bool {
        if self.engine.user.covers(synced) {
            return false;
        }
        self.engine.user.merge(synced);
        self.save();
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn tmp() -> PathBuf {
        let n = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos();
        let d = std::env::temp_dir().join(format!("zsp-android-sync-{}-{n}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    fn k(z: &str) -> Vec<String> {
        vec![z.to_string()]
    }

    #[test]
    fn codes_round_trip_and_reject_typos() {
        let c = new_code();
        assert_eq!(c.len(), 39);
        assert_eq!(normalize_code(&c.to_lowercase().replace('-', " ")).as_deref(), Some(c.as_str()));
        assert_eq!(normalize_code(&c[..20]), None);
        assert_eq!(normalize_code("not a code"), None);
    }

    #[test]
    fn errors_are_one_line_with_a_kind() {
        let (r, merged) = sync("http://127.0.0.1:9", "t", "bad", UserDict::default());
        assert!(r.starts_with("bad_code\t"), "{r}");
        assert!(merged.is_none());
        let (r, _) = sync("http://127.0.0.1:9", "t", &new_code(), UserDict::default());
        assert!(r.starts_with("network\t"), "{r}");
        assert_eq!(r.matches('\t').count(), 1);
        assert!(!r.contains('\n'));
        assert!(login("http://127.0.0.1:9", "google", "x").starts_with("network\t"));
        assert!(logout("http://127.0.0.1:9", "t").starts_with("network\t"));
        assert!(me("http://127.0.0.1:9", "t").starts_with("network\t"));
        assert!(fail(&Error::PaymentRequired).starts_with("payment_required\t"));
    }

    #[test]
    fn plan_is_one_line() {
        let e = Entitlement {
            subscribed: true,
            expires: Some(1_800_000_000_000),
            platform: Some("google".into()),
            product_id: Some("im.taiwan.zhuyin.sync.yearly".into()),
            required: true,
        };
        assert_eq!(plan(Ok(e)), "ok\t1\t1800000000000\tgoogle\tim.taiwan.zhuyin.sync.yearly\t1");
        let none = Entitlement { subscribed: false, expires: None, platform: None, product_id: None, required: false };
        assert_eq!(plan(Ok(none)), "ok\t0\t0\t\t\t0");
    }

    #[test]
    fn absorb_merges_and_saves() {
        let dir = tmp();
        let mut ime = Ime::new(&dir, &dir).unwrap();
        ime.engine.user.learn("課金", &k("ㄎㄜˋㄐㄧㄣ"));
        let mut other = UserDict::default();
        other.learn("美", &k("ㄇㄟˇ"));
        assert!(ime.absorb(&other));
        assert!(!ime.absorb(&other));
        assert_eq!(ime.engine.user.count("課金", &k("ㄎㄜˋㄐㄧㄣ")), 1);
        let saved = UserDict::from_json(&std::fs::read_to_string(dir.join("user.json")).unwrap()).unwrap();
        assert_eq!(saved.count("美", &k("ㄇㄟˇ")), 1);
        assert_eq!(saved.device(), ime.engine.user.device());
    }

    /// The JNI-level flow against a local server with DEV_LOGIN=1:
    /// `cd sync && npx wrangler dev --port 8789`, then
    /// `ZSP_SYNC_URL=http://localhost:8789 cargo test -p zsp-android -- --ignored`.
    #[test]
    #[ignore]
    fn two_phones_sync_through_the_server() {
        let base = std::env::var("ZSP_SYNC_URL").unwrap_or_else(|_| "http://localhost:8789".into());
        let who = format!("android-{}", std::process::id());
        let (d1, d2) = (tmp(), tmp());
        let (mut a, mut b) = (Ime::new(&d1, &d1).unwrap(), Ime::new(&d2, &d2).unwrap());
        let ta = Client::login_dev(&base, &who).unwrap();
        let tb = Client::login_dev(&base, &who).unwrap();

        // the paid plan: needed only when the server says so
        let m = me(&base, &ta);
        assert!(m.starts_with("ok\t0\t0\t\t\t"), "{m}");
        if m.ends_with("\t1") {
            assert!(has_data(&base, &ta).starts_with("payment_required\t"));
        }
        assert!(report_google(&base, &ta, "im.taiwan.zhuyin.sync.yearly", "bogus").starts_with("server\t"));
        Client::new(&base, &ta).grant_dev(None).unwrap();
        assert!(me(&base, &tb).starts_with("ok\t1\t"));

        // first phone: no data yet, so it makes the code
        assert_eq!(has_data(&base, &ta), "ok\t0");
        let code = new_code();
        a.engine.user.learn("課金", &k("ㄎㄜˋㄐㄧㄣ"));
        let (r, merged) = sync(&base, &ta, &code, a.engine.user.clone());
        assert_eq!(r, "ok\t0\t1");
        assert!(merged.is_none());

        // second phone types the code (sloppily)
        assert_eq!(has_data(&base, &tb), "ok\t1");
        let typed = normalize_code(&code.to_lowercase()).unwrap();
        b.engine.user.learn("美", &k("ㄇㄟˇ"));
        let (r, merged) = sync(&base, &tb, &typed, b.engine.user.clone());
        assert_eq!(r, "ok\t1\t1");
        b.engine.user.learn("美", &k("ㄇㄟˇ")); // typed meanwhile: must survive the merge
        assert!(b.absorb(&merged.unwrap()));
        assert_eq!(b.engine.user.count("課金", &k("ㄎㄜˋㄐㄧㄣ")), 1);
        assert_eq!(b.engine.user.count("美", &k("ㄇㄟˇ")), 2);
        let saved = std::fs::read_to_string(d2.join("user.json")).unwrap();
        assert!(saved.contains("課金"));

        let (r, merged) = sync(&base, &ta, &code, a.engine.user.clone());
        assert_eq!(r, "ok\t1\t0");
        a.absorb(&merged.unwrap());
        assert_eq!(a.engine.user.count("美", &k("ㄇㄟˇ")), 1);

        // the wrong code can't read it
        let (r, _) = sync(&base, &ta, &new_code(), a.engine.user.clone());
        assert!(r.starts_with("wrong_key\t"), "{r}");

        assert_eq!(logout(&base, &tb), "ok");
        assert!(has_data(&base, &tb).starts_with("not_logged_in\t"));
        assert_eq!(delete_account(&base, &ta), "ok");
        assert!(has_data(&base, &ta).starts_with("not_logged_in\t"));
    }
}
