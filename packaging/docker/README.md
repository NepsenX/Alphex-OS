# Alphex Desktop 1.0 — Docker Preview

This image is a CPU-only preview of the Alphex Desktop user-space renderer. It tests the software 3D-dot-to-2D pipeline and a constrained runtime profile on a Linux host.

It is NOT a bootable Alphex OS image. Docker shares the host Linux kernel. A native OS needs a kernel, bootloader, initramfs and root filesystem.

## Build

    docker build -f packaging/docker/Dockerfile -t alphex-desktop:1.0 .

## Run automated self-tests

    docker run --rm --memory=128m --memory-swap=128m alphex-desktop:1.0 --self-test
    docker run --rm --memory=128m --memory-swap=128m alphex-desktop:1.0 --benchmark 2

The container receives a 128 MiB memory limit. The self-test uses an in-memory SDL software surface and needs no display or GPU.

## Open the visual preview (Linux + X11)

Temporarily allow the local root user inside the container to connect to the X server:

    xhost +SI:localuser:root

    docker run --rm -it --memory=128m --memory-swap=128m \
      -e DISPLAY="$DISPLAY" \
      -v /tmp/.X11-unix:/tmp/.X11-unix:ro \
      alphex-desktop:1.0 --window

Revoke the temporary permission after testing:

    xhost -SI:localuser:root

Press Escape or close the window to exit. This command targets local Linux X11. Wayland and Docker Desktop require host-specific display forwarding.

## Resource and rendering contract

- RAM: 128 MiB constrained preview target; complete native OS compliance is not yet measured.
- Storage: 200 MiB target for the eventual native system image; Docker test image dependencies are separate.
- GPU: none; SDL_RENDERER_SOFTWARE is required.
- 3D scene points are projected to 2D pixels and rendered on the CPU.
- Frame-rate contract: requested range 1–160 FPS, with 160 FPS as the cap. Actual FPS depends on CPU, display server, resolution and point count. At least 1 FPS must be measured on each target device; this code alone cannot guarantee it.

## Commands

- alphex-desktop --self-test: software-renderer smoke test
- alphex-desktop --benchmark 1..30: measured CPU software-renderer throughput
- alphex-desktop --window: interactive point-cloud preview
- alphex-server --self-test: headless Server profile configuration smoke test
- alphex-server --version: print build version

The Server executable is a profile smoke-test, not a running native Server OS.
