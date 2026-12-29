#include <SDL.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include "alphex/limits.h"
#include "alphex/point_projector.h"
#include "co_model_scene.h"
#include "shell.h"
#define WINDOW_WIDTH 800
#define WINDOW_HEIGHT 480
#define SCENE_CAPACITY 192U
static int draw_scene(SDL_Renderer *renderer, int width, int height, float elapsed_seconds, size_t *visible_points) {
    AlphexPoint3 points[SCENE_CAPACITY]; AlphexPoint2 projected;
    const AlphexCamera camera = {290.0f, 0.5f, 8.0f};
    const size_t count = alphex_scene_update(points, SCENE_CAPACITY, elapsed_seconds);
    size_t drawn = 0, i;
    if (renderer == NULL || visible_points == NULL) return -1;
    SDL_SetRenderDrawColor(renderer, 7, 12, 22, 255);
    if (SDL_RenderClear(renderer) != 0) return -1;
    for (i = 0; i < count; ++i) {
        if (!alphex_project_point(&points[i], &camera, width, height, &projected)) continue;
        SDL_SetRenderDrawColor(renderer, projected.red, projected.green, projected.blue, 255);
        if (SDL_RenderDrawPoint(renderer, projected.x, projected.y) != 0) return -1;
        ++drawn;
    }
    SDL_RenderPresent(renderer); *visible_points = drawn; return 0;
}
static int run_self_test(void) {
    SDL_Surface *surface = NULL; SDL_Renderer *renderer = NULL; SDL_RendererInfo info;
    size_t visible = 0; int result = 1;
    if (SDL_Init(SDL_INIT_TIMER) != 0) { fprintf(stderr, "SDL timer initialization failed: %s\n", SDL_GetError()); return 1; }
    surface = SDL_CreateRGBSurfaceWithFormat(0, WINDOW_WIDTH, WINDOW_HEIGHT, 32, SDL_PIXELFORMAT_ARGB8888);
    if (surface == NULL) { fprintf(stderr, "Software surface creation failed: %s\n", SDL_GetError()); goto cleanup; }
    renderer = SDL_CreateSoftwareRenderer(surface);
    if (renderer == NULL) { fprintf(stderr, "Software renderer creation failed: %s\n", SDL_GetError()); goto cleanup; }
    if (SDL_GetRendererInfo(renderer, &info) != 0 || (info.flags & SDL_RENDERER_SOFTWARE) == 0) {
        fprintf(stderr, "Renderer did not report CPU software rendering.\n"); goto cleanup;
    }
    if (draw_scene(renderer, WINDOW_WIDTH, WINDOW_HEIGHT, 1.25f, &visible) != 0 || visible == 0) {
        fprintf(stderr, "Software projection/render test failed.\n"); goto cleanup;
    }
    puts("ALPHEX_DESKTOP_SELF_TEST=PASS"); printf("version=%s\n", ALPHEX_VERSION);
    puts("renderer=SDL2_SOFTWARE_CPU"); printf("gpu_required=%u\n", ALPHEX_GPU_REQUIRED);
    printf("projected_points=%zu\n", visible);
    printf("fps_contract=%u..%u (160 is a cap; actual FPS must be measured)\n", ALPHEX_RENDER_MIN_FPS, ALPHEX_RENDER_MAX_FPS);
    printf("ram_target_mib=%u\n", (unsigned int)(ALPHEX_RAM_TARGET_BYTES / (1024ULL * 1024ULL)));
    printf("storage_target_mib=%u\n", (unsigned int)(ALPHEX_STORAGE_TARGET_BYTES / (1024ULL * 1024ULL)));
    result = 0;
cleanup:
    if (renderer != NULL) SDL_DestroyRenderer(renderer);
    if (surface != NULL) SDL_FreeSurface(surface);
    SDL_Quit(); return result;
}
static int run_benchmark(unsigned int seconds) {
    SDL_Surface *surface = NULL; SDL_Renderer *renderer = NULL;
    Uint64 frequency, start, end, frame_ticks, frames = 0;
    double elapsed, fps; int result = 1;
    if (seconds == 0U || seconds > 30U) return 2;
    if (SDL_Init(SDL_INIT_TIMER) != 0) { fprintf(stderr, "SDL timer initialization failed: %s\n", SDL_GetError()); return 1; }
    surface = SDL_CreateRGBSurfaceWithFormat(0, WINDOW_WIDTH, WINDOW_HEIGHT, 32, SDL_PIXELFORMAT_ARGB8888);
    if (surface == NULL) { fprintf(stderr, "Benchmark surface creation failed: %s\n", SDL_GetError()); goto cleanup; }
    renderer = SDL_CreateSoftwareRenderer(surface);
    if (renderer == NULL) { fprintf(stderr, "Benchmark software renderer failed: %s\n", SDL_GetError()); goto cleanup; }
    frequency = SDL_GetPerformanceFrequency(); if (frequency == 0) frequency = 1;
    frame_ticks = frequency / ALPHEX_RENDER_MAX_FPS; if (frame_ticks == 0) frame_ticks = 1;
    start = SDL_GetPerformanceCounter(); end = start + (Uint64)seconds * frequency;
    while (SDL_GetPerformanceCounter() < end) {
        const Uint64 frame_start = SDL_GetPerformanceCounter();
        const float time_value = (float)((double)(frame_start - start) / (double)frequency);
        size_t visible = 0;
        if (draw_scene(renderer, WINDOW_WIDTH, WINDOW_HEIGHT, time_value, &visible) != 0 || visible == 0) {
            fprintf(stderr, "Benchmark render failed: %s\n", SDL_GetError()); goto cleanup;
        }
        ++frames;
        while (SDL_GetPerformanceCounter() - frame_start < frame_ticks) SDL_Delay(0);
    }
    elapsed = (double)(SDL_GetPerformanceCounter() - start) / (double)frequency;
    fps = elapsed > 0.0 ? (double)frames / elapsed : 0.0;
    printf("ALPHEX_RENDER_BENCHMARK=COMPLETE\n"); printf("benchmark_seconds=%u\n", seconds);
    printf("measured_fps=%.2f\n", fps); printf("fps_cap=%u\n", ALPHEX_RENDER_MAX_FPS);
    printf("minimum_acceptance_fps=%u\n", ALPHEX_RENDER_MIN_FPS);
    printf("frame_budget_ms=%.3f\n", 1000.0 / (double)ALPHEX_RENDER_MAX_FPS);
    result = (fps >= (double)ALPHEX_RENDER_MIN_FPS && fps <= (double)ALPHEX_RENDER_MAX_FPS + 0.5) ? 0 : 1;
cleanup:
    if (renderer != NULL) SDL_DestroyRenderer(renderer);
    if (surface != NULL) SDL_FreeSurface(surface);
    SDL_Quit(); return result;
}
int main(int argc, char **argv) {
    if (argc == 1 || (argc == 2 && strcmp(argv[1], "--self-test") == 0)) return run_self_test();
    if (argc == 2 && strcmp(argv[1], "--shell-self-test") == 0) return alphex_shell_self_test();
    if (argc == 2 && strcmp(argv[1], "--window") == 0) return alphex_shell_run();
    if (argc == 3 && strcmp(argv[1], "--benchmark") == 0) {
        char *end = NULL; unsigned long seconds = strtoul(argv[2], &end, 10);
        if (end == argv[2] || *end != '\0' || seconds == 0UL || seconds > 30UL) {
            fprintf(stderr, "Benchmark duration must be 1..30 seconds.\n"); return 2;
        }
        return run_benchmark((unsigned int)seconds);
    }
    if (argc == 2 && strcmp(argv[1], "--version") == 0) { puts(ALPHEX_VERSION); return 0; }
    fprintf(stderr, "Usage: %s [--self-test | --shell-self-test | --benchmark 1..30 | --window | --version]\n", argv[0]);
    return 2;
}
