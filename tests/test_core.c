#include <assert.h>
#include <stdio.h>
#include "alphex/limits.h"
int main(void) {
    assert(ALPHEX_RAM_TARGET_BYTES == 128ULL * 1024ULL * 1024ULL);
    assert(ALPHEX_STORAGE_TARGET_BYTES == 200ULL * 1024ULL * 1024ULL);
    assert(ALPHEX_RENDER_MIN_FPS == 1U && ALPHEX_RENDER_MAX_FPS == 160U);
    assert(ALPHEX_GPU_REQUIRED == 0U);
    assert(alphex_budget_is_valid(1U, 1U));
    assert(alphex_budget_is_valid(ALPHEX_RAM_TARGET_BYTES, ALPHEX_STORAGE_TARGET_BYTES));
    assert(!alphex_budget_is_valid(ALPHEX_RAM_TARGET_BYTES + 1U, 1U));
    assert(!alphex_budget_is_valid(1U, ALPHEX_STORAGE_TARGET_BYTES + 1U));
    assert(!alphex_budget_is_valid(0U, 1U));
    assert(!alphex_budget_is_valid(1U, 0U));
    puts("test_core: PASS");
    return 0;
}
