#include <math.h>
#include <stdio.h>
#include <stdlib.h>

/*
 * Alphex Tiny ML Resource Governor (Pure C, Zero-Dependency)
 *
 * A lightweight online logistic-regression model designed for ultra-low-spec
 * devices (tiny RAM footprint, CPU-only, no GPU). Predicts memory/CPU pressure
 * risk in [0, 1] and outputs an action policy for the OS or userspace daemon.
 */

#define NUM_FEATURES 4

typedef struct {
    double w[NUM_FEATURES];
    double b;
    double lr;
} TinyMLModel;

typedef struct {
    double ram_used;   /* 0.0 - 1.0 */
    double psi_mem;    /* 0.0 - 1.0 (normalized PSI avg10) */
    double cpu_load;   /* 0.0 - 1.0 */
    double swap_used;  /* 0.0 - 1.0 */
} SystemMetrics;

static double sigmoid(double z) {
    if (z < -30.0) return 0.0;
    if (z > 30.0) return 1.0;
    return 1.0 / (1.0 + exp(-z));
}

static void model_init(TinyMLModel *m) {
    /* Sensible initial weights: RAM and PSI dominate pressure risk */
    m->w[0] = 3.2;  /* ram_used */
    m->w[1] = 3.8;  /* psi_mem */
    m->w[2] = 1.1;  /* cpu_load */
    m->w[3] = 2.0;  /* swap_used */
    m->b    = -4.0;
    m->lr   = 0.15;
}

static double model_predict(const TinyMLModel *m, const SystemMetrics *s) {
    double z = m->b
        + m->w[0] * s->ram_used
        + m->w[1] * s->psi_mem
        + m->w[2] * s->cpu_load
        + m->w[3] * s->swap_used;
    return sigmoid(z);
}

static void model_update(TinyMLModel *m, const SystemMetrics *s, double target) {
    double pred = model_predict(m, s);
    double err = pred - target;
    m->w[0] -= m->lr * err * s->ram_used;
    m->w[1] -= m->lr * err * s->psi_mem;
    m->w[2] -= m->lr * err * s->cpu_load;
    m->w[3] -= m->lr * err * s->swap_used;
    m->b    -= m->lr * err;
}

static const char *decide_action(double risk) {
    if (risk >= 0.85) return "EMERGENCY_SUSPEND (freeze idle bg tasks)";
    if (risk >= 0.65) return "RECLAIM_CACHE (drop pagecache + push zram)";
    if (risk >= 0.40) return "THROTTLE_BG (lower background cgroup cpu.weight)";
    return "NORMAL";
}

int main(void) {
    TinyMLModel model;
    model_init(&model);

    /* Minimal online calibration samples (low / medium / high pressure) */
    const SystemMetrics train_x[] = {
        {0.25, 0.02, 0.10, 0.00},
        {0.55, 0.15, 0.35, 0.10},
        {0.82, 0.45, 0.70, 0.40},
        {0.94, 0.80, 0.90, 0.75},
    };
    const double train_y[] = {0.0, 0.0, 1.0, 1.0};

    for (int epoch = 0; epoch < 50; ++epoch) {
        for (int i = 0; i < 4; ++i) {
            model_update(&model, &train_x[i], train_y[i]);
        }
    }

    const SystemMetrics samples[] = {
        {0.30, 0.05, 0.20, 0.00},
        {0.62, 0.28, 0.45, 0.20},
        {0.80, 0.50, 0.60, 0.45},
        {0.95, 0.85, 0.90, 0.80},
    };

    printf("=== Alphex Tiny ML Resource Governor (C, CPU-only) ===\n");
    printf("Model state size : %zu bytes\n\n", sizeof(TinyMLModel));
    for (int i = 0; i < 4; ++i) {
        double risk = model_predict(&model, &samples[i]);
        printf("Sample %d | RAM=%.2f PSI=%.2f CPU=%.2f SWAP=%.2f -> risk=%.3f | %s\n",
               i + 1,
               samples[i].ram_used,
               samples[i].psi_mem,
               samples[i].cpu_load,
               samples[i].swap_used,
               risk,
               decide_action(risk));
    }
    return 0;
}
