//! Blood policy domains beyond update policy: kernel, crypto, network and ai.
//!
//! The grammar stays line-oriented and declarative. This module is dependency-free
//! so it can be unit-tested in isolation; lib.rs re-exports it as `blood_lang::domains`.

use std::fmt;

pub const BLOOD_DOMAIN_VERSION: &str = "1.0.0";

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct DomainError {
    pub line: usize,
    pub message: String,
}

impl fmt::Display for DomainError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Blood line {}: {}", self.line, self.message)
    }
}
impl std::error::Error for DomainError {}

fn fail(line: usize, message: impl Into<String>) -> DomainError {
    DomainError {
        line,
        message: message.into(),
    }
}

fn strip_comment(raw: &str) -> &str {
    let mut in_quotes = false;
    for (index, byte) in raw.bytes().enumerate() {
        match byte {
            b'"' => in_quotes = !in_quotes,
            b'#' if !in_quotes => return &raw[..index],
            _ => {}
        }
    }
    raw
}

fn scalar(raw: &str, line: usize) -> Result<String, DomainError> {
    let value = raw.trim();
    if value.is_empty() {
        return Err(fail(line, "expected a value"));
    }
    if let Some(rest) = value.strip_prefix('"') {
        let inner = rest
            .strip_suffix('"')
            .ok_or_else(|| fail(line, "unterminated quoted value"))?;
        if inner.contains('"') {
            return Err(fail(line, "unexpected quote in value"));
        }
        if inner.is_empty() {
            return Err(fail(line, "expected a value"));
        }
        return Ok(inner.to_owned());
    }
    Ok(value.to_owned())
}

fn parse_decimal_u64(token: &str, line: usize, message: &'static str) -> Result<u64, DomainError> {
    if token.is_empty() || !token.bytes().all(|b| b.is_ascii_digit()) {
        return Err(fail(line, message));
    }
    token.parse::<u64>().map_err(|_| fail(line, message))
}

fn valid_name(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 128
        && value
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-' | b':' | b'@' | b'/'))
}

fn valid_endpoint(value: &str) -> bool {
    let Some((host, port)) = value.rsplit_once(':') else {
        return false;
    };
    let host_ok = if let Some(inner) = host.strip_prefix('[').and_then(|h| h.strip_suffix(']')) {
        !inner.is_empty()
            && inner
                .bytes()
                .all(|b| b.is_ascii_hexdigit() || matches!(b, b':' | b'.'))
    } else {
        !host.is_empty()
            && host
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-'))
    };
    if !host_ok {
        return false;
    }
    if port.is_empty() || !port.bytes().all(|b| b.is_ascii_digit()) {
        return false;
    }
    matches!(port.parse::<u16>(), Ok(1..=65535))
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DomainKind {
    Kernel,
    Crypto,
    Network,
    Ai,
}

impl DomainKind {
    fn parse(value: &str) -> Option<Self> {
        match value {
            "kernel" => Some(Self::Kernel),
            "crypto" => Some(Self::Crypto),
            "network" => Some(Self::Network),
            "ai" => Some(Self::Ai),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CapabilityName {
    ReadTelemetry,
    SpawnTask,
    ReadStorage,
    WriteStorage,
    Network,
    Accelerator,
    ManageServices,
    UpdateSystem,
}

impl CapabilityName {
    fn parse(value: &str) -> Option<Self> {
        match value {
            "read-telemetry" => Some(Self::ReadTelemetry),
            "spawn-task" => Some(Self::SpawnTask),
            "read-storage" => Some(Self::ReadStorage),
            "write-storage" => Some(Self::WriteStorage),
            "network" => Some(Self::Network),
            "accelerator" => Some(Self::Accelerator),
            "manage-services" => Some(Self::ManageServices),
            "update-system" => Some(Self::UpdateSystem),
            _ => None,
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CapabilityGrant {
    pub service: String,
    pub capability: CapabilityName,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ResourceLimit {
    pub service: String,
    pub resource: String,
    pub value: u64,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct DomainPolicy {
    pub kind: DomainKind,
    pub system_name: String,
    pub capability_grants: Vec<CapabilityGrant>,
    pub resource_limits: Vec<ResourceLimit>,
    pub devices: Vec<String>,
    pub crypto_suites: Vec<String>,
    pub listen: Option<String>,
    pub bootstrap_peers: Vec<String>,
    pub allowed_peers: Vec<String>,
    pub max_peers: Option<u32>,
    pub max_message_bytes: Option<u32>,
    pub models: Vec<String>,
    pub telemetry_providers: Vec<String>,
    pub action_classes: Vec<String>,
}

fn require_kind(current: Option<DomainKind>, expected: DomainKind, line: usize) -> Result<(), DomainError> {
    match current {
        None => Err(fail(line, "kind must be declared before domain directives")),
        Some(kind) if kind == expected => Ok(()),
        Some(_) => Err(fail(line, "directive is not allowed in this policy kind")),
    }
}

pub fn parse_domain_policy(source: &str) -> Result<DomainPolicy, DomainError> {
    let mut header_seen = false;
    let mut kind: Option<DomainKind> = None;
    let mut system_seen = false;
    let mut system_name = String::new();
    let mut policy = DomainPolicy {
        kind: DomainKind::Kernel,
        system_name: String::new(),
        capability_grants: Vec::new(),
        resource_limits: Vec::new(),
        devices: Vec::new(),
        crypto_suites: Vec::new(),
        listen: None,
        bootstrap_peers: Vec::new(),
        allowed_peers: Vec::new(),
        max_peers: None,
        max_message_bytes: None,
        models: Vec::new(),
        telemetry_providers: Vec::new(),
        action_classes: Vec::new(),
    };

    for (index, raw) in source.lines().enumerate() {
        let n = index + 1;
        let line = strip_comment(raw).trim();
        if line.is_empty() {
            continue;
        }
        let mut words = line.split_whitespace();
        let command = words.next().unwrap_or("");
        let rest: Vec<&str> = words.collect();
        match command {
            "blood" => {
                if rest.as_slice() != ["1"] || header_seen {
                    return Err(fail(n, "declare exactly one blood 1 header"));
                }
                header_seen = true;
            }
            "kind" => {
                if rest.len() != 1 || kind.is_some() {
                    return Err(fail(n, "declare exactly one kind kernel|crypto|network|ai"));
                }
                kind = Some(DomainKind::parse(rest[0]).ok_or_else(|| {
                    fail(n, "kind must be kernel, crypto, network, or ai")
                })?);
            }
            "system" => {
                if system_seen {
                    return Err(fail(n, "declare exactly one system directive"));
                }
                system_name = scalar(&line["system".len()..], n)?;
                system_seen = true;
            }
            _ => {
                let Some(current_kind) = kind else {
                    return Err(fail(n, "kind must be declared before domain directives"));
                };
                match command {
                    "capability" => {
                        require_kind(Some(current_kind), DomainKind::Kernel, n)?;
                        if rest.len() != 3 || rest[0] != "grant" || !valid_name(rest[1]) {
                            return Err(fail(n, "use capability grant <service> <capability>"));
                        }
                        let capability = CapabilityName::parse(rest[2])
                            .ok_or_else(|| fail(n, "unknown capability name"))?;
                        policy.capability_grants.push(CapabilityGrant {
                            service: rest[1].to_owned(),
                            capability,
                        });
                    }
                    "limit" => {
                        require_kind(Some(current_kind), DomainKind::Kernel, n)?;
                        if rest.len() != 3 || !valid_name(rest[0]) {
                            return Err(fail(n, "use limit <service> memory|cpu-millis <value>"));
                        }
                        if !matches!(rest[1], "memory" | "cpu-millis") {
                            return Err(fail(n, "limit resource must be memory or cpu-millis"));
                        }
                        let value = parse_decimal_u64(rest[2], n, "invalid limit value")?;
                        if value == 0 || value > (1_u64 << 40) {
                            return Err(fail(n, "limit value is outside allowed bounds"));
                        }
                        policy.resource_limits.push(ResourceLimit {
                            service: rest[0].to_owned(),
                            resource: rest[1].to_owned(),
                            value,
                        });
                    }
                    "device" => {
                        require_kind(Some(current_kind), DomainKind::Kernel, n)?;
                        if rest.len() != 2 || rest[0] != "allow" || !valid_name(rest[1]) {
                            return Err(fail(n, "use device allow <name>"));
                        }
                        policy.devices.push(rest[1].to_owned());
                    }
                    "crypto" => {
                        require_kind(Some(current_kind), DomainKind::Crypto, n)?;
                        if rest.len() != 2 || rest[0] != "allow" {
                            return Err(fail(n, "use crypto allow <suite>"));
                        }
                        if !matches!(rest[1], "ed25519" | "x25519" | "chacha20poly1305" | "xchacha20poly1305" | "sha256" | "blake3") {
                            return Err(fail(n, "unsupported crypto suite"));
                        }
                        policy.crypto_suites.push(rest[1].to_owned());
                    }
                    "p2p" => {
                        require_kind(Some(current_kind), DomainKind::Network, n)?;
                        if rest.is_empty() {
                            return Err(fail(n, "missing p2p directive"));
                        }
                        match rest[0] {
                            "listen" if rest.len() == 2 => {
                                if policy.listen.is_some() {
                                    return Err(fail(n, "duplicate p2p listen directive"));
                                }
                                if !valid_endpoint(rest[1]) {
                                    return Err(fail(n, "invalid listen endpoint"));
                                }
                                policy.listen = Some(rest[1].to_owned());
                            }
                            "bootstrap" if rest.len() == 2 => {
                                let Some((id, endpoint)) = rest[1].split_once('@') else {
                                    return Err(fail(n, "use p2p bootstrap <node-id>@host:port"));
                                };
                                if !valid_name(id) || !valid_endpoint(endpoint) {
                                    return Err(fail(n, "invalid bootstrap peer"));
                                }
                                policy.bootstrap_peers.push(rest[1].to_owned());
                            }
                            "allow-peer" if rest.len() == 2 => {
                                if !valid_name(rest[1]) {
                                    return Err(fail(n, "invalid peer id"));
                                }
                                policy.allowed_peers.push(rest[1].to_owned());
                            }
                            "max-peers" if rest.len() == 2 => {
                                if policy.max_peers.is_some() {
                                    return Err(fail(n, "duplicate p2p max-peers directive"));
                                }
                                let value = parse_decimal_u64(rest[1], n, "invalid max-peers")?;
                                if !(1..=1024).contains(&value) {
                                    return Err(fail(n, "max-peers must be 1..=1024"));
                                }
                                policy.max_peers = Some(value as u32);
                            }
                            "max-message-bytes" if rest.len() == 2 => {
                                if policy.max_message_bytes.is_some() {
                                    return Err(fail(n, "duplicate p2p max-message-bytes directive"));
                                }
                                let value = parse_decimal_u64(rest[1], n, "invalid max-message-bytes")?;
                                if !(1..=16 * 1024 * 1024).contains(&value) {
                                    return Err(fail(n, "max-message-bytes must be 1..=16 MiB"));
                                }
                                policy.max_message_bytes = Some(value as u32);
                            }
                            _ => return Err(fail(n, "unsupported p2p directive")),
                        }
                    }
                    "model" => {
                        require_kind(Some(current_kind), DomainKind::Ai, n)?;
                        if rest.len() != 2 || rest[0] != "allow" || !valid_name(rest[1]) {
                            return Err(fail(n, "use model allow <model-id>"));
                        }
                        policy.models.push(rest[1].to_owned());
                    }
                    "telemetry" => {
                        require_kind(Some(current_kind), DomainKind::Ai, n)?;
                        if rest.len() != 2 || rest[0] != "provider" || !valid_name(rest[1]) {
                            return Err(fail(n, "use telemetry provider <name>"));
                        }
                        policy.telemetry_providers.push(rest[1].to_owned());
                    }
                    "action" => {
                        require_kind(Some(current_kind), DomainKind::Ai, n)?;
                        if rest.len() != 2 || rest[0] != "allow" {
                            return Err(fail(n, "use action allow <class>"));
                        }
                        if !matches!(rest[1], "advisory" | "segmentation" | "placement" | "security") {
                            return Err(fail(n, "unsupported action class"));
                        }
                        policy.action_classes.push(rest[1].to_owned());
                    }
                    _ => return Err(fail(n, format!("unknown directive: {command}"))),
                }
            }
        }
    }

    if !header_seen || kind.is_none() || system_name.is_empty() {
        return Err(fail(1, "incomplete policy: blood 1, kind, and system are required"));
    }
    policy.kind = kind.expect("kind checked above");
    policy.system_name = system_name;
    Ok(policy)
}

#[cfg(test)]
mod tests {
    use super::*;

    const NETWORK: &str = "\
blood 1
kind network
system \"Alphex OS\"
p2p listen 0.0.0.0:7443
p2p bootstrap alphex1abc@127.0.0.1:7443
p2p allow-peer alphex1def
p2p max-peers 16
p2p max-message-bytes 1048576
";

    #[test]
    fn parses_network_policy() {
        let p = parse_domain_policy(NETWORK).unwrap();
        assert_eq!(p.kind, DomainKind::Network);
        assert_eq!(p.system_name, "Alphex OS");
        assert_eq!(p.listen.as_deref(), Some("0.0.0.0:7443"));
        assert_eq!(p.bootstrap_peers, vec!["alphex1abc@127.0.0.1:7443"]);
        assert_eq!(p.allowed_peers, vec!["alphex1def"]);
        assert_eq!(p.max_peers, Some(16));
        assert_eq!(p.max_message_bytes, Some(1048576));
    }

    #[test]
    fn parses_kernel_crypto_and_ai_policies() {
        let kernel = "\
blood 1
kind kernel
system \"Alphex OS\"
capability grant alphex-init spawn-task
capability grant telemetry read-telemetry
limit telemetry memory 134217728
device allow serial0
";
        let p = parse_domain_policy(kernel).unwrap();
        assert_eq!(p.kind, DomainKind::Kernel);
        assert_eq!(p.capability_grants.len(), 2);
        assert_eq!(p.resource_limits[0].value, 134217728);
        assert_eq!(p.devices, vec!["serial0"]);

        let crypto = "blood 1\nkind crypto\nsystem \"Alphex OS\"\ncrypto allow ed25519\ncrypto allow x25519\n";
        assert_eq!(parse_domain_policy(crypto).unwrap().crypto_suites.len(), 2);

        let ai = "blood 1\nkind ai\nsystem \"Alphex OS\"\nmodel allow aari-cpu-01\ntelemetry provider linux-procfs\naction allow advisory\n";
        let p = parse_domain_policy(ai).unwrap();
        assert_eq!(p.kind, DomainKind::Ai);
        assert_eq!(p.models, vec!["aari-cpu-01"]);
        assert_eq!(p.action_classes, vec!["advisory"]);
    }

    #[test]
    fn rejects_invalid_domains_and_cross_domain_directives() {
        assert!(parse_domain_policy("blood 1\nsystem \"x\"\n").is_err());
        assert!(parse_domain_policy("blood 1\nkind network\nsystem \"x\"\ncapability grant a network\n").is_err());
        assert!(parse_domain_policy("blood 1\nkind crypto\nsystem \"x\"\ncrypto allow md5\n").is_err());
        assert!(parse_domain_policy("blood 1\nkind network\nsystem \"x\"\np2p listen 0.0.0.0:99999\n").is_err());
        assert!(parse_domain_policy("blood 1\nkind network\nsystem \"x\"\np2p max-peers 0\n").is_err());
        assert!(parse_domain_policy("blood 1\nkind kernel\nsystem \"x\"\nlimit telemetry memory 0\n").is_err());
    }

    #[test]
    fn crypto_allowlist_matches_implemented_suites() {
        for suite in [
            "sha256",
            "ed25519",
            "x25519",
            "chacha20poly1305",
            "xchacha20poly1305",
            "blake3",
        ] {
            let source = format!("blood 1\nkind crypto\nsystem \"x\"\ncrypto allow {suite}\n");
            let policy = parse_domain_policy(&source).unwrap();
            assert_eq!(policy.crypto_suites, vec![suite]);
        }
        let empty = parse_domain_policy("blood 1\nkind crypto\nsystem \"x\"\n").unwrap();
        assert!(empty.crypto_suites.is_empty());
        assert!(parse_domain_policy("blood 1\nkind crypto\nsystem \"x\"\ncrypto allow SHA256\n").is_err());
        assert!(parse_domain_policy("blood 1\nkind crypto\nsystem \"x\"\ncrypto allow sha256 extra\n").is_err());
        assert!(parse_domain_policy("blood 1\nkind crypto\nsystem \"x\"\ncrypto allow sha256;rm\n").is_err());
    }

    #[test]
    fn whitespace_comments_and_quoted_hashes_are_handled() {
        let source = "blood\t1\r\nkind\tkernel # comment\r\nsystem \"Alphex # OS\" # trailing\r\ncapability grant svc-a read-telemetry\n";
        let policy = parse_domain_policy(source).unwrap();
        assert_eq!(policy.kind, DomainKind::Kernel);
        assert_eq!(policy.system_name, "Alphex # OS");
        assert_eq!(policy.capability_grants.len(), 1);
        assert_eq!(
            parse_domain_policy("blood 1\nkind ai\nsystem \"x\" # comment\nmodel allow m1 # comment\n")
                .unwrap()
                .models,
            vec!["m1"]
        );
        assert!(parse_domain_policy("blood 1 extra\nkind ai\nsystem \"x\"\n").is_err());
    }

    #[test]
    fn malformed_quoted_scalars_are_rejected() {
        assert!(parse_domain_policy("blood 1\nkind ai\nsystem \"x\n").is_err());
        assert!(parse_domain_policy("blood 1\nkind ai\nsystem \"x\" extra\n").is_err());
        assert!(parse_domain_policy("blood 1\nkind ai\nsystem \"x\" \"y\"\n").is_err());
        assert!(parse_domain_policy("blood 1\nkind ai\nsystem \"\"\n").is_err());
        assert!(parse_domain_policy("blood 1\nkind ai\nsystem \"\n").is_err());
    }

    #[test]
    fn endpoints_must_be_single_host_and_port() {
        for good in ["0.0.0.0:7443", "localhost:1", "[::1]:65535", "node.example:443"] {
            let source = format!("blood 1\nkind network\nsystem \"x\"\np2p listen {good}\n");
            assert_eq!(parse_domain_policy(&source).unwrap().listen.as_deref(), Some(good));
        }
        for bad in [
            "0.0.0.0:80:90",
            "::1:7443",
            "[::1:7443",
            "[]:7443",
            "host:+80",
            "host:0",
            "host:65536",
            "host:",
            ":7443",
            "host name:7443",
        ] {
            let source = format!("blood 1\nkind network\nsystem \"x\"\np2p listen {bad}\n");
            assert!(parse_domain_policy(&source).is_err(), "accepted bad endpoint {bad}");
        }
    }

    #[test]
    fn numeric_and_singleton_duplicate_directives_are_rejected() {
        assert!(parse_domain_policy("blood 1\nkind kernel\nsystem \"x\"\nlimit svc memory +10\n").is_err());
        assert!(parse_domain_policy("blood 1\nkind kernel\nsystem \"x\"\nlimit svc memory 1099511627777\n").is_err());
        assert!(parse_domain_policy("blood 1\nkind network\nsystem \"x\"\np2p max-peers +1\n").is_err());
        assert!(parse_domain_policy("blood 1\nkind network\nsystem \"x\"\np2p max-message-bytes 16777217\n").is_err());
        assert!(parse_domain_policy("blood 1\nkind ai\nsystem \"x\"\nsystem \"y\"\n").is_err());
        assert!(parse_domain_policy("blood 1\nkind ai\nkind kernel\nsystem \"x\"\n").is_err());
        assert!(parse_domain_policy("blood 1\nblood 1\nkind ai\nsystem \"x\"\n").is_err());
        assert!(parse_domain_policy(
            "blood 1\nkind network\nsystem \"x\"\np2p listen 0.0.0.0:1\np2p listen 0.0.0.0:2\n"
        ).is_err());
        assert!(parse_domain_policy(
            "blood 1\nkind network\nsystem \"x\"\np2p max-peers 1\np2p max-peers 2\n"
        ).is_err());
        assert!(parse_domain_policy(
            "blood 1\nkind network\nsystem \"x\"\np2p max-message-bytes 1\np2p max-message-bytes 2\n"
        ).is_err());
        assert!(parse_domain_policy("blood 1\nkind ai\nsystem \"x\"\nunknown directive\n").is_err());
    }

    #[test]
    fn arbitrary_input_never_panics() {
        let inputs = [
            "",
            "\u{feff}blood 1",
            "\"###",
            "blood 1\nkind crypto\nsystem \"\u{1f600}\"\n",
            "system\nkind\nblood\n",
            "blood 1\nkind network\nsystem \"x\"\np2p\n",
            "blood 1\nkind network\nsystem \"x\"\np2p bootstrap @\n",
            "blood 1\nkind kernel\nsystem \"x\"\nlimit a b c d e\n",
            "blood 1\nkind network\nsystem \"x\"\np2p listen :\n",
        ];
        for input in inputs {
            let _ = parse_domain_policy(input);
        }
    }
}
