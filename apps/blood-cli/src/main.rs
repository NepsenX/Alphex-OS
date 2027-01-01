use std::path::PathBuf;
use blood_lang::domains::{parse_domain_policy, DomainKind};
use blood_lang::{parse_policy, BLOOD_LANGUAGE_VERSION};

const DEFAULT_POLICY: &str = include_str!("../../../config/system-update.blood");
const DOMAIN_SELF_TEST: &str = "blood 1\nkind network\nsystem \"Alphex OS\"\np2p max-peers 16\n";

fn usage() {
    eprintln!("Blood {BLOOD_LANGUAGE_VERSION} — Alphex system policy language");
    eprintln!("Usage:");
    eprintln!("  blood --version");
    eprintln!("  blood check [POLICY.blood]");
    eprintln!("  blood show-default");
    eprintln!("  blood --self-test");
    eprintln!("Run update checks with: bloodd --once");
}

fn is_domain_policy(source: &str) -> bool {
    source.lines().any(|raw| {
        let line = raw.split('#').next().unwrap_or("").trim();
        line == "kind" || line.starts_with("kind ")
    })
}

fn kind_label(kind: DomainKind) -> &'static str {
    match kind {
        DomainKind::Kernel => "kernel",
        DomainKind::Crypto => "crypto",
        DomainKind::Network => "network",
        DomainKind::Ai => "ai",
    }
}

fn check_domain(source: &str) {
    match parse_domain_policy(source) {
        Ok(policy) => {
            println!("BLOOD_POLICY=VALID");
            println!("kind={}", kind_label(policy.kind));
            println!("system={}", policy.system_name);
            println!("capability_grants={}", policy.capability_grants.len());
            println!("resource_limits={}", policy.resource_limits.len());
            println!("devices={}", policy.devices.len());
            println!("crypto_suites={}", policy.crypto_suites.len());
            println!("listen={}", policy.listen.as_deref().unwrap_or("unset"));
            println!("bootstrap_peers={}", policy.bootstrap_peers.len());
            println!("allowed_peers={}", policy.allowed_peers.len());
            println!("max_peers={}", policy.max_peers.map_or_else(|| "unset".to_owned(), |v| v.to_string()));
            println!("max_message_bytes={}", policy.max_message_bytes.map_or_else(|| "unset".to_owned(), |v| v.to_string()));
            println!("models={}", policy.models.len());
            println!("telemetry_providers={}", policy.telemetry_providers.len());
            println!("action_classes={}", policy.action_classes.len());
        }
        Err(error) => {
            eprintln!("{error}");
            std::process::exit(1);
        }
    }
}

fn check_update(source: &str) {
    match parse_policy(source) {
        Ok(policy) => {
            println!("BLOOD_POLICY=VALID");
            println!("system={}", policy.system_name);
            println!("channel={}", policy.channel);
            println!("check_interval_seconds={}", policy.interval_seconds);
            println!("signature_required={}", policy.require_signature);
            println!("rollback_required={}", policy.require_rollback);
            println!("release_key_configured={}", policy.signing_key_hex.is_some());
        }
        Err(error) => {
            eprintln!("{error}");
            std::process::exit(1);
        }
    }
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    match args.get(1).map(String::as_str) {
        Some("--version") | Some("-V") => println!("Blood {BLOOD_LANGUAGE_VERSION}"),
        Some("show-default") => print!("{DEFAULT_POLICY}"),
        Some("check") => {
            let path = args.get(2).map(PathBuf::from)
                .unwrap_or_else(|| PathBuf::from("/etc/alphex/system-update.blood"));
            let source_result = std::fs::read_to_string(&path).or_else(|_| {
                if args.get(2).is_none() { Ok(DEFAULT_POLICY.to_owned()) }
                else { Err(std::io::Error::other("could not read policy file")) }
            });
            match source_result {
                Ok(source) => {
                    if is_domain_policy(&source) {
                        check_domain(&source);
                    } else {
                        check_update(&source);
                    }
                }
                Err(error) => { eprintln!("Blood: {error}"); std::process::exit(1); }
            }
        }
        Some("--self-test") => {
            let update_ok = parse_policy(DEFAULT_POLICY).is_ok();
            let domain_ok = parse_domain_policy(DOMAIN_SELF_TEST).is_ok();
            if update_ok && domain_ok {
                println!("BLOOD_LANGUAGE_SELF_TEST=PASS");
            } else {
                eprintln!("BLOOD_LANGUAGE_SELF_TEST=FAIL");
                std::process::exit(1);
            }
        }
        _ => { usage(); std::process::exit(2); }
    }
}
