/*
 * AARI-RDP-02 — deterministic persistence fallback (CPU-only, zero dependencies).
 *
 * Prediction: next CPU = previous CPU (t-1); next memory = previous memory (t-1).
 * This is the fallback selected by AARI-RDP-01 and kept as the reference.
 *
 * Contract:
 *   - Pure function. No allocation, no I/O, no kernel or process control.
 *   - Input is the 9-feature AARI-RDP-01 vector, same order as the Python reference.
 *   - Invalid or out-of-bounds input returns AARI_P_INVALID with cpu=0, mem=0.
 *     The caller must treat that as "no estimate" and use its own safe default.
 *   - Sanity bounds below are a-priori limits, not fitted to any data.
 */
#ifndef AARI_PERSISTENCE_PREDICTOR_H
#define AARI_PERSISTENCE_PREDICTOR_H

#define AARI_P_FEATURES 9

#define AARI_P_OK        0
#define AARI_P_INVALID   1

/* Feature indices (AARI-RDP-01 order). */
#define AARI_P_IDX_CPU_T2   0
#define AARI_P_IDX_CPU_T1   1
#define AARI_P_IDX_MEM_T2   2
#define AARI_P_IDX_MEM_T1   3
#define AARI_P_IDX_DUR_T2   6
#define AARI_P_IDX_DUR_T1   7
#define AARI_P_IDX_RATE_T1  8

/* A-priori sanity bounds (not tuned on data). */
#define AARI_P_CPU_MAX      16.0      /* core-seconds per second */
#define AARI_P_MEM_MAX      1.0e12    /* canonical pages */
#define AARI_P_DUR_MAX      420.0     /* seconds */
#define AARI_P_RATE_MAX     300.0     /* seconds */

typedef struct {
    double cpu;
    double mem;
} aari_p_estimate;

/* Returns AARI_P_OK or AARI_P_INVALID. Always writes *out. */
int aari_persistence_predict(const double x[AARI_P_FEATURES], aari_p_estimate *out);

#endif
