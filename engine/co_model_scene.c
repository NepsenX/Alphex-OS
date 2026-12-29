#include "co_model_scene.h"
#include <math.h>
#define ALPHEX_SCENE_POINT_COUNT 192U
#define ALPHEX_PI 3.14159265358979323846f
size_t alphex_scene_update(AlphexPoint3 *points, size_t capacity, float elapsed_seconds) {
    size_t count, i;
    if (points == NULL || capacity == 0 || !isfinite(elapsed_seconds)) return 0;
    count = capacity < ALPHEX_SCENE_POINT_COUNT ? capacity : ALPHEX_SCENE_POINT_COUNT;
    for (i = 0; i < count; ++i) {
        const float fraction = (float)i / (float)count;
        const float band = (float)(i % 4U) * 0.16f;
        const float angle = fraction * 2.0f * ALPHEX_PI + elapsed_seconds * 0.42f;
        points[i].x = cosf(angle) * (0.72f + band);
        points[i].y = sinf(angle * 2.7f) * (0.48f + band);
        points[i].z = 3.25f + sinf(angle * 0.63f) * 0.55f + band;
        points[i].red = (uint8_t)(80U + (i * 3U) % 150U);
        points[i].green = (uint8_t)(125U + (i * 7U) % 120U);
        points[i].blue = (uint8_t)(170U + (i * 11U) % 85U);
    }
    return count;
}
