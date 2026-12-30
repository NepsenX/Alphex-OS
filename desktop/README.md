# Alphex Desktop OS — 2D Desktop Shell Preview

The Desktop edition now opens a 2D desktop-shell prototype instead of showing the Co-Model point cloud as the entire screen. The shell is rendered by SDL2 software rendering and SDL2_ttf; it does not require a GPU.

## Desktop experience

- Desktop wallpaper, shortcuts and branded top-left identity.
- Bottom taskbar with Start, search, pinned apps, running-app indicators, status tray, clock and date.
- Start menu with pinned applications, app search and an app-catalogue entry.
- Multi-window shell: focus, drag, resize, minimize, maximize and close.
- Quick settings panel with preview-only Wi-Fi, Bluetooth, brightness, volume and night-light controls.
- Notifications panel and preview-session exit control.
- Responsive desktop layout for the 1280x720 noVNC test display and smaller local windows.

## Visual design direction

The desktop shell uses a traditional, lightweight Xfce-inspired arrangement: a thin top panel with Applications / Places / System, left-side desktop shortcuts, a blue-teal Alphex wallpaper, resizable application windows, and a centered bottom launcher dock. The visual implementation and Alphex mountain mark are original; this is not the Xfce desktop environment and does not include Alpine Linux branding or artwork.

## Built-in applications

| App | Current preview capability |
|---|---|
| Files | Home folders and a lightweight demo folder view |
| Browser | Address bar and external-link handoff; no embedded browser engine yet |
| Terminal | Built-in commands: help, clear, ls, pwd, uname, whoami, date, free, version, neofetch |
| Settings | Dark/light theme and wallpaper switching |
| System Monitor | Renderer FPS and process memory information where available |
| Text Editor | Basic text entry and save to alphex-note.txt inside the preview working directory |
| Calculator | Basic +, -, x, / arithmetic |
| Calendar | Current local date and clock |
| App Center | Catalogue and app launch for built-in applications |
| Co-Model | Existing 3D-point-to-2D CPU scene, now as a separate app window |
| Help Center | Desktop shortcuts, apps and known preview limitations |
| About Alphex | Version, renderer and implementation status |
| Recycle Bin | Empty demo view |
| Network | Preview-only connectivity controls and status |

## Controls

- Click Start or press Ctrl + Space to open the app menu.
- Double-click a desktop shortcut to launch its application.
- Drag an app by its title bar. The title-bar controls minimize, maximize/restore and close it.
- Drag the bottom-right corner to resize an app window.
- Alt + F4 closes the active app window; Esc closes an open menu or the active app.
- In Terminal, type help for the supported commands. External host shell commands are deliberately not executed.
- In Text Editor, use Ctrl + S or the Save note button.
- In Calculator, press Enter to calculate.

## Build and test

Requirements: GCC or Clang, Make, pkg-config, SDL2, SDL2_ttf and the DejaVu Sans fonts.

    make clean release
    build/alphex-desktop --self-test
    build/alphex-desktop --shell-self-test
    build/alphex-desktop --benchmark 2
    build/alphex-desktop --window

The renderer's point-projection benchmark retains its 160 FPS cap. The interactive desktop shell targets 60 FPS to leave CPU time for window and text rendering.

## What this is not yet

This is a visible desktop-shell prototype running as a user-space SDL application. It is not a complete bootable OS, Linux desktop environment or native kernel session. Native storage mounting, a real browser engine, package downloads, hardware Wi-Fi/Bluetooth/audio/brightness services, login/session manager, display/input driver stack, native power management and a bootable installer are not connected yet. The quick-setting controls therefore change preview UI state only. Docker/noVNC shares the host kernel and only displays this user-space preview.

The 128 MiB RAM and 200 MiB system-storage figures remain whole-system targets; the desktop shell and noVNC preview have not been proven to fit those budgets.
