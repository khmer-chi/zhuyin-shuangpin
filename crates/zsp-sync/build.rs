//! Bakes the Google desktop OAuth client secret into the build (see src/oauth.rs):
//! `ZSP_GOOGLE_DESKTOP_SECRET`, else the git-ignored `secrets/google-desktop-client-secret`
//! at the repository root, else empty (desktop Google sign-in then reports MissingSecret).
use std::path::Path;

fn main() {
    println!("cargo:rerun-if-env-changed=ZSP_GOOGLE_DESKTOP_SECRET");
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let file = root.join("secrets/google-desktop-client-secret");
    // watch the file if it exists, else the folder that changes when it appears
    let watch = if file.exists() {
        file.clone()
    } else if root.join("secrets").exists() {
        root.join("secrets")
    } else {
        root.clone()
    };
    println!("cargo:rerun-if-changed={}", watch.display());
    let secret = std::env::var("ZSP_GOOGLE_DESKTOP_SECRET")
        .ok()
        .or_else(|| std::fs::read_to_string(&file).ok())
        .map(|s| s.trim().to_string())
        .unwrap_or_default();
    println!("cargo:rustc-env=ZSP_GOOGLE_DESKTOP_SECRET_BUILT={secret}");
}
