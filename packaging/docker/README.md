# Alphex Desktop 1.0 — Docker + noVNC Preview

This image previews the current Alphex Desktop **user-space renderer**. It is not a bootable Alphex OS image: Docker shares the host Linux kernel.

The visual preview uses SDL2's CPU software renderer. It does not require a GPU. The current scene source is deterministic 192-point demo geometry, not a trained Co-Model or a complete desktop shell.

## 1. Build

From the repository root:

    docker build -f packaging/docker/Dockerfile -t alphex-desktop:1.0 .

## 2. Run the 128 MiB headless self-tests

    docker run --rm --memory=128m --memory-swap=128m alphex-desktop:1.0 --self-test
    docker run --rm --memory=128m --memory-swap=128m alphex-desktop:1.0 --benchmark 2

These tests do not require a display or GPU. The benchmark reports measured CPU software-rendering throughput and enforces a 160 FPS cap.

## 3. Open the visual Desktop preview in noVNC

Start the container with a VNC password of exactly eight ASCII characters:

    docker run --rm -d --name alphex-novnc ^
      --memory=512m --memory-swap=512m ^
      -p 127.0.0.1:6080:6080 ^
      -e VNC_PASSWORD=AlpxVNC1 ^
      alphex-desktop:1.0 --novnc

Replace the example password with your own eight-character password. The command above uses Windows PowerShell line continuation (^). On Linux/macOS, replace the carets with backslashes or put the command on one line.

Open this URL in Chrome, Firefox or Edge:

    http://127.0.0.1:6080/vnc.html?autoconnect=true&host=127.0.0.1&port=6080&path=websockify

Enter the same VNC password when noVNC prompts you.

Useful commands:

    docker logs -f alphex-novnc
    docker stop alphex-novnc
    docker rm alphex-novnc

The host port is explicitly bound to 127.0.0.1, so this example is intended for access from the same computer only. Do not change it to 0.0.0.0 or expose port 6080 directly to the public Internet without a separately reviewed secure access layer.

### Why does noVNC use 512 MiB here?

The noVNC test additionally runs Xvfb, x11vnc, websockify and browser-display support processes. Its 512 MiB container limit is a test harness setting, not an Alphex OS RAM claim. The 128 MiB headless self-test above remains a separate constrained test. The complete native OS still needs its own system-wide RAM measurement.

## 4. Rendering and resource contract

- RAM target for the eventual constrained OS profile: 128 MiB total; not yet certified for a complete native OS.
- Native system-image target: 200 MiB; Docker preview dependencies are separate.
- GPU: none required; SDL_RENDERER_SOFTWARE is used.
- Graphics path: 3D points are projected to 2D pixels and drawn by the CPU.
- Frame-rate range: 1–160 FPS. 160 FPS is the cap; at least 1 FPS must be measured on a named device/workload and is not universally guaranteed.

## 5. Other commands

- alphex-desktop --self-test: software-renderer smoke test.
- alphex-desktop --benchmark 1..30: measured CPU renderer benchmark.
- alphex-desktop --window: interactive display mode when a host display is supplied.
- alphex-server --self-test: headless Server profile configuration smoke test.
- alphex-server --version: print build version.

The Server executable is currently a profile smoke-test, not a production server daemon.
