#include <assert.h>
#include <math.h>
#include <stdio.h>
#include "alphex/point_projector.h"
int main(void) {
    const AlphexCamera camera = {100.0f, 0.5f, 10.0f};
    AlphexPoint3 point = {0.0f, 0.0f, 2.0f, 10U, 20U, 30U};
    AlphexPoint2 output;
    assert(alphex_project_point(&point, &camera, 800, 480, &output));
    assert(output.x == 400 && output.y == 240);
    assert(output.red == 10U && output.green == 20U && output.blue == 30U);
    point.z = 0.1f;
    assert(!alphex_project_point(&point, &camera, 800, 480, &output));
    point.z = 2.0f;
    point.x = NAN;
    assert(!alphex_project_point(&point, &camera, 800, 480, &output));
    point.x = 1000.0f;
    assert(!alphex_project_point(&point, &camera, 800, 480, &output));
    assert(!alphex_project_point(NULL, &camera, 800, 480, &output));
    assert(!alphex_project_point(&point, NULL, 800, 480, &output));
    puts("test_projection: PASS");
    return 0;
}
