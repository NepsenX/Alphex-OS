#ifndef ALPHEX_POINT_PROJECTOR_H
#define ALPHEX_POINT_PROJECTOR_H
#include <stdbool.h>
#include <stdint.h>
typedef struct { float x, y, z; uint8_t red, green, blue; } AlphexPoint3;
typedef struct { float focal_length, near_plane, far_plane; } AlphexCamera;
typedef struct { int x, y; uint8_t red, green, blue; } AlphexPoint2;
/* CPU perspective projection: one 3D point becomes one 2D pixel. */
bool alphex_project_point(const AlphexPoint3 *point, const AlphexCamera *camera,
                          int width, int height, AlphexPoint2 *output);
#endif
