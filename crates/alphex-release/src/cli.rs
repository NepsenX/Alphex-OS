//! Command-line parsing and execution for the `alphex-release` binary.
//!
//! Parsing is factored into [`parse_args`] so argument validation can be
//! tested without spawning processes. [`run_with`] executes a parsed command
//! against injectable writers and returns the process exit code.
//!
//! Exit codes: `0` success, `1` verification/I/O/format error, `2` usage
//! error.

use std::fmt;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use crate::VERSION;
use crate::hash::hash_file;
use crate::manifest::Manifest;
use crate::sbom::generate_sbom;
use crate::signature::{SignatureFile, load_seed_file, parse_public_key_arg, sign_manifest};

/// Usage text printed for `--help` and usage errors.
pub const USAGE: &str = "\
alphex-release — signed release integrity manifests and file-level SBOMs

USAGE:
  alphex-release manifest <dir> <out>
  alphex-release sbom <dir> <out.json> [--timestamp <RFC3339>]
  alphex-release sign <manifest> <key-file> <sig-out>
  alphex-release verify <dir> <manifest> <pubkey-hex-or-file> <sig-file>
  alphex-release hash <path>
  alphex-release --help | -h | help
  alphex-release --version | -V

COMMANDS:
  manifest  Scan <dir> recursively and write a canonical ALPHEX-MANIFEST-V1 file.
  sbom      Write a deterministic CycloneDX-like file-level JSON SBOM for <dir>.
            No timestamp is embedded unless --timestamp <RFC3339> is given.
  sign      Sign a canonical manifest (its aggregate digest) with an Ed25519
            32-byte seed read from <key-file> (raw 32 bytes or 64 hex chars).
  verify    Verify <sig-file> against <manifest> and the expected public key
            (64 hex chars or a key file), then verify <dir> against <manifest>.
  hash      Print the SHA-256 digest and size of a single regular file.

NOTES:
  - Exit codes: 0 success, 1 verification/I/O/format error, 2 usage error.
  - Symlinks are rejected, never followed. Paths starting with '-' are not
    accepted as positional arguments.
  - Keep seed files offline with mode 0600; this tool has no HSM or key
    management, and alphex-crypto has not been formally audited.

VERSION:
  alphex-release ";

/// A parsed CLI command ready to execute.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Command {
    /// `manifest <dir> <out>`
    Manifest {
        /// Directory tree to scan.
        dir: PathBuf,
        /// Output manifest path.
        out: PathBuf,
    },
    /// `sbom <dir> <out.json> [--timestamp <RFC3339>]`
    Sbom {
        /// Directory tree to scan.
        dir: PathBuf,
        /// Output SBOM path.
        out: PathBuf,
        /// Optional explicit RFC 3339 timestamp.
        timestamp: Option<String>,
    },
    /// `sign <manifest> <key-file> <sig-out>`
    Sign {
        /// Canonical manifest file to sign.
        manifest: PathBuf,
        /// Seed key file (32 raw bytes or 64 hex characters).
        key_file: PathBuf,
        /// Detached signature output path.
        sig_out: PathBuf,
    },
    /// `verify <dir> <manifest> <pubkey-hex-or-file> <sig-file>`
    Verify {
        /// Directory tree to verify.
        dir: PathBuf,
        /// Canonical manifest file.
        manifest: PathBuf,
        /// Expected public key as 64 hex characters or a key file path.
        public_key: String,
        /// Detached signature file.
        sig_file: PathBuf,
    },
    /// `hash <path>`
    Hash {
        /// Regular file to hash.
        path: PathBuf,
    },
}

/// Top-level result of parsing command-line arguments.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CliAction {
    /// Execute a command.
    Run(Command),
    /// Print usage and exit successfully.
    Help,
    /// Print version and exit successfully.
    Version,
}

/// A command-line usage error (maps to exit code 2).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CliError {
    message: String,
}

impl CliError {
    fn new(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
        }
    }

    /// Returns the human-readable error message.
    pub fn message(&self) -> &str {
        &self.message
    }
}

impl fmt::Display for CliError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for CliError {}

fn is_help_flag(arg: &str) -> bool {
    arg == "--help" || arg == "-h"
}

fn positional_only(args: &[String], command: &str, expected: &[&str]) -> Result<Vec<String>, CliError> {
    let usage = format!("usage: alphex-release {command}");
    if args.len() != expected.len() {
        return Err(CliError::new(format!(
            "{usage}\nwrong number of arguments: expected {}, got {}",
            expected.len(),
            args.len()
        )));
    }
    let mut values = Vec::with_capacity(expected.len());
    for arg in args {
        if arg.starts_with('-') {
            return Err(CliError::new(format!(
                "{usage}\nunexpected option '{arg}'"
            )));
        }
        values.push(arg.clone());
    }
    Ok(values)
}

fn subcommand_help(args: &[String]) -> Option<Result<CliAction, CliError>> {
    if args.len() == 1 && is_help_flag(&args[0]) {
        return Some(Ok(CliAction::Help));
    }
    None
}

/// Parses CLI arguments (excluding `argv[0]`) into a [`CliAction`].
///
/// All errors are usage errors; no filesystem access is performed here.
pub fn parse_args<I, S>(args: I) -> Result<CliAction, CliError>
where
    I: IntoIterator<Item = S>,
    S: Into<String>,
{
    let args: Vec<String> = args.into_iter().map(Into::into).collect();
    let Some(first) = args.first() else {
        return Err(CliError::new("missing command"));
    };
    let rest: Vec<String> = args.iter().skip(1).cloned().collect();
    match first.as_str() {
        "--help" | "-h" | "help" => {
            if rest.is_empty() {
                Ok(CliAction::Help)
            } else {
                Err(CliError::new("unexpected argument after help flag"))
            }
        }
        "--version" | "-V" => {
            if rest.is_empty() {
                Ok(CliAction::Version)
            } else {
                Err(CliError::new("unexpected argument after version flag"))
            }
        }
        "manifest" => {
            if let Some(help) = subcommand_help(&rest) {
                return help;
            }
            let values = positional_only(
                &rest,
                "manifest <dir> <out>",
                &["<dir>", "<out>"],
            )?;
            Ok(CliAction::Run(Command::Manifest {
                dir: PathBuf::from(&values[0]),
                out: PathBuf::from(&values[1]),
            }))
        }
        "sbom" => {
            if let Some(help) = subcommand_help(&rest) {
                return help;
            }
            let mut positionals: Vec<String> = Vec::new();
            let mut timestamp: Option<String> = None;
            let mut index = 0;
            while index < rest.len() {
                let arg = &rest[index];
                if arg == "--timestamp" {
                    if timestamp.is_some() {
                        return Err(CliError::new("option '--timestamp' given more than once"));
                    }
                    let Some(value) = rest.get(index + 1) else {
                        return Err(CliError::new("option '--timestamp' requires a value"));
                    };
                    timestamp = Some(value.clone());
                    index += 2;
                } else if let Some(value) = arg.strip_prefix("--timestamp=") {
                    if timestamp.is_some() {
                        return Err(CliError::new("option '--timestamp' given more than once"));
                    }
                    timestamp = Some(value.to_string());
                    index += 1;
                } else if arg.starts_with('-') {
                    return Err(CliError::new(format!(
                        "usage: alphex-release sbom <dir> <out.json> [--timestamp <RFC3339>]\nunknown option '{arg}'"
                    )));
                } else {
                    positionals.push(arg.clone());
                    index += 1;
                }
            }
            if positionals.len() != 2 {
                return Err(CliError::new(format!(
                    "usage: alphex-release sbom <dir> <out.json> [--timestamp <RFC3339>]\nwrong number of positional arguments: expected 2, got {}",
                    positionals.len()
                )));
            }
            Ok(CliAction::Run(Command::Sbom {
                dir: PathBuf::from(&positionals[0]),
                out: PathBuf::from(&positionals[1]),
                timestamp,
            }))
        }
        "sign" => {
            if let Some(help) = subcommand_help(&rest) {
                return help;
            }
            let values = positional_only(
                &rest,
                "sign <manifest> <key-file> <sig-out>",
                &["<manifest>", "<key-file>", "<sig-out>"],
            )?;
            Ok(CliAction::Run(Command::Sign {
                manifest: PathBuf::from(&values[0]),
                key_file: PathBuf::from(&values[1]),
                sig_out: PathBuf::from(&values[2]),
            }))
        }
        "verify" => {
            if let Some(help) = subcommand_help(&rest) {
                return help;
            }
            let values = positional_only(
                &rest,
                "verify <dir> <manifest> <pubkey-hex-or-file> <sig-file>",
                &["<dir>", "<manifest>", "<pubkey-hex-or-file>", "<sig-file>"],
            )?;
            Ok(CliAction::Run(Command::Verify {
                dir: PathBuf::from(&values[0]),
                manifest: PathBuf::from(&values[1]),
                public_key: values[2].clone(),
                sig_file: PathBuf::from(&values[3]),
            }))
        }
        "hash" => {
            if let Some(help) = subcommand_help(&rest) {
                return help;
            }
            let values = positional_only(&rest, "hash <path>", &["<path>"])?;
            Ok(CliAction::Run(Command::Hash {
                path: PathBuf::from(&values[0]),
            }))
        }
        other if other.starts_with('-') => Err(CliError::new(format!(
            "unknown option '{other}' (try --help)"
        ))),
        other => Err(CliError::new(format!(
            "unknown command '{other}' (try --help)"
        ))),
    }
}

static TEMP_FILE_SEQ: AtomicU64 = AtomicU64::new(0);

/// Writes `bytes` to `out` atomically via a same-directory temporary file
/// created with `create_new` (O_CREAT|O_EXCL) and renamed into place.
///
/// This never follows an existing output symlink: `rename` replaces the
/// symlink entry itself, leaving its target untouched. Existing non-regular
/// outputs (directories, FIFOs, devices) fail the rename instead of being
/// written through. Temporary files are cleaned up on failure.
fn write_output_atomically(out: &Path, bytes: &[u8]) -> Result<(), String> {
    let file_name = out
        .file_name()
        .ok_or_else(|| format!("output path '{}' has no file name", out.display()))?;
    let parent = out.parent().filter(|path| !path.as_os_str().is_empty());
    let directory = parent.unwrap_or_else(|| Path::new("."));
    let pid = std::process::id();
    let mut last_error = String::new();
    for _ in 0..32 {
        let seq = TEMP_FILE_SEQ.fetch_add(1, Ordering::Relaxed);
        let mut temp_name = std::ffi::OsString::from(".");
        temp_name.push(file_name);
        temp_name.push(format!(".tmp.{pid}.{seq}"));
        let temp_path = directory.join(temp_name);
        let mut file = match fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&temp_path)
        {
            Ok(file) => file,
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {
                last_error = error.to_string();
                continue;
            }
            Err(error) => {
                return Err(format!(
                    "cannot create temporary output for '{}': {error}",
                    out.display()
                ));
            }
        };
        let write_result = file.write_all(bytes).and_then(|()| file.sync_all());
        drop(file);
        if let Err(error) = write_result {
            let _ = fs::remove_file(&temp_path);
            return Err(format!(
                "cannot write temporary output for '{}': {error}",
                out.display()
            ));
        }
        if let Err(error) = fs::rename(&temp_path, out) {
            let _ = fs::remove_file(&temp_path);
            return Err(format!(
                "cannot replace output '{}': {error}",
                out.display()
            ));
        }
        return Ok(());
    }
    Err(format!(
        "cannot create a unique temporary output for '{}': {last_error}",
        out.display()
    ))
}

fn paths_conflict(first: &Path, second: &Path) -> bool {
    if first == second {
        return true;
    }
    match (fs::canonicalize(first), fs::canonicalize(second)) {
        (Ok(left), Ok(right)) => left == right,
        _ => false,
    }
}

fn execute(command: &Command) -> Result<String, String> {
    match command {
        Command::Manifest { dir, out } => {
            let manifest = Manifest::from_dir(dir)
                .map_err(|error| format!("cannot build manifest for '{}': {error}", dir.display()))?;
            write_output_atomically(out, manifest.encode().as_bytes())
                .map_err(|error| format!("cannot write manifest '{}': {error}", out.display()))?;
            Ok(format!(
                "manifest written: {}\nfiles: {}\nbytes: {}\ndigest: {}",
                out.display(),
                manifest.entry_count(),
                manifest.total_bytes(),
                manifest.digest_hex()
            ))
        }
        Command::Sbom {
            dir,
            out,
            timestamp,
        } => {
            let manifest = Manifest::from_dir(dir)
                .map_err(|error| format!("cannot scan '{}': {error}", dir.display()))?;
            let sbom = generate_sbom(&manifest, timestamp.as_deref()).map_err(|error| {
                format!("cannot generate SBOM for '{}': {error}", dir.display())
            })?;
            write_output_atomically(out, sbom.as_bytes())
                .map_err(|error| format!("cannot write SBOM '{}': {error}", out.display()))?;
            Ok(format!(
                "sbom written: {}\ncomponents: {}\nmanifest-digest: {}\ntimestamp: {}",
                out.display(),
                manifest.entry_count(),
                manifest.digest_hex(),
                timestamp.as_deref().unwrap_or("omitted (deterministic)")
            ))
        }
        Command::Sign {
            manifest,
            key_file,
            sig_out,
        } => {
            if paths_conflict(sig_out, key_file) {
                return Err(format!(
                    "refusing to overwrite signing key '{}' with signature output",
                    key_file.display()
                ));
            }
            if paths_conflict(sig_out, manifest) {
                return Err(format!(
                    "refusing to overwrite manifest '{}' with signature output",
                    manifest.display()
                ));
            }
            let manifest_text = fs::read_to_string(manifest).map_err(|error| {
                format!("cannot read manifest '{}': {error}", manifest.display())
            })?;
            let parsed = Manifest::parse(&manifest_text).map_err(|error| {
                format!("invalid manifest '{}': {error}", manifest.display())
            })?;
            let seed = load_seed_file(key_file)
                .map_err(|error| format!("cannot load signing key: {error}"))?;
            let signature = sign_manifest(&parsed, &seed);
            write_output_atomically(sig_out, signature.encode().as_bytes()).map_err(|error| {
                format!("cannot write signature '{}': {error}", sig_out.display())
            })?;
            Ok(format!(
                "signature written: {}\npublic-key: {}\nmanifest-digest: {}",
                sig_out.display(),
                crate::hex::encode(&signature.public_key),
                crate::hex::encode(&signature.manifest_digest)
            ))
        }
        Command::Verify {
            dir,
            manifest,
            public_key,
            sig_file,
        } => {
            let manifest_text = fs::read_to_string(manifest).map_err(|error| {
                format!("cannot read manifest '{}': {error}", manifest.display())
            })?;
            let parsed = Manifest::parse(&manifest_text).map_err(|error| {
                format!("invalid manifest '{}': {error}", manifest.display())
            })?;
            let expected_key = parse_public_key_arg(public_key)
                .map_err(|error| format!("cannot load public key: {error}"))?;
            let signature_text = fs::read_to_string(sig_file).map_err(|error| {
                format!("cannot read signature '{}': {error}", sig_file.display())
            })?;
            let signature = SignatureFile::parse(&signature_text).map_err(|error| {
                format!("invalid signature '{}': {error}", sig_file.display())
            })?;
            signature
                .verify_manifest(&parsed, &expected_key)
                .map_err(|error| format!("signature verification failed: {error}"))?;
            parsed
                .verify_dir(dir)
                .map_err(|error| format!("directory verification failed: {error}"))?;
            Ok(format!(
                "verified: {}\nfiles: {}\nbytes: {}\nmanifest-digest: {}\npublic-key: {}\nsignature: valid",
                dir.display(),
                parsed.entry_count(),
                parsed.total_bytes(),
                parsed.digest_hex(),
                crate::hex::encode(&expected_key)
            ))
        }
        Command::Hash { path } => {
            let hash = hash_file(path)
                .map_err(|error| format!("cannot hash '{}': {error}", path.display()))?;
            Ok(format!(
                "sha256: {}\nsize: {}\npath: {}",
                hash.sha256,
                hash.size,
                path.display()
            ))
        }
    }
}

/// Executes arguments against injectable writers and returns the exit code.
///
/// Exit codes: `0` success, `1` verification/I/O/format error, `2` usage
/// error. This function never panics on malformed arguments.
pub fn run_with(args: &[String], out: &mut dyn Write, err: &mut dyn Write) -> u8 {
    match parse_args(args.iter().cloned()) {
        Ok(CliAction::Help) => {
            let text = format!("{USAGE}{VERSION}\n");
            match out.write_all(text.as_bytes()).and_then(|()| out.flush()) {
                Ok(()) => 0,
                Err(_) => 1,
            }
        }
        Ok(CliAction::Version) => {
            let text = format!("alphex-release {VERSION}\n");
            match out.write_all(text.as_bytes()).and_then(|()| out.flush()) {
                Ok(()) => 0,
                Err(_) => 1,
            }
        }
        Ok(CliAction::Run(command)) => match execute(&command) {
            Ok(summary) => {
                let text = format!("{summary}\n");
                match out.write_all(text.as_bytes()).and_then(|()| out.flush()) {
                    Ok(()) => 0,
                    Err(write_error) => {
                        let _ = writeln!(err, "error: failed to write output: {write_error}");
                        1
                    }
                }
            }
            Err(message) => {
                let _ = writeln!(err, "error: {message}");
                1
            }
        },
        Err(error) => {
            let _ = writeln!(err, "error: {error}");
            let _ = writeln!(err);
            let _ = writeln!(err, "{USAGE}{VERSION}");
            2
        }
    }
}

/// Entry point used by the binary: runs arguments against stdout/stderr and
/// returns the process exit code.
pub fn main_entry(args: &[String]) -> u8 {
    let mut stdout = std::io::stdout();
    let mut stderr = std::io::stderr();
    run_with(args, &mut stdout, &mut stderr)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cli_parses_valid_commands() {
        assert_eq!(parse_args(["manifest", "dist", "dist.manifest"]), Ok(CliAction::Run(Command::Manifest {
            dir: PathBuf::from("dist"),
            out: PathBuf::from("dist.manifest"),
        })));
        assert_eq!(parse_args(["sbom", "dist", "dist.json"]), Ok(CliAction::Run(Command::Sbom {
            dir: PathBuf::from("dist"),
            out: PathBuf::from("dist.json"),
            timestamp: None,
        })));
        assert_eq!(
            parse_args(["sbom", "dist", "dist.json", "--timestamp", "2027-01-01T00:00:00Z"]),
            Ok(CliAction::Run(Command::Sbom {
                dir: PathBuf::from("dist"),
                out: PathBuf::from("dist.json"),
                timestamp: Some("2027-01-01T00:00:00Z".to_string()),
            }))
        );
        assert_eq!(
            parse_args(["sbom", "--timestamp=2027-01-01T00:00:00Z", "dist", "dist.json"]),
            Ok(CliAction::Run(Command::Sbom {
                dir: PathBuf::from("dist"),
                out: PathBuf::from("dist.json"),
                timestamp: Some("2027-01-01T00:00:00Z".to_string()),
            }))
        );
        assert_eq!(
            parse_args(["sign", "dist.manifest", "release.seed", "dist.sig"]),
            Ok(CliAction::Run(Command::Sign {
                manifest: PathBuf::from("dist.manifest"),
                key_file: PathBuf::from("release.seed"),
                sig_out: PathBuf::from("dist.sig"),
            }))
        );
        assert_eq!(
            parse_args(["verify", "dist", "dist.manifest", "abcd", "dist.sig"]),
            Ok(CliAction::Run(Command::Verify {
                dir: PathBuf::from("dist"),
                manifest: PathBuf::from("dist.manifest"),
                public_key: "abcd".to_string(),
                sig_file: PathBuf::from("dist.sig"),
            }))
        );
        assert_eq!(
            parse_args(["hash", "dist/app.bin"]),
            Ok(CliAction::Run(Command::Hash {
                path: PathBuf::from("dist/app.bin"),
            }))
        );
        for help in [
            vec!["--help"],
            vec!["-h"],
            vec!["help"],
            vec!["manifest", "--help"],
            vec!["sbom", "-h"],
            vec!["sign", "--help"],
            vec!["verify", "--help"],
            vec!["hash", "--help"],
        ] {
            assert_eq!(parse_args(help.clone()), Ok(CliAction::Help), "{help:?}");
        }
        assert_eq!(parse_args(["--version"]), Ok(CliAction::Version));
        assert_eq!(parse_args(["-V"]), Ok(CliAction::Version));

        // run_with returns 0 and writes help/version without touching disk.
        let mut out = Vec::new();
        let mut err = Vec::new();
        assert_eq!(run_with(&["--version".to_string()], &mut out, &mut err), 0);
        assert_eq!(String::from_utf8(out).unwrap(), format!("alphex-release {VERSION}\n"));
        assert!(err.is_empty());

        let mut out = Vec::new();
        let mut err = Vec::new();
        assert_eq!(run_with(&["--help".to_string()], &mut out, &mut err), 0);
        let text = String::from_utf8(out).unwrap();
        assert!(text.contains("USAGE:"));
        assert!(text.contains("alphex-release verify <dir> <manifest> <pubkey-hex-or-file> <sig-file>"));
        assert!(text.contains(VERSION));
        assert!(err.is_empty());
    }

    #[test]
    fn cli_rejects_invalid_usage() {
        let bad_cases: Vec<Vec<&str>> = vec![
            vec![],
            vec!["bogus"],
            vec!["--bogus"],
            vec!["--help", "extra"],
            vec!["--version", "extra"],
            vec!["help", "extra"],
            vec!["manifest"],
            vec!["manifest", "dist"],
            vec!["manifest", "dist", "out", "extra"],
            vec!["manifest", "--bad", "out"],
            vec!["sbom", "dist"],
            vec!["sbom", "dist", "out.json", "--timestamp"],
            vec!["sbom", "dist", "out.json", "--timestamp", "A", "--timestamp", "B"],
            vec!["sbom", "dist", "out.json", "--bogus"],
            vec!["sbom", "dist", "out.json", "extra"],
            vec!["sign", "m", "k"],
            vec!["sign", "m", "k", "s", "extra"],
            vec!["sign", "-m", "k", "s"],
            vec!["verify", "dir", "manifest", "key"],
            vec!["verify", "dir", "manifest", "key", "sig", "extra"],
            vec!["hash"],
            vec!["hash", "a", "b"],
            vec!["hash", "--help", "extra"],
        ];
        for case in &bad_cases {
            let error = parse_args(case.clone()).unwrap_err();
            assert!(!error.message().is_empty(), "empty error for {case:?}");
            assert!(!error.to_string().is_empty());
        }

        // Usage errors map to exit code 2, print to stderr, and do not touch
        // the output stream.
        let mut out = Vec::new();
        let mut err = Vec::new();
        let code = run_with(&["bogus".to_string()], &mut out, &mut err);
        assert_eq!(code, 2);
        assert!(out.is_empty());
        let err_text = String::from_utf8(err).unwrap();
        assert!(err_text.contains("unknown command 'bogus'"));
        assert!(err_text.contains("USAGE:"));

        // I/O / verification errors map to exit code 1 with a clear message.
        let mut out = Vec::new();
        let mut err = Vec::new();
        let missing = "/definitely/not/a/real/path/for/alphex-release-test";
        let code = run_with(&["hash".to_string(), missing.to_string()], &mut out, &mut err);
        assert_eq!(code, 1);
        assert!(out.is_empty());
        assert!(String::from_utf8(err).unwrap().contains("cannot hash"));
    }

    #[test]
    fn sign_refuses_to_overwrite_key_or_manifest() {
        let dir = crate::test_support::TempDir::new("cli-sign-overwrite");
        let manifest = dir.path().join("dist.manifest");
        let key = dir.path().join("release.seed");
        fs::write(&manifest, b"manifest-original").unwrap();
        fs::write(&key, b"seed-original").unwrap();

        let mut out = Vec::new();
        let mut err = Vec::new();
        let code = run_with(
            &[
                "sign".to_string(),
                manifest.display().to_string(),
                key.display().to_string(),
                key.display().to_string(),
            ],
            &mut out,
            &mut err,
        );
        assert_eq!(code, 1);
        assert!(out.is_empty());
        let text = String::from_utf8(err).unwrap();
        assert!(text.contains("refusing to overwrite signing key"), "{text}");
        assert_eq!(fs::read(&key).unwrap(), b"seed-original");

        let mut out = Vec::new();
        let mut err = Vec::new();
        let code = run_with(
            &[
                "sign".to_string(),
                manifest.display().to_string(),
                key.display().to_string(),
                manifest.display().to_string(),
            ],
            &mut out,
            &mut err,
        );
        assert_eq!(code, 1);
        assert!(out.is_empty());
        let text = String::from_utf8(err).unwrap();
        assert!(text.contains("refusing to overwrite manifest"), "{text}");
        assert_eq!(fs::read(&manifest).unwrap(), b"manifest-original");
        assert_eq!(fs::read(&key).unwrap(), b"seed-original");
    }

    #[cfg(unix)]
    #[test]
    fn cli_output_replaces_symlink_without_following_target() {
        use std::os::unix::fs::symlink;

        let dir = crate::test_support::TempDir::new("cli-output-symlink");
        let src = dir.path().join("src");
        fs::create_dir_all(&src).unwrap();
        fs::write(src.join("file.txt"), b"content").unwrap();
        let target = dir.path().join("target.txt");
        fs::write(&target, b"do-not-overwrite").unwrap();
        let out = dir.path().join("manifest.out");
        symlink(&target, &out).unwrap();

        let mut stdout = Vec::new();
        let mut stderr = Vec::new();
        let code = run_with(
            &[
                "manifest".to_string(),
                src.display().to_string(),
                out.display().to_string(),
            ],
            &mut stdout,
            &mut stderr,
        );
        assert_eq!(code, 0, "stderr: {}", String::from_utf8_lossy(&stderr));
        // The symlink itself was replaced by a regular manifest file, and the
        // symlink target was never written through.
        assert!(!fs::symlink_metadata(&out).unwrap().file_type().is_symlink());
        assert_eq!(fs::read(&target).unwrap(), b"do-not-overwrite");
        let text = fs::read_to_string(&out).unwrap();
        assert!(text.starts_with("ALPHEX-MANIFEST-V1"));
        // No temporary output files remain in the directory.
        let leftovers: Vec<_> = fs::read_dir(dir.path())
            .unwrap()
            .filter_map(|entry| entry.ok())
            .filter(|entry| entry.file_name().to_string_lossy().contains(".tmp."))
            .collect();
        assert!(leftovers.is_empty(), "temp files left behind: {leftovers:?}");
    }
}
