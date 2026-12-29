/*
 * AARI-RDP-02 persistence fallback — C reference implementation.
 * Build: gcc -std=c11 -O2 -Wall -Wextra -Werror persistence_predictor.c -o persistence_predictor
 *
 * Modes (for testing only; the predictor itself is aari_persistence_predict):
 *   persistence_predictor parity < samples.csv   # 9 comma-separated features per line
 *   persistence_predictor bench <iterations>     # latency + this process's peak RSS
 */
#define _POSIX_C_SOURCE 200809L

#include <math.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <time.h>

#include "persistence_predictor.h"

static int is_valid(const double x[AARI_P_FEATURES])
{
    for (int i = 0; i < AARI_P_FEATURES; i++) {
        if (!isfinite(x[i])) return 0;
    }
    if (x[AARI_P_IDX_CPU_T2] < 0.0 || x[AARI_P_IDX_CPU_T2] > AARI_P_CPU_MAX) return 0;
    if (x[AARI_P_IDX_CPU_T1] < 0.0 || x[AARI_P_IDX_CPU_T1] > AARI_P_CPU_MAX) return 0;
    if (x[AARI_P_IDX_MEM_T2] < 0.0 || x[AARI_P_IDX_MEM_T2] > AARI_P_MEM_MAX) return 0;
    if (x[AARI_P_IDX_MEM_T1] < 0.0 || x[AARI_P_IDX_MEM_T1] > AARI_P_MEM_MAX) return 0;
    if (x[AARI_P_IDX_DUR_T2] <= 0.0 || x[AARI_P_IDX_DUR_T2] > AARI_P_DUR_MAX) return 0;
    if (x[AARI_P_IDX_DUR_T1] <= 0.0 || x[AARI_P_IDX_DUR_T1] > AARI_P_DUR_MAX) return 0;
    if (x[AARI_P_IDX_RATE_T1] <= 0.0 || x[AARI_P_IDX_RATE_T1] > AARI_P_RATE_MAX) return 0;
    return 1;
}

int aari_persistence_predict(const double x[AARI_P_FEATURES], aari_p_estimate *out)
{
    if (out == NULL) return AARI_P_INVALID;
    if (x == NULL || !is_valid(x)) {
        out->cpu = 0.0;
        out->mem = 0.0;
        return AARI_P_INVALID;
    }
    out->cpu = x[AARI_P_IDX_CPU_T1];
    out->mem = x[AARI_P_IDX_MEM_T1];
    return AARI_P_OK;
}

static int read_peak_rss_kib(long *kib)
{
    FILE *f = fopen("/proc/self/status", "r");
    char line[256];
    if (!f) return 0;
    while (fgets(line, sizeof line, f)) {
        if (strncmp(line, "VmHWM:", 6) == 0) {
            *kib = strtol(line + 6, NULL, 10);
            fclose(f);
            return 1;
        }
    }
    fclose(f);
    return 0;
}

static int run_parity(void)
{
    char line[1024];
    size_t n = 0;
    while (fgets(line, sizeof line, stdin)) {
        double x[AARI_P_FEATURES];
        char *p = line;
        int ok = 1;
        for (int i = 0; i < AARI_P_FEATURES; i++) {
            char *end = NULL;
            x[i] = strtod(p, &end);
            if (end == p) { ok = 0; break; }
            p = end;
            if (i < AARI_P_FEATURES - 1) {
                if (*p != ',') { ok = 0; break; }
                p++;
            }
        }
        if (!ok) {
            fprintf(stderr, "parse error at line %zu\n", n + 1);
            return 2;
        }
        aari_p_estimate e;
        int status = aari_persistence_predict(x, &e);
        printf("%d,%.17g,%.17g\n", status, e.cpu, e.mem);
        n++;
    }
    return 0;
}

static int run_bench(long iterations)
{
    const double x[AARI_P_FEATURES] = {0.012, 0.015, 1.2e6, 1.3e6, 0.003, 1.0e5,
                                       300.0, 300.0, 300.0};
    double acc = 0.0;
    struct timespec t0, t1;
    clock_gettime(CLOCK_MONOTONIC, &t0);
    for (long i = 0; i < iterations; i++) {
        aari_p_estimate e;
        aari_persistence_predict(x, &e);
        acc += e.cpu + e.mem;
    }
    clock_gettime(CLOCK_MONOTONIC, &t1);
    double ns = ((double)(t1.tv_sec - t0.tv_sec) * 1e9 +
                 (double)(t1.tv_nsec - t0.tv_nsec)) / (double)iterations;
    long rss = -1;
    read_peak_rss_kib(&rss);
    printf("iterations=%ld ns_per_prediction=%.3f checksum=%.6f peak_rss_kib=%ld\n",
           iterations, ns, acc, rss);
    return 0;
}

int main(int argc, char **argv)
{
    if (argc >= 2 && strcmp(argv[1], "parity") == 0) return run_parity();
    if (argc >= 3 && strcmp(argv[1], "bench") == 0) {
        long it = strtol(argv[2], NULL, 10);
        if (it <= 0) return 2;
        return run_bench(it);
    }
    fprintf(stderr, "usage: %s parity < samples.csv | bench <iterations>\n", argv[0]);
    return 2;
}
