#include <math.h>
#include <stdio.h>

/*
 * Alphex Tiny Resource-Risk Governor — synthetic smoke demonstration.
 *
 * Samples below are synthetic. This is not a model trained on real device
 * telemetry and it does not execute operating-system actions.
 *
 * A production AARI model must be trained offline, evaluated on held-out
 * devices/time periods and exported as a versioned inference artifact.
 * Every recommendation remains advisory and must pass an OS policy gate.
 */

#define NUM_FEATURES 4

typedef struct {
    double weights[NUM_FEATURES];
    double bias;
    double learning_rate;
} TinyMLModel;

typedef struct {
    double ram_used;   /* normalized feature: 0.0 - 1.0 */
    double psi_mem;    /* normalized feature: 0.0 - 1.0 */
    double cpu_load;   /* normalized feature: 0.0 - 1.0 */
    double swap_used;  /* normalized feature: 0.0 - 1.0 */
} SystemMetrics;

static int metrics_valid(const SystemMetrics *metrics) {
    if (!metrics) return 0;
    return isfinite(metrics->ram_used) && metrics->ram_used >= 0.0 && metrics->ram_used <= 1.0 &&
           isfinite(metrics->psi_mem) && metrics->psi_mem >= 0.0 && metrics->psi_mem <= 1.0 &&
           isfinite(metrics->cpu_load) && metrics->cpu_load >= 0.0 && metrics->cpu_load <= 1.0 &&
           isfinite(metrics->swap_used) && metrics->swap_used >= 0.0 && metrics->swap_used <= 1.0;
}

static double sigmoid(double value) {
    if (value < -30.0) return 0.0;
    if (value > 30.0) return 1.0;
    return 1.0 / (1.0 + exp(-value));
}

static void model_init(TinyMLModel *model) {
    /* Hand-set demonstration parameters; replace with evaluated model data. */
    model->weights[0] = 3.2;
    model->weights[1] = 3.8;
    model->weights[2] = 1.1;
    model->weights[3] = 2.0;
    model->bias = -4.0;
    model->learning_rate = 0.15;
}

static double model_score(const TinyMLModel *model, const SystemMetrics *metrics) {
    double value;
    if (!model || !metrics_valid(metrics)) return NAN;

    value = model->bias
        + model->weights[0] * metrics->ram_used
        + model->weights[1] * metrics->psi_mem
        + model->weights[2] * metrics->cpu_load
        + model->weights[3] * metrics->swap_used;
    return sigmoid(value);
}

static void model_update(TinyMLModel *model, const SystemMetrics *metrics, double target) {
    double score;
    double error;

    if (!model || !metrics_valid(metrics) || !isfinite(target) ||
        target < 0.0 || target > 1.0) return;

    score = model_score(model, metrics);
    if (!isfinite(score)) return;
    error = score - target;

    model->weights[0] -= model->learning_rate * error * metrics->ram_used;
    model->weights[1] -= model->learning_rate * error * metrics->psi_mem;
    model->weights[2] -= model->learning_rate * error * metrics->cpu_load;
    model->weights[3] -= model->learning_rate * error * metrics->swap_used;
    model->bias -= model->learning_rate * error;
}

static const char *recommendation(double score) {
    if (!isfinite(score)) return "UNKNOWN_INPUT (do not automate)";
    if (score >= 0.85) return "ALERT_POLICY_GATE (administrator review may be required)";
    if (score >= 0.65) return "RECOMMEND_PAUSING_CHECKPOINTED_LOW_PRIORITY_WORK";
    if (score >= 0.40) return "RECOMMEND_LIMITING_NEW_BACKGROUND_WORK";
    return "OBSERVE_ONLY";
}

int main(void) {
    TinyMLModel model;
    const SystemMetrics synthetic_train_x[] = {
        {0.25, 0.02, 0.10, 0.00},
        {0.55, 0.15, 0.35, 0.10},
        {0.82, 0.45, 0.70, 0.40},
        {0.94, 0.80, 0.90, 0.75},
    };
    const double synthetic_train_y[] = {0.0, 0.0, 1.0, 1.0};
    const SystemMetrics synthetic_samples[] = {
        {0.30, 0.05, 0.20, 0.00},
        {0.62, 0.28, 0.45, 0.20},
        {0.80, 0.50, 0.60, 0.45},
        {0.95, 0.85, 0.90, 0.80},
    };

    model_init(&model);

    /* Smoke-test the update path with synthetic rows only. */
    for (int epoch = 0; epoch < 50; ++epoch) {
        for (size_t i = 0; i < sizeof(synthetic_train_y) / sizeof(synthetic_train_y[0]); ++i) {
            model_update(&model, &synthetic_train_x[i], synthetic_train_y[i]);
        }
    }

    printf("=== Alphex Tiny Resource-Risk Governor ===\n");
    printf("Model status       : SYNTHETIC SMOKE TEST — NOT REAL-WORLD TRAINING\n");
    printf("Model state size   : %zu bytes\n", sizeof(TinyMLModel));
    printf("Output meaning     : uncalibrated demo score, not a probability\n");
    printf("Authority          : advisory only; OS policy gate retains control\n\n");

    for (size_t i = 0; i < sizeof(synthetic_samples) / sizeof(synthetic_samples[0]); ++i) {
        double score = model_score(&model, &synthetic_samples[i]);
        printf("Sample %zu | RAM=%.2f PSI=%.2f CPU=%.2f SWAP=%.2f -> score=%.3f | %s\n",
               i + 1,
               synthetic_samples[i].ram_used,
               synthetic_samples[i].psi_mem,
               synthetic_samples[i].cpu_load,
               synthetic_samples[i].swap_used,
               score,
               recommendation(score));
    }

    return 0;
}
