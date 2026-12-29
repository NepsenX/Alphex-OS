#include <stdio.h>
#include <string.h>
#include "alphex/limits.h"
static int self_test(void) {
    if (!alphex_budget_is_valid(ALPHEX_RAM_TARGET_BYTES, ALPHEX_STORAGE_TARGET_BYTES)) {
        fputs("Server profile budget validation failed.\n", stderr);
        return 1;
    }
    puts("ALPHEX_SERVER_PROFILE_SELF_TEST=PASS");
    printf("version=%s\n", ALPHEX_VERSION);
    puts("profile=HEADLESS");
    puts("gpu_required=0");
    printf("ram_target_bytes=%llu\n", (unsigned long long)ALPHEX_RAM_TARGET_BYTES);
    printf("storage_target_bytes=%llu\n", (unsigned long long)ALPHEX_STORAGE_TARGET_BYTES);
    return 0;
}
int main(int argc, char **argv) {
    if (argc == 1 || (argc == 2 && strcmp(argv[1], "--self-test") == 0))
        return self_test();
    if (argc == 2 && strcmp(argv[1], "--version") == 0) {
        puts(ALPHEX_VERSION);
        return 0;
    }
    fputs("This is a Server profile smoke-test, not a bootable Server OS.\n", stderr);
    fprintf(stderr, "Usage: %s [--self-test | --version]\n", argv[0]);
    return 2;
}
