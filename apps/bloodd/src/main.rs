use std::fs::{self, OpenOptions};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::thread;
use std::time::Duration;
use blood_lang::{parse_policy, sha256_hex, verify_manifest, Policy, UpdateManifest};
use semver::Version;

const SAMPLE_POLICY: &str = include_str!("../../../config/system-update.blood");
const MAX_MANIFEST: u64 = 1024 * 1024;
const MAX_PACKAGE: u64 = 256 * 1024 * 1024;
const CURRENT_VERSION: &str = env!("CARGO_PKG_VERSION");

fn load_policy(path: &Path) -> Result<Policy, String> {
    parse_policy(&fs::read_to_string(path).map_err(|e| e.to_string())?)
        .map_err(|e| e.to_string())
}
fn write_atomic(path: &Path, bytes: &[u8]) -> Result<(), String> {
    let parent = path.parent().ok_or("staging path has no parent")?;
    fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    let temp = path.with_extension(format!("{}.part", std::process::id()));
    let mut file = OpenOptions::new().create(true).truncate(true).write(true)
        .open(&temp).map_err(|e| e.to_string())?;
    file.write_all(bytes).map_err(|e| e.to_string())?;
    file.sync_all().map_err(|e| e.to_string())?;
    fs::rename(&temp, path).map_err(|e| e.to_string())?;
    Ok(())
}
fn fetch_and_stage(policy: &Policy, state: &Path) -> Result<(), String> {
    if policy.signing_key_hex.is_none() {
        return Err("release public key is not configured; update check is fail-closed".into());
    }
    let client = reqwest::blocking::Client::builder()
        .timeout(Duration::from_secs(30))
        .redirect(reqwest::redirect::Policy::none())
        .user_agent(concat!("Alphex-Blood/", env!("CARGO_PKG_VERSION")))
        .build().map_err(|e| e.to_string())?;
    let response = client.get(&policy.manifest_url).send()
        .and_then(reqwest::blocking::Response::error_for_status)
        .map_err(|e| format!("manifest request failed: {e}"))?;
    if response.url().scheme() != "https" { return Err("manifest response was not HTTPS".into()); }
    if response.content_length().is_some_and(|n| n > MAX_MANIFEST) {
        return Err("manifest exceeds the 1 MiB limit".into());
    }
    let mut bytes = Vec::new();
    response.take(MAX_MANIFEST + 1).read_to_end(&mut bytes).map_err(|e| e.to_string())?;
    if bytes.len() as u64 > MAX_MANIFEST { return Err("manifest exceeds the 1 MiB limit".into()); }
    let manifest: UpdateManifest = serde_json::from_slice(&bytes)
        .map_err(|e| format!("invalid manifest JSON: {e}"))?;
    verify_manifest(policy, &manifest).map_err(|e| format!("manifest rejected: {e}"))?;
    let current = Version::parse(CURRENT_VERSION).map_err(|e| e.to_string())?;
    let candidate = Version::parse(&manifest.version).map_err(|e| format!("invalid version: {e}"))?;
    if candidate <= current {
        println!("BLOOD_UPDATE=UP_TO_DATE current={CURRENT_VERSION}");
        return Ok(());
    }
    let response = client.get(&manifest.package_url).send()
        .and_then(reqwest::blocking::Response::error_for_status)
        .map_err(|e| format!("package request failed: {e}"))?;
    if response.url().scheme() != "https" { return Err("package response was not HTTPS".into()); }
    if response.content_length().is_some_and(|n| n > MAX_PACKAGE) {
        return Err("package exceeds the 256 MiB limit".into());
    }
    let mut package = Vec::new();
    response.take(MAX_PACKAGE + 1).read_to_end(&mut package).map_err(|e| e.to_string())?;
    if package.len() as u64 != manifest.package_size { return Err("package size differs from signed manifest".into()); }
    if sha256_hex(&package) != manifest.package_sha256.to_ascii_lowercase() {
        return Err("package SHA-256 differs from signed manifest".into());
    }
    let directory = state.join("staged");
    write_atomic(&directory.join(format!("alphex-{}.bundle", candidate)), &package)?;
    let metadata = serde_json::to_vec_pretty(&manifest).map_err(|e| e.to_string())?;
    write_atomic(&directory.join(format!("alphex-{}.manifest.json", candidate)), &metadata)?;
    println!("BLOOD_UPDATE=STAGED version={} bytes={}", candidate, package.len());
    println!("activation=disabled_until_boot_slots_and_rollback_are_implemented");
    Ok(())
}
fn self_test() -> Result<(), String> {
    let policy = parse_policy(SAMPLE_POLICY).map_err(|e| e.to_string())?;
    if policy.interval_seconds != 21600 || !policy.require_signature || !policy.require_rollback {
        return Err("Blood safety policy self-test failed".into());
    }
    if policy.signing_key_hex.is_some() { return Err("sample policy must not include release key".into()); }
    println!("BLOOD_DAEMON_RUST_SELF_TEST=PASS");
    Ok(())
}
fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.iter().any(|a| a == "--self-test") {
        if let Err(e) = self_test() { eprintln!("{e}"); std::process::exit(1); }
        return;
    }
    let policy_path = args.windows(2).find(|p| p[0] == "--policy")
        .map(|p| PathBuf::from(&p[1]))
        .unwrap_or_else(|| PathBuf::from("config/system-update.blood"));
    let state = args.windows(2).find(|p| p[0] == "--state")
        .map(|p| PathBuf::from(&p[1]))
        .unwrap_or_else(|| PathBuf::from("var/lib/alphex/blood"));
    let policy = match load_policy(&policy_path) {
        Ok(p) => p,
        Err(e) => { eprintln!("BLOOD_POLICY=REJECTED {e}"); std::process::exit(2); }
    };
    if args.iter().any(|a| a == "--check-policy") || args.len() == 1 {
        println!("BLOOD_POLICY=VALID");
        println!("system={}", policy.system_name);
        println!("channel={}", policy.channel);
        println!("interval_seconds={}", policy.interval_seconds);
        println!("signature_required={}", policy.require_signature);
        println!("rollback_required={}", policy.require_rollback);
        println!("release_key_configured={}", policy.signing_key_hex.is_some());
        return;
    }
    if args.iter().any(|a| a == "--once") {
        if let Err(e) = fetch_and_stage(&policy, &state) {
            eprintln!("BLOOD_UPDATE=BLOCKED {e}"); std::process::exit(3);
        }
        return;
    }
    if args.iter().any(|a| a == "--daemon") {
        loop {
            if let Err(e) = fetch_and_stage(&policy, &state) { eprintln!("BLOOD_UPDATE=BLOCKED {e}"); }
            thread::sleep(Duration::from_secs(policy.interval_seconds));
        }
    }
    eprintln!("Usage: bloodd [--self-test | --check-policy | --once | --daemon] [--policy FILE] [--state DIR]");
    std::process::exit(2);
}
