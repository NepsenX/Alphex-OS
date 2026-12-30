# Alphex Desktop

The Desktop edition is the graphical operator surface for the Alphex Linux distribution. It runs as a normal Linux user-space application on top of the distribution's Xfce session base.

The Rust control surface provides Overview, Applications & compatibility, Linux System Telemetry, Blood Update Center, Blood Browser launch and Settings. It reads the actual running kernel release and Linux memory information; CPU/memory telemetry is routed through the Linux ADI provider and UPUP validation in the shared system layer.

The Desktop application is not a kernel, window manager, compositor or complete desktop session by itself. The rootfs profile currently starts Xfce/LightDM and launches this control surface at login. Full Alphex panel, shell, window manager and installer integration remain release work.
