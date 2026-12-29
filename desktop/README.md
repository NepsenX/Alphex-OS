# Alphex Desktop OS 1.0 Foundation

The current Desktop implementation is a small visual user-space prototype, not a bootable OS desktop session.

## CPU-only renderer

The preview is built with SDL2 and explicitly requests SDL_RENDERER_SOFTWARE. Co-Model's current scene provider generates deterministic test points; the shared point projector transforms those 3D coordinates into 2D pixel coordinates. A future Co-Model implementation can replace the scene provider without changing the projection interface.

The renderer enforces a 160 frames-per-second cap (6.25 ms frame budget). The benchmark reports actual throughput; actual FPS depends on the CPU, resolution, display server and point count. The 1 FPS floor is a per-device acceptance test, not a guaranteed minimum.

## Build and test

    make clean release
    build/alphex-desktop --self-test
    build/alphex-desktop --benchmark 2

## Interactive preview

    build/alphex-desktop --window

No GPU is required. The visual window needs an available desktop display. For a Docker test, see packaging/docker/README.md.

## Current limits

This prototype does not yet provide a window manager, login manager, input stack, display driver, package manager, kernel boot, root filesystem or installer. Those belong to the native Desktop OS milestones.
