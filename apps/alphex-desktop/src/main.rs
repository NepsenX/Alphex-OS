use std::process::Command;
use blood_lang::parse_policy;
use eframe::egui;

const BLOOD_POLICY: &str = include_str!("../../../config/system-update.blood");

fn kernel_release() -> String {
    std::fs::read_to_string("/proc/sys/kernel/osrelease")
        .map(|value| value.trim().to_owned())
        .unwrap_or_else(|_| "Unavailable (not running on Linux)".to_owned())
}
fn memory_summary() -> String {
    let Ok(source) = std::fs::read_to_string("/proc/meminfo") else {
        return "Unavailable".to_owned();
    };
    let mut total = 0_u64;
    let mut available = 0_u64;
    for line in source.lines() {
        let mut parts = line.split_whitespace();
        match parts.next() {
            Some("MemTotal:") => total = parts.next().and_then(|v| v.parse::<u64>().ok()).unwrap_or(0),
            Some("MemAvailable:") => available = parts.next().and_then(|v| v.parse::<u64>().ok()).unwrap_or(0),
            _ => {}
        }
    }
    if total == 0 { return "Unavailable".to_owned(); }
    format!("{:.1} GiB total / {:.1} GiB available", total as f64 / 1_048_576.0, available as f64 / 1_048_576.0)
}
fn command_available(name: &str) -> bool {
    std::env::var_os("PATH").is_some_and(|paths| {
        std::env::split_paths(&paths).any(|dir| dir.join(name).is_file())
    })
}


#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Page { Overview, Apps, System, Blood, Browser, Settings }
impl Page {
    const fn title(self) -> &'static str {
        match self {
            Self::Overview => "Overview",
            Self::Apps => "Applications",
            Self::System => "System resources",
            Self::Blood => "Blood Update Center",
            Self::Browser => "Blood Browser",
            Self::Settings => "Settings",
        }
    }
}
struct Desktop {
    page: Page,
    dark: bool,
    search: String,
    browser_url: String,
    notice: String,
    launch_browser: bool,
}
impl Default for Desktop {
    fn default() -> Self {
        Self {
            page: Page::Overview, dark: false, search: String::new(),
            browser_url: "https://www.startpage.com".to_owned(),
            notice: "Preview session".to_owned(), launch_browser: false,
        }
    }
}
impl Desktop {
    fn navigation(&mut self, ui: &mut egui::Ui, page: Page, label: &str) {
        let selected = self.page == page;
        let width = ui.available_width();
        if ui.add_sized([width, 40.0],
            egui::Button::new(label).selected(selected).stroke(egui::Stroke::NONE)
        ).clicked() { self.page = page; }
    }
    fn overview(&mut self, ui: &mut egui::Ui) {
        ui.label(egui::RichText::new("ALPHEX UNIVERSAL OS")
            .size(11.0).strong().color(egui::Color32::from_rgb(30, 112, 190)));
        ui.add_space(8.0);
        ui.heading(egui::RichText::new("Your system, clearly in view.").size(30.0));
        ui.label("Linux at the core. Alphex intelligence and experience above it.");
        ui.add_space(22.0);
        ui.columns(2, |columns| {
            columns[0].group(|ui| {
                ui.label(egui::RichText::new("KERNEL FOUNDATION").size(10.0).strong());
                ui.heading("Linux kernel");
                ui.label(format!("Running kernel: {}", kernel_release()));
                ui.colored_label(egui::Color32::from_rgb(60, 130, 95), "Linux kernel detected");
            });
            columns[1].group(|ui| {
                ui.label(egui::RichText::new("SYSTEM UPDATES").size(10.0).strong());
                ui.heading("Blood");
                ui.label("Declarative policy, Ed25519 manifest verification, package staging.");
                ui.colored_label(egui::Color32::from_rgb(180, 105, 28), "Release key not configured");
            });
        });
        ui.add_space(12.0);
        ui.columns(2, |columns| {
            columns[0].group(|ui| {
                ui.label(egui::RichText::new("WEB APPLICATION").size(10.0).strong());
                ui.heading("Blood Browser");
                ui.label("Embedded platform WebView, hosted by a Rust application.");
                if ui.button("Open Blood Browser").clicked() {
                    self.page = Page::Browser;
                    self.launch_browser = true;
                }
            });
            columns[1].group(|ui| {
                ui.label(egui::RichText::new("SERVER EDITION").size(10.0).strong());
                ui.heading("Headless service");
                ui.label("Shared Rust contracts with health and status endpoints.");
                if ui.button("View system resources").clicked() { self.page = Page::System; }
            });
        });
        ui.add_space(16.0);
        ui.group(|ui| {
            ui.horizontal(|ui| {
                ui.label(egui::RichText::new("SESSION").strong());
                ui.label("Desktop - User-space preview");
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.label(egui::RichText::new(&self.notice).color(egui::Color32::from_rgb(60, 130, 95)));
                });
            });
        });
    }
    fn applications(&mut self, ui: &mut egui::Ui) {
        ui.heading("Applications & compatibility");
        ui.label("Alphex uses Linux as its native application platform. Other formats are routed through optional compatibility runtimes.");
        ui.add_space(14.0);
        ui.columns(2, |columns| {
            columns[0].group(|ui| {
                ui.heading("Linux applications");
                ui.label("ELF, .deb, Flatpak and AppImage");
                ui.colored_label(egui::Color32::from_rgb(60, 130, 95), "Native Linux support");
                ui.label("Runs against the Linux ABI and installed system libraries.");
            });
            columns[1].group(|ui| {
                ui.heading("Windows applications");
                ui.label("EXE and MSI");
                if command_available("wine") {
                    ui.colored_label(egui::Color32::from_rgb(60, 130, 95), "Wine detected");
                } else {
                    ui.colored_label(egui::Color32::from_rgb(180, 105, 28), "Wine not installed");
                }
                ui.label("Compatibility varies by application, architecture and graphics stack.");
            });
        });
        ui.add_space(10.0);
        ui.columns(2, |columns| {
            columns[0].group(|ui| {
                ui.heading("Android applications");
                ui.label("APK packages");
                if command_available("waydroid") {
                    ui.colored_label(egui::Color32::from_rgb(60, 130, 95), "Waydroid detected");
                } else {
                    ui.colored_label(egui::Color32::from_rgb(180, 105, 28), "Waydroid not installed");
                }
                ui.label("Requires a compatible kernel, Binder support and a supported graphics/session setup.");
            });
            columns[1].group(|ui| {
                ui.heading("macOS applications");
                ui.label("APP and DMG");
                if command_available("darling") {
                    ui.colored_label(egui::Color32::from_rgb(180, 105, 28), "Darling detected — limited");
                } else {
                    ui.colored_label(egui::Color32::from_rgb(180, 105, 28), "Not generally supported");
                }
                ui.label("No universal macOS GUI compatibility is promised on Linux.");
            });
        });
        ui.add_space(12.0);
        ui.group(|ui| {
            ui.heading("Blood App Router");
            ui.label("Use alphex-app run FILE or alphex-app install FILE to select a known runtime.");
            ui.label("The router never silently grants administrator permissions or disables app isolation.");
        });
        ui.add_space(8.0);
        ui.group(|ui| {
            ui.heading("Blood Browser");
            ui.label("Rust browser host using the Linux WebKitGTK platform engine.");
            if ui.button("Open Blood Browser").clicked() {
                self.page = Page::Browser;
                self.launch_browser = true;
            }
        });
    }
    fn system(&mut self, ui: &mut egui::Ui) {
        ui.heading("Linux kernel & system telemetry");
        ui.label(format!("Kernel release: {}", kernel_release()));
        ui.label(format!("Memory: {}", memory_summary()));
        ui.add_space(12.0);
        ui.columns(2, |columns| {
            columns[0].group(|ui| {
                ui.label(egui::RichText::new("KERNEL").strong());
                ui.heading("Linux");
                ui.label("Kernel owns scheduling, virtual memory, drivers, filesystems and process isolation.");
                ui.label("Alphex customizes the distribution and system services; it does not replace Linux with a second kernel.");
            });
            columns[1].group(|ui| {
                ui.label(egui::RichText::new("ADI / UPUP").strong());
                ui.heading("Linux telemetry");
                ui.label("CPU and memory are read from approved /proc interfaces.");
                ui.label("GPU and storage stay Unknown until an explicit provider is implemented.");
            });
        });
        ui.add_space(10.0);
        ui.group(|ui| {
            ui.heading("AI authority");
            ui.label("AI runs in user space and may recommend workload placement or resource changes.");
            ui.label("It cannot grant capabilities, load drivers, change kernel policy or override Linux security controls.");
        });
    }
    fn blood(&mut self, ui: &mut egui::Ui) {
        ui.heading("Blood Update Center");
        ui.label("Blood is parsed by Rust and defines the system's automatic update policy.");
        ui.add_space(12.0);
        match parse_policy(BLOOD_POLICY) {
            Ok(policy) => {
                ui.group(|ui| {
                    ui.label(format!("System: {}", policy.system_name));
                    ui.label(format!("Channel: {}", policy.channel));
                    ui.label(format!("Interval: {} hours", policy.interval_seconds / 3600));
                    ui.label(format!("HTTPS manifest: {}", policy.manifest_url));
                    ui.label("Signature: Ed25519 required");
                    ui.label("Rollback: required");
                    ui.label(format!("Release public key configured: {}", policy.signing_key_hex.is_some()));
                });
                ui.add_space(8.0);
                ui.colored_label(egui::Color32::from_rgb(180, 105, 28),
                    "Updates remain blocked until the official endpoint and public key are configured.");
                ui.label("Signed packages can be staged. Activation requires native boot slots and rollback support.");
            }
            Err(error) => { ui.colored_label(egui::Color32::RED, error.to_string()); }
        }
        if ui.button("Open Blood language documentation").clicked() {
            self.notice = "See docs/BLOOD-LANGUAGE.md".to_owned();
        }
    }
    fn browser(&mut self, ui: &mut egui::Ui) {
        ui.heading("Blood Browser");
        ui.label("Rust browser host with an embedded WebView supplied by the platform engine.");
        ui.add_space(12.0);
        ui.horizontal(|ui| {
            ui.label("Address");
            ui.add(egui::TextEdit::singleline(&mut self.browser_url).desired_width(430.0));
            if ui.button("Open").clicked() { self.launch_browser = true; }
        });
        ui.add_space(8.0);
        ui.label("Linux uses WebKitGTK through Wry. This is an embedded browser shell, not a new rendering engine.");
        ui.label("Tabs, profiles, extensions, download manager, and browser privacy controls are future work.");
    }
    fn settings(&mut self, ui: &mut egui::Ui) {
        ui.heading("Settings");
        ui.checkbox(&mut self.dark, "Use dark appearance");
        ui.separator();
        ui.label("Edition: Alphex Desktop");
        ui.label(format!("Version: {}", alphex_core::VERSION));
        ui.label("Kernel status: not bootable");
    }
}
impl eframe::App for Desktop {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        ctx.set_visuals(if self.dark { egui::Visuals::dark() } else { egui::Visuals::light() });
        ctx.style_mut(|style| {
            style.spacing.item_spacing = egui::vec2(12.0, 10.0);
            style.spacing.button_padding = egui::vec2(12.0, 9.0);
        });
        egui::TopBottomPanel::top("alphex_header").exact_height(60.0).show(ctx, |ui| {
            ui.horizontal(|ui| {
                ui.label(egui::RichText::new("⬡").size(28.0).strong()
                    .color(egui::Color32::from_rgb(30, 112, 190)));
                ui.vertical(|ui| {
                    ui.label(egui::RichText::new("ALPHEX").size(16.0).strong());
                    ui.label(egui::RichText::new("UNIVERSAL OS").size(9.0));
                });
                ui.add_space(20.0);
                let response = ui.add(egui::TextEdit::singleline(&mut self.search)
                    .hint_text("Search apps and settings").desired_width(330.0));
                if response.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                    let term = self.search.to_ascii_lowercase();
                    self.page = if term.contains("browser") { Page::Browser }
                        else if term.contains("blood") || term.contains("update") { Page::Blood }
                        else if term.contains("setting") { Page::Settings }
                        else if term.contains("resource") || term.contains("system") { Page::System }
                        else if term.contains("app") { Page::Apps }
                        else { Page::Overview };
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.button(if self.dark { "Light" } else { "Dark" }).clicked() { self.dark = !self.dark; }
                    ui.label(egui::RichText::new("PREVIEW").size(10.0).strong()
                        .color(egui::Color32::from_rgb(55, 135, 94)));
                });
            });
        });
        egui::SidePanel::left("alphex_navigation").resizable(false).exact_width(220.0).show(ctx, |ui| {
            ui.add_space(16.0);
            ui.label(egui::RichText::new("WORKSPACE").size(10.0).strong().color(egui::Color32::GRAY));
            ui.add_space(8.0);
            self.navigation(ui, Page::Overview, "Overview");
            self.navigation(ui, Page::Apps, "Applications");
            self.navigation(ui, Page::System, "System resources");
            ui.add_space(14.0);
            ui.label(egui::RichText::new("SYSTEM").size(10.0).strong().color(egui::Color32::GRAY));
            ui.add_space(8.0);
            self.navigation(ui, Page::Blood, "Blood Updates");
            self.navigation(ui, Page::Browser, "Blood Browser");
            self.navigation(ui, Page::Settings, "Settings");
            ui.with_layout(egui::Layout::bottom_up(egui::Align::Min), |ui| {
                ui.separator();
                ui.label(egui::RichText::new(format!("Alphex {}", alphex_core::VERSION)).size(10.0));
                ui.label(egui::RichText::new("Desktop edition").size(10.0).color(egui::Color32::GRAY));
            });
        });
        egui::CentralPanel::default().show(ctx, |ui| {
            ui.add_space(10.0);
            ui.horizontal(|ui| {
                ui.heading(self.page.title());
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.label(egui::RichText::new("Rust-native workspace").size(10.0)
                        .color(egui::Color32::GRAY));
                });
            });
            ui.separator();
            egui::ScrollArea::vertical().show(ui, |ui| {
                match self.page {
                    Page::Overview => self.overview(ui),
                    Page::Apps => self.applications(ui),
                    Page::System => self.system(ui),
                    Page::Blood => self.blood(ui),
                    Page::Browser => self.browser(ui),
                    Page::Settings => self.settings(ui),
                }
            });
        });
        if self.launch_browser {
            self.launch_browser = false;
            let raw = self.browser_url.trim();
            let url = if raw.contains("://") { raw.to_owned() } else { format!("https://{raw}") };
            let binary = std::env::current_exe().ok()
                .and_then(|path| path.parent().map(|dir| dir.join("blood-browser")))
                .filter(|path| path.is_file());
            let mut command = match binary {
                Some(path) => Command::new(path),
                None => Command::new("blood-browser"),
            };
            match command.arg("--url").arg(url).spawn() {
                Ok(_) => self.notice = "Blood Browser launched".to_owned(),
                Err(error) => self.notice = format!("Could not launch Blood Browser: {error}"),
            }
        }
        ctx.request_repaint_after(std::time::Duration::from_millis(500));
    }
}
fn main() -> eframe::Result {
    let args: Vec<String> = std::env::args().collect();
    if args.iter().any(|a| a == "--version") {
        println!("Alphex Desktop {}", alphex_core::VERSION);
        return Ok(());
    }
    if args.iter().any(|a| a == "--self-test") {
        let policy = parse_policy(BLOOD_POLICY).expect("sample Blood policy must parse");
        assert!(alphex_core::target_budget_is_valid());
        assert!(policy.require_signature && policy.require_rollback);
        println!("ALPHEX_DESKTOP_RUST_SELF_TEST=PASS");
        return Ok(());
    }
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([1360.0, 860.0])
            .with_min_inner_size([960.0, 640.0])
            .with_title("Alphex Desktop"),
        renderer: eframe::Renderer::Glow,
        ..Default::default()
    };
    eframe::run_native(
        "Alphex Desktop",
        options,
        Box::new(|_context| Ok(Box::new(Desktop::default()))),
    )
}
