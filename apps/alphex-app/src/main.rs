use std::path::Path;
use std::process::{Command, ExitCode};

fn find_on_path(program: &str) -> bool {
    std::env::var_os("PATH").is_some_and(|paths| {
        std::env::split_paths(&paths).any(|directory| directory.join(program).is_file())
    })
}
fn run(program: &str, args: &[&std::ffi::OsStr]) -> Result<ExitCode, String> {
    let status = Command::new(program).args(args).status()
        .map_err(|error| format!("could not start {program}: {error}"))?;
    Ok(ExitCode::from(status.code().unwrap_or(1).clamp(0, 255) as u8))
}
fn extension(path: &Path) -> String {
    path.extension().and_then(|value| value.to_str()).unwrap_or("").to_ascii_lowercase()
}
fn install(path: &Path) -> Result<ExitCode, String> {
    if !path.is_file() { return Err(format!("file not found: {}", path.display())); }
    match extension(path).as_str() {
        "deb" => {
            if !find_on_path("pkexec") { return Err("pkexec is required for an authenticated package install".into()); }
            run("pkexec", &[std::ffi::OsStr::new("apt-get"), std::ffi::OsStr::new("install"), std::ffi::OsStr::new("-y"), path.as_os_str()])
        }
        "apk" => {
            if !find_on_path("waydroid") { return Err("Waydroid is not installed. Configure a supported Waydroid image/session first.".into()); }
            run("waydroid", &[std::ffi::OsStr::new("app"), std::ffi::OsStr::new("install"), path.as_os_str()])
        }
        "flatpak" | "flatpakref" => {
            if !find_on_path("flatpak") { return Err("Flatpak is not installed.".into()); }
            run("flatpak", &[std::ffi::OsStr::new("install"), std::ffi::OsStr::new("--user"), path.as_os_str()])
        }
        "exe" | "msi" => {
            if !find_on_path("wine") { return Err("Wine is not installed. Install it from your distribution package manager first.".into()); }
            if extension(path) == "msi" {
                run("wine", &[std::ffi::OsStr::new("msiexec"), std::ffi::OsStr::new("/i"), path.as_os_str()])
            } else {
                run("wine", &[path.as_os_str()])
            }
        }
        "app" | "dmg" => Err("macOS bundles are not generally executable on Linux. Darling is experimental and does not guarantee GUI-app compatibility.".into()),
        _ => Err("unsupported installer. Supported routes: .deb, .flatpak/.flatpakref, .apk via Waydroid, and .exe/.msi via Wine.".into()),
    }
}
fn launch(path: &Path) -> Result<ExitCode, String> {
    if !path.is_file() { return Err(format!("file not found: {}", path.display())); }
    match extension(path).as_str() {
        "exe" => {
            if !find_on_path("wine") { return Err("Wine is not installed.".into()); }
            run("wine", &[path.as_os_str()])
        }
        "msi" => {
            if !find_on_path("wine") { return Err("Wine is not installed.".into()); }
            run("wine", &[std::ffi::OsStr::new("msiexec"), std::ffi::OsStr::new("/i"), path.as_os_str()])
        }
        "apk" => Err("Install the APK with alphex-app install file.apk, then launch it from the Waydroid application menu.".into()),
        "app" | "dmg" => Err("macOS apps are not generally executable on Linux. No universal macOS runtime is provided.".into()),
        "deb" | "rpm" | "flatpak" | "flatpakref" => Err("this is an installable package, not a directly runnable application.".into()),
        "appimage" => run(path.to_str().ok_or("application path is not valid UTF-8")?, &[]),
        _ => {
            let mut file = std::fs::File::open(path).map_err(|e| e.to_string())?;
            let mut magic = [0_u8; 4];
            use std::io::Read;
            file.read_exact(&mut magic).map_err(|_| "unknown application format")?;
            if magic != *b"\x7fELF" { return Err("unknown file format; refusing to execute it as a native binary.".into()); }
            run(path.to_str().ok_or("application path is not valid UTF-8")?, &[])
        }
    }
}
fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.get(1).is_some_and(|value| value == "--version") {
        println!("Alphex App Router {}", env!("CARGO_PKG_VERSION"));
        return;
    }
    if args.get(1).is_some_and(|value| value == "--self-test") {
        let uppercase = extension(Path::new("demo.EXE")) == "exe";
        let apk = extension(Path::new("demo.apk")) == "apk";
        let macos = extension(Path::new("demo.dmg")) == "dmg";
        let appimage = extension(Path::new("demo.AppImage")) == "appimage";
        if uppercase && apk && macos && appimage {
            println!("ALPHEX_APP_ROUTER_SELF_TEST=PASS");
        } else {
            eprintln!("ALPHEX_APP_ROUTER_SELF_TEST=FAIL");
            std::process::exit(1);
        }
        return;
    }
    let operation = args.get(1).map(String::as_str).unwrap_or("");
    let Some(file) = args.get(2) else {
        eprintln!("Usage: alphex-app <install|run> FILE | --version | --self-test");
        std::process::exit(2);
    };
    let result = match operation {
        "install" => install(Path::new(file)),
        "run" => launch(Path::new(file)),
        _ => Err("operation must be install or run".into()),
    };
    match result {
        Ok(code) => std::process::exit(code.code().unwrap_or(0)),
        Err(error) => { eprintln!("Alphex App Router: {error}"); std::process::exit(1); }
    }
}
