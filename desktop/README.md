# Alphex Desktop

The Desktop edition is a native Rust application built with eframe/egui and the Glow renderer.

The refreshed control surface includes a persistent navigation rail, command search, light and dark themes, overview cards, application catalogue, resource view, Blood Update Center, Blood Browser launch, and settings. It is a user-space preview, not the compositor or a session running on a booted Alphex kernel.

Run:

    cargo run -p alphex-desktop
    cargo run -p alphex-desktop -- --self-test

Native window management, filesystem service, hardware controls, login/session manager, package installation, and booted-kernel integration remain future milestones.
