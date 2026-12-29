# Alphex Desktop Docker + noVNC preview

This container builds and runs the Alphex Desktop 2D user-space shell. It does not boot a separate operating system or provide a replacement kernel. Docker shares the host kernel.

## Build

    docker build -f packaging/docker/Dockerfile -t alphex-desktop:1.0 .

The image includes SDL2, SDL2_ttf, DejaVu fonts, Xvfb, x11vnc, noVNC and websockify. The visual shell is rendered by SDL2's CPU software renderer.

## Run headless tests

    docker run --rm --memory=128m --memory-swap=128m alphex-desktop:1.0 --self-test
    docker run --rm --memory=128m --memory-swap=128m alphex-desktop:1.0 --benchmark 2
    docker run --rm alphex-desktop:1.0 --shell-self-test

## Run the 2D desktop through noVNC

Use an eight-character ASCII password (the example below is not a secret):

    docker rm -f alphex-novnc 2>/dev/null || true
    docker run -d \
      --name alphex-novnc \
      --memory=512m --memory-swap=512m \
      -p 8080:6080 \
      -e VNC_PASSWORD=AlpxVNC1 \
      alphex-desktop:1.0 --novnc

Open http://127.0.0.1:8080/vnc.html?autoconnect=true&resize=scale&path=websockify locally. In Google Cloud Shell, use Web Preview on port 8080; Cloud Shell provides the corresponding browser URL.

The 512 MiB limit is for the complete Xvfb + VNC + websockify + SDL desktop preview. It is not proof that the final Alphex OS fits the 128 MiB system RAM target. The 128 MiB headless checks are separate.

## Stop and inspect

    docker logs --tail=100 alphex-novnc
    docker stop alphex-novnc
    docker rm alphex-novnc

## Current preview capabilities

The 2D desktop includes a wallpaper, desktop shortcuts, Start/search menu, bottom taskbar, running-app indicators, clock/date, draggable/resizable/minimizable/maximizable windows, quick settings, notifications and 14 built-in app surfaces: Files, Browser entry, Terminal, Settings, System Monitor, Text Editor, Calculator, Calendar, App Center, Co-Model, Help Center, About, Recycle Bin and Network.

Some controls are intentionally preview-only. The Browser app hands URLs to the host when supported but does not bundle a browser engine. Wi-Fi, Bluetooth, brightness and volume switches do not control physical hardware. Files uses demo folders; App Center does not download packages. The terminal exposes built-in demo commands and does not execute arbitrary host commands.
