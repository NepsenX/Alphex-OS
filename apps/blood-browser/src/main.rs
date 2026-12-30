#[cfg(target_os = "linux")]
mod linux_browser {
    use gtk;
    use url::Url;
    use winit::application::ApplicationHandler;
    use winit::dpi::PhysicalSize;
    use winit::event::WindowEvent;
    use winit::event_loop::{ActiveEventLoop, EventLoop};
    use winit::window::{Window, WindowId};
    use wry::{WebView, WebViewBuilder};

    fn normalize_url(input: &str) -> Result<String, String> {
        let value = if input.contains("://") { input.to_owned() } else { format!("https://{input}") };
        let parsed = Url::parse(&value).map_err(|e| e.to_string())?;
        if !matches!(parsed.scheme(), "https" | "http") || parsed.host_str().is_none() {
            return Err("only valid HTTP and HTTPS URLs are supported".into());
        }
        Ok(parsed.to_string())
    }
    struct Browser {
        url: String,
        window: Option<Window>,
        webview: Option<WebView>,
        error: Option<String>,
    }
    impl ApplicationHandler for Browser {
        fn resumed(&mut self, loop_handle: &ActiveEventLoop) {
            if self.window.is_some() { return; }
            if let Err(e) = gtk::init() {
                self.error = Some(format!("GTK initialization failed: {e}"));
                loop_handle.exit();
                return;
            }
            let attrs = Window::default_attributes()
                .with_title("Blood Browser - Alphex")
                .with_inner_size(PhysicalSize::new(1360, 900));
            let window = match loop_handle.create_window(attrs) {
                Ok(w) => w,
                Err(e) => {
                    self.error = Some(format!("window creation failed: {e}"));
                    loop_handle.exit();
                    return;
                }
            };
            match WebViewBuilder::new().with_url(&self.url).build(&window) {
                Ok(view) => { self.webview = Some(view); self.window = Some(window); }
                Err(e) => { self.error = Some(format!("WebView creation failed: {e}")); loop_handle.exit(); }
            }
        }
        fn window_event(&mut self, loop_handle: &ActiveEventLoop, _id: WindowId, event: WindowEvent) {
            if matches!(event, WindowEvent::CloseRequested) { loop_handle.exit(); }
        }
        fn about_to_wait(&mut self, _loop_handle: &ActiveEventLoop) {
            while gtk::events_pending() { gtk::main_iteration_do(false); }
        }
    }
    fn run(url: String) -> Result<(), String> {
        let event_loop = EventLoop::new().map_err(|e| e.to_string())?;
        let mut browser = Browser { url, window: None, webview: None, error: None };
        event_loop.run_app(&mut browser).map_err(|e| e.to_string())?;
        if let Some(e) = browser.error { return Err(e); }
        Ok(())
    }
    fn self_test() -> Result<(), String> {
        let valid = normalize_url("https://www.example.com")?;
        if !valid.starts_with("https://") { return Err("HTTPS normalization failed".into()); }
        if normalize_url("javascript:alert(1)").is_ok() || normalize_url("file:///etc/passwd").is_ok() {
            return Err("unsafe URL scheme was accepted".into());
        }
        println!("BLOOD_BROWSER_RUST_SELF_TEST=PASS");
        Ok(())
    }
    pub fn cli() -> Result<(), String> {
        let args: Vec<String> = std::env::args().collect();
        if args.iter().any(|a| a == "--self-test") { return self_test(); }
        let url = args.windows(2).find(|p| p[0] == "--url")
            .map(|p| p[1].as_str()).unwrap_or("https://www.startpage.com");
        run(normalize_url(url)?)
    }
}
#[cfg(target_os = "linux")]
fn main() {
    if let Err(e) = linux_browser::cli() { eprintln!("Blood Browser: {e}"); std::process::exit(1); }
}
#[cfg(not(target_os = "linux"))]
fn main() {
    eprintln!("Blood Browser currently has a Linux WebKitGTK host only.");
    std::process::exit(2);
}
