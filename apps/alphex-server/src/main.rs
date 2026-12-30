use std::io::{self, BufRead, BufReader, Write};
use std::net::{TcpListener, TcpStream};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use alphex_core::{Edition, VERSION};
use alphex_kernel_core::{Capability, CapabilitySet};
use alphex_linux_adi::LinuxAdiProvider;
use alphex_upup::{AdiProvider, Observation};

fn now_ms() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default()
        .as_millis().min(u64::MAX as u128) as u64
}
fn number<T: std::fmt::Display>(value: Observation<T>) -> String {
    match value { Observation::Value(v) => v.to_string(), Observation::Unknown(_) => "null".to_owned() }
}
fn telemetry_json(provider: &mut LinuxAdiProvider) -> Result<String, String> {
    let frame = provider.snapshot(now_ms().max(1)).map_err(|e| e.to_string())?;
    Ok(format!(
        "{{\"provider\":\"linux-procfs-adi\",\"timestamp_ms\":{},\"cpu_load_permille\":{},\"memory_used_bytes\":{},\"memory_total_bytes\":{},\"storage_used_bytes\":{},\"storage_total_bytes\":{},\"gpu_load_permille\":null}}\n",
        frame.timestamp_ms,
        number(frame.cpu_load_permille),
        number(frame.memory_used_bytes),
        number(frame.memory_total_bytes),
        number(frame.storage_used_bytes),
        number(frame.storage_total_bytes)
    ))
}
fn self_test() -> bool {
    let grants = CapabilitySet::empty().with(Capability::ReadTelemetry);
    let mut provider = LinuxAdiProvider::default();
    let telemetry_ok = provider.snapshot(now_ms().max(1)).is_ok();
    grants.contains(Capability::ReadTelemetry)
        && !grants.contains(Capability::UpdateSystem)
        && telemetry_ok
}
fn send(stream: &mut TcpStream, status: &str, body: &str, content_type: &str) -> io::Result<()> {
    write!(stream,
        "HTTP/1.1 {}\r\nContent-Type: {}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
        status, content_type, body.len(), body)
}
fn handle(mut stream: TcpStream, provider: &mut LinuxAdiProvider) -> io::Result<()> {
    stream.set_read_timeout(Some(Duration::from_secs(2)))?;
    let mut reader = BufReader::new(stream.try_clone()?);
    let mut first_line = String::new();
    reader.read_line(&mut first_line)?;
    let mut header = String::new();
    let mut header_bytes = first_line.len();
    while header_bytes < 4096 {
        header.clear();
        let read = reader.read_line(&mut header)?;
        if read == 0 || header == "\r\n" || header == "\n" { break; }
        header_bytes += read;
    }
    if header_bytes >= 4096 {
        return send(&mut stream, "431 Request Header Fields Too Large", "Headers too large\n", "text/plain");
    }
    let mut parts = first_line.split_whitespace();
    let method = parts.next().unwrap_or("");
    let path = parts.next().unwrap_or("/");
    if method != "GET" { return send(&mut stream, "405 Method Not Allowed", "GET only\n", "text/plain"); }
    match path {
        "/health" => send(&mut stream, "200 OK", "{\"status\":\"ok\",\"service\":\"alphex-server\"}\n", "application/json"),
        "/status" => {
            let body = format!(
                "{{\"service\":\"alphex-server\",\"version\":\"{}\",\"edition\":\"{}\",\"kernel\":\"Linux\",\"kernel_managed_by_alphex\":false,\"upup_adi\":\"linux-procfs-provider\",\"ai_authority\":\"advisory-only\",\"asi_runtime_available\":false}}\n",
                VERSION, Edition::Server.label());
            send(&mut stream, "200 OK", &body, "application/json")
        }
        "/telemetry" => match telemetry_json(provider) {
            Ok(body) => send(&mut stream, "200 OK", &body, "application/json"),
            Err(_) => send(&mut stream, "503 Service Unavailable", "{\"error\":\"telemetry unavailable\"}\n", "application/json"),
        },
        "/" => send(&mut stream, "200 OK", "Alphex Server\nGET /health\nGET /status\nGET /telemetry\n", "text/plain"),
        _ => send(&mut stream, "404 Not Found", "Not found\n", "text/plain"),
    }
}
fn serve(address: &str) -> io::Result<()> {
    let listener = TcpListener::bind(address)?;
    let mut provider = LinuxAdiProvider::default();
    println!("ALPHEX_SERVER_LISTENING={address}");
    for connection in listener.incoming() {
        match connection {
            Ok(stream) => if let Err(error) = handle(stream, &mut provider) { eprintln!("request: {error}"); },
            Err(error) => eprintln!("accept: {error}"),
        }
    }
    Ok(())
}
fn main() {
    let args: Vec<String> = std::env::args().collect();
    match args.get(1).map(String::as_str) {
        None | Some("--self-test") => {
            if self_test() {
                println!("ALPHEX_SERVER_RUST_SELF_TEST=PASS");
                println!("kernel=Linux");
                println!("upup_adi=procfs");
                println!("version={VERSION}");
                println!("profile=HEADLESS");
            } else {
                eprintln!("ALPHEX_SERVER_RUST_SELF_TEST=FAIL");
                std::process::exit(1);
            }
        }
        Some("--version") => println!("Alphex Server {VERSION}"),
        Some("--serve") => {
            let address = args.get(2).map(String::as_str).unwrap_or("127.0.0.1:7100");
            if let Err(error) = serve(address) { eprintln!("server failed: {error}"); std::process::exit(1); }
        }
        _ => {
            eprintln!("Usage: alphex-server [--self-test | --version | --serve [127.0.0.1:7100]]");
            std::process::exit(2);
        }
    }
}
