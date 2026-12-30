use std::io::{self, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::time::Duration;
use alphex_core::{Edition, VERSION, target_budget_is_valid};
use alphex_kernel_core::{Capability, CapabilitySet, ResourceBudget};

fn self_test() -> bool {
    let grants = CapabilitySet::empty().with(Capability::ReadTelemetry);
    let envelope = ResourceBudget {
        memory_bytes: 128 * 1024 * 1024,
        cpu_millis: 1000,
        storage_bytes: 200 * 1024 * 1024,
    };
    target_budget_is_valid() && grants.contains(Capability::ReadTelemetry)
        && !grants.contains(Capability::UpdateSystem) && envelope.is_nonzero()
}
fn send(stream: &mut TcpStream, status: &str, body: &str, content_type: &str) -> io::Result<()> {
    write!(stream,
        "HTTP/1.1 {}\r\nContent-Type: {}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
        status, content_type, body.len(), body)
}
fn handle(mut stream: TcpStream) -> io::Result<()> {
    stream.set_read_timeout(Some(Duration::from_secs(2)))?;
    let reader = BufReader::new(stream.try_clone()?);
    let mut bytes = Vec::new();
    reader.take(4096).read_to_end(&mut bytes)?;
    let request = String::from_utf8_lossy(&bytes);
    let first_line = request.lines().next().unwrap_or("");
    let mut parts = first_line.split_whitespace();
    let method = parts.next().unwrap_or("");
    let path = parts.next().unwrap_or("/");
    if method != "GET" { return send(&mut stream, "405 Method Not Allowed", "GET only\n", "text/plain"); }
    match path {
        "/health" => send(&mut stream, "200 OK", "{\"status\":\"ok\",\"service\":\"alphex-server\"}\n", "application/json"),
        "/status" => {
            let body = format!(
                "{{\"service\":\"alphex-server\",\"version\":\"{}\",\"edition\":\"{}\",\"kernel_bootable\":false,\"asi_runtime_available\":false}}\n",
                VERSION, Edition::Server.label());
            send(&mut stream, "200 OK", &body, "application/json")
        }
        "/" => send(&mut stream, "200 OK", "Alphex Server Rust service\nGET /health\nGET /status\n", "text/plain"),
        _ => send(&mut stream, "404 Not Found", "Not found\n", "text/plain"),
    }
}
fn serve(address: &str) -> io::Result<()> {
    let listener = TcpListener::bind(address)?;
    println!("ALPHEX_SERVER_LISTENING={address}");
    for connection in listener.incoming() {
        match connection {
            Ok(stream) => if let Err(error) = handle(stream) { eprintln!("request: {error}"); },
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
