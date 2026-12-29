#ifndef ALPHEX_CO_MODEL_SCENE_H
#define ALPHEX_CO_MODEL_SCENE_H
#include <stddef.h>
#include "alphex/point_projector.h"
/* Co-Model scene interface. Current implementation is deterministic demo data,
 * not a trained model. Future Co-Model output can use this point-array contract. */
size_t alphex_scene_update(AlphexPoint3 *points, size_t capacity, float elapsed_seconds);
#endif
