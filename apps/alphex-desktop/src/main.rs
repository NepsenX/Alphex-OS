use std::process::Command;
use blood_lang::parse_policy;
use eframe::egui;

const BLOOD_POLICY: &str = include_str!("../../../config/system-update.blood");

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
        ui.label("One Rust foundation for the Desktop and Server editions.");
        ui.add_space(22.0);
        ui.columns(2, |columns| {
            columns[0].group(|ui| {
                ui.label(egui::RichText::new("KERNEL FOUNDATION").size(10.0).strong());
                ui.heading("Rust core");
                ui.label("no_std capability, task-state, and resource contracts.");
                ui.colored_label(egui::Color32::from_rgb(180, 105, 28), "Not bootable yet");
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
        ui.heading("Applications");
        ui.label("System tools available in this Rust foundation.");
        ui.add_space(14.0);
        ui.columns(2, |columns| {
            columns[0].group(|ui| {
                ui.heading("Blood Browser");
                ui.label("Embedded web content using the platform engine.");
                if ui.button("Launch browser").clicked() {
                    self.page = Page::Browser;
                    self.launch_browser = true;
                }
            });
            columns[1].group(|ui| {
                ui.heading("Blood Update Center");
                ui.label("Update policy, signed releases, and staging.");
                if ui.button("View updates").clicked() { self.page = Page::Blood; }
            });
        });
        ui.add_space(12.0);
        ui.columns(2, |columns| {
            columns[0].group(|ui| {
                ui.heading("System Monitor");
                ui.label("Resource-contract and runtime status view.");
            });
            columns[1].group(|ui| {
                ui.heading("AI Runtime");
                ui.label("Advisory estimator foundation; no trained weights or kernel authority.");
            });
        });
    }
    fn system(&mut self, ui: &mut egui::Ui) {
        ui.heading("System resources");
        ui.label("These are design targets, not measured whole-system usage.");
        ui.add_space(16.0);
        ui.columns(2, |columns| {
            columns[0].group(|ui| {
                ui.label("Memory target");
                ui.heading("128 MiB");
                ui.label("Not certified on native hardware.");
            });
            columns[1].group(|ui| {
                ui.label("System storage target");
                ui.heading("200 MiB");
                ui.label("Not certified as a complete image.");
            });
        });
        ui.add_space(14.0);
        ui.group(|ui| {
            ui.heading("Authority model");
            ui.label("AI estimates are advisory only. Deterministic kernel policy remains authoritative.");
            ui.label("UPUP has no live ADI hardware providers in this foundation.");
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
