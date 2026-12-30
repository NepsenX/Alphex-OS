use std::path::PathBuf;
use blood_lang::{parse_policy, BLOOD_LANGUAGE_VERSION};

const DEFAULT_POLICY: &str = include_str!("../../../config/system-update.blood");

fn usage() {
    eprintln!("Blood {BLOOD_LANGUAGE_VERSION} — Alphex system policy language");
    eprintln!("Usage:");
    eprintln!("  blood --version");
    eprintln!("  blood check [POLICY.blood]");
    eprintln!("  blood show-default");
    eprintln!("  blood --self-test");
    eprintln!("Run update checks with: bloodd --once");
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
                Ok(source) => match parse_policy(&source) {
                    Ok(policy) => {
                        println!("BLOOD_POLICY=VALID");
                        println!("system={}", policy.system_name);
                        println!("channel={}", policy.channel);
                        println!("check_interval_seconds={}", policy.interval_seconds);
                        println!("signature_required={}", policy.require_signature);
                        println!("rollback_required={}", policy.require_rollback);
                        println!("release_key_configured={}", policy.signing_key_hex.is_some());
                    }
                    Err(error) => { eprintln!("{error}"); std::process::exit(1); }
                },
                Err(error) => { eprintln!("Blood: {error}"); std::process::exit(1); }
            }
        }
        Some("--self-test") => {
            if parse_policy(DEFAULT_POLICY).is_ok() {
                println!("BLOOD_LANGUAGE_SELF_TEST=PASS");
            } else {
                eprintln!("BLOOD_LANGUAGE_SELF_TEST=FAIL");
                std::process::exit(1);
            }
        }
        _ => { usage(); std::process::exit(2); }
    }
}
