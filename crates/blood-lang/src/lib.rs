//! Blood is Alphex's declarative system policy language, parsed and enforced by Rust.
pub mod domains;
pub const BLOOD_LANGUAGE_VERSION: &str = "1.0.0";
use ed25519_dalek::{Signature, Verifier, VerifyingKey};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct BloodError { pub line: usize, pub message: String }
impl core::fmt::Display for BloodError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        write!(f, "Blood line {}: {}", self.line, self.message)
    }
}
impl std::error::Error for BloodError {}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Policy {
    pub format_version: u32,
    pub system_name: String,
    pub channel: String,
    pub manifest_url: String,
    pub check_on_boot: bool,
    pub interval_seconds: u64,
    pub signing_key_hex: Option<String>,
    pub require_signature: bool,
    pub require_rollback: bool,
    pub install_strategy: String,
}
#[derive(Clone, Debug, Deserialize, Serialize, Eq, PartialEq)]
pub struct UpdateManifest {
    pub schema_version: u32,
    pub product: String,
    pub channel: String,
    pub version: String,
    pub package_url: String,
    pub package_sha256: String,
    pub package_size: u64,
    pub signature: String,
}
impl UpdateManifest {
    pub fn signed_payload(&self) -> String {
        format!(
            "ALPHEX-BLOOD-UPDATE-V1\n{}\n{}\n{}\n{}\n{}\n{}\n{}",
            self.schema_version, self.product, self.channel, self.version,
            self.package_url, self.package_size, self.package_sha256.to_ascii_lowercase()
        )
    }
}
fn fail(line: usize, message: impl Into<String>) -> BloodError {
    BloodError { line, message: message.into() }
}
fn scalar(raw: &str, line: usize) -> Result<String, BloodError> {
    let value = raw.trim();
    if value.is_empty() { return Err(fail(line, "expected a value")); }
    if value.starts_with('"') && value.ends_with('"') && value.len() >= 2 {
        Ok(value[1..value.len() - 1].to_owned())
    } else { Ok(value.to_owned()) }
}
fn parse_interval(value: &str, line: usize) -> Result<u64, BloodError> {
    let split = value.find(|c: char| !c.is_ascii_digit())
        .ok_or_else(|| fail(line, "interval needs a unit: 30m, 6h, or 1d"))?;
    let amount: u64 = value[..split].parse().map_err(|_| fail(line, "invalid interval"))?;
    let multiplier = match &value[split..] {
        "m" => 60, "h" => 3600, "d" => 86400,
        _ => return Err(fail(line, "interval unit must be m, h, or d")),
    };
    let seconds = amount.checked_mul(multiplier).ok_or_else(|| fail(line, "interval overflow"))?;
    if !(60..=31_536_000).contains(&seconds) {
        return Err(fail(line, "interval must be between one minute and one year"));
    }
    Ok(seconds)
}
pub fn parse_policy(source: &str) -> Result<Policy, BloodError> {
    let mut p = Policy {
        format_version: 0, system_name: String::new(), channel: String::new(),
        manifest_url: String::new(), check_on_boot: false, interval_seconds: 0,
        signing_key_hex: None, require_signature: false, require_rollback: false,
        install_strategy: String::new(),
    };
    for (index, raw) in source.lines().enumerate() {
        let n = index + 1;
        let line = raw.split('#').next().unwrap_or("").trim();
        if line.is_empty() { continue; }
        let mut words = line.splitn(2, char::is_whitespace);
        let command = words.next().unwrap_or("");
        let rest = words.next().unwrap_or("").trim();
        match command {
            "blood" => {
                if rest != "1" || p.format_version != 0 { return Err(fail(n, "declare exactly one blood 1 header")); }
                p.format_version = 1;
            }
            "system" => p.system_name = scalar(rest, n)?,
            "channel" => {
                p.channel = scalar(rest, n)?;
                if !matches!(p.channel.as_str(), "stable" | "beta" | "nightly") {
                    return Err(fail(n, "channel must be stable, beta, or nightly"));
                }
            }
            "source" => {
                p.manifest_url = scalar(rest, n)?;
                if !p.manifest_url.starts_with("https://") { return Err(fail(n, "update source must use HTTPS")); }
            }
            "check" => {
                let mut parts = rest.split_whitespace();
                match (parts.next(), parts.next(), parts.next()) {
                    (Some("boot"), None, None) => p.check_on_boot = true,
                    (Some("interval"), Some(value), None) => p.interval_seconds = parse_interval(value, n)?,
                    _ => return Err(fail(n, "use check boot or check interval 6h")),
                }
            }
            "key" => {
                if rest == "unset" { p.signing_key_hex = None; }
                else {
                    let value = scalar(rest, n)?;
                    let bytes = hex::decode(&value).map_err(|_| fail(n, "key must be hexadecimal"))?;
                    if bytes.len() != 32 { return Err(fail(n, "Ed25519 public key must be 32 bytes")); }
                    p.signing_key_hex = Some(value.to_ascii_lowercase());
                }
            }
            "require" => match rest {
                "signature ed25519" => p.require_signature = true,
                "rollback" => p.require_rollback = true,
                _ => return Err(fail(n, "unsupported require directive")),
            },
            "install" => {
                p.install_strategy = scalar(rest, n)?;
                if p.install_strategy != "stage_then_reboot" {
                    return Err(fail(n, "only stage_then_reboot is supported"));
                }
            }
            _ => return Err(fail(n, format!("unknown directive: {command}"))),
        }
    }
    if p.format_version != 1 || p.system_name.is_empty() || p.channel.is_empty()
        || p.manifest_url.is_empty() || p.interval_seconds == 0
        || !p.require_signature || !p.require_rollback || p.install_strategy.is_empty()
    {
        return Err(fail(1, "incomplete policy: system, channel, HTTPS source, interval, signature, rollback and install are required"));
    }
    Ok(p)
}
pub fn sha256_hex(bytes: &[u8]) -> String { hex::encode(Sha256::digest(bytes)) }
pub fn verify_signature(public_key_hex: &str, signature_hex: &str, payload: &[u8]) -> Result<(), String> {
    let key_bytes = hex::decode(public_key_hex).map_err(|_| "invalid public key encoding")?;
    let key_array: [u8; 32] = key_bytes.try_into().map_err(|_| "public key must be 32 bytes")?;
    let key = VerifyingKey::from_bytes(&key_array).map_err(|_| "invalid Ed25519 public key")?;
    let signature_bytes = hex::decode(signature_hex).map_err(|_| "invalid signature encoding")?;
    let signature = Signature::from_slice(&signature_bytes).map_err(|_| "signature must be 64 bytes")?;
    key.verify(payload, &signature).map_err(|_| "manifest signature verification failed".into())
}
pub fn verify_manifest(policy: &Policy, manifest: &UpdateManifest) -> Result<(), String> {
    if !policy.require_signature || !policy.require_rollback {
        return Err("signature and rollback are mandatory in Blood policy".into());
    }
    if manifest.schema_version != 1 || manifest.product != "alphex-os" {
        return Err("manifest schema or product is not supported".into());
    }
    if manifest.channel != policy.channel { return Err("manifest channel differs from policy".into()); }
    if !manifest.package_url.starts_with("https://") { return Err("package URL must use HTTPS".into()); }
    if manifest.package_size == 0 || manifest.package_size > 268_435_456 {
        return Err("package size is outside the 1..256 MiB limit".into());
    }
    if manifest.package_sha256.len() != 64
        || hex::decode(&manifest.package_sha256).map_or(true, |bytes| bytes.len() != 32)
    {
        return Err("package SHA-256 must contain 64 hexadecimal characters".into());
    }
    let key = policy.signing_key_hex.as_ref().ok_or_else(|| "release public key is not configured".to_owned())?;
    verify_signature(key, &manifest.signature, manifest.signed_payload().as_bytes())
}
#[cfg(test)]
mod tests {
    use super::*;
    const POLICY: &str = "blood 1\nsystem \"Alphex OS\"\nchannel stable\nsource \"https://updates.example.invalid/manifest.json\"\ncheck boot\ncheck interval 6h\nkey unset\nrequire signature ed25519\nrequire rollback\ninstall stage_then_reboot\n";
    #[test]
    fn parses_policy_and_keeps_key_unset() {
        let p = parse_policy(POLICY).unwrap();
        assert_eq!(p.interval_seconds, 21600);
        assert!(p.check_on_boot && p.require_signature && p.require_rollback);
        assert!(p.signing_key_hex.is_none());
    }
    #[test]
    fn rejects_http_and_unknown_commands() {
        assert!(parse_policy(&POLICY.replace("https://", "http://")).is_err());
        assert!(parse_policy(&POLICY.replace("install stage_then_reboot", "execute shell")).is_err());
    }
    #[test]
    fn sha256_is_stable() {
        assert_eq!(sha256_hex(b"abc"), "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad");
    }
}
