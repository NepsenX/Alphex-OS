#ifndef ALPHEX_LIMITS_H
#define ALPHEX_LIMITS_H
#include <stdbool.h>
#include <stdint.h>
#define ALPHEX_VERSION "1.0.0-foundation"
#define ALPHEX_RAM_TARGET_BYTES (128ULL * 1024ULL * 1024ULL)
#define ALPHEX_STORAGE_TARGET_BYTES (200ULL * 1024ULL * 1024ULL)
#define ALPHEX_RENDER_MIN_FPS 1U
#define ALPHEX_RENDER_MAX_FPS 160U
#define ALPHEX_GPU_REQUIRED 0U
#define ALPHEX_FRAME_BUDGET_NS (1000000000ULL / ALPHEX_RENDER_MAX_FPS)
/* Targets are acceptance limits; actual OS compliance needs device measurements. */
static inline bool alphex_budget_is_valid(uint64_t ram_bytes, uint64_t storage_bytes) {
    return ram_bytes > 0 && storage_bytes > 0 &&
           ram_bytes <= ALPHEX_RAM_TARGET_BYTES &&
           storage_bytes <= ALPHEX_STORAGE_TARGET_BYTES;
}
#endif
