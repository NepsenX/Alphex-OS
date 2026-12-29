#include "alphex/point_projector.h"
#include <math.h>
#include <stddef.h>
bool alphex_project_point(const AlphexPoint3 *point, const AlphexCamera *camera,
                          int width, int height, AlphexPoint2 *output) {
    float cx, cy, px, py, scale;
    if (point == NULL || camera == NULL || output == NULL || width <= 0 || height <= 0)
        return false;
    if (!isfinite(point->x) || !isfinite(point->y) || !isfinite(point->z) ||
        !isfinite(camera->focal_length) || !isfinite(camera->near_plane) ||
        !isfinite(camera->far_plane)) return false;
    if (camera->focal_length <= 0.0f || camera->near_plane <= 0.0f ||
        camera->far_plane <= camera->near_plane ||
        point->z < camera->near_plane || point->z > camera->far_plane) return false;
    cx = (float)width * 0.5f;
    cy = (float)height * 0.5f;
    scale = camera->focal_length / point->z;
    px = cx + point->x * scale;
    py = cy - point->y * scale;
    if (!isfinite(px) || !isfinite(py) || px < 0.0f || py < 0.0f ||
        px >= (float)width || py >= (float)height) return false;
    output->x = (int)lroundf(px);
    output->y = (int)lroundf(py);
    if (output->x >= width) output->x = width - 1;
    if (output->y >= height) output->y = height - 1;
    output->red = point->red;
    output->green = point->green;
    output->blue = point->blue;
    return true;
}
