#ifndef ALPHEX_UPUP_H
#define ALPHEX_UPUP_H

#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

#define UPUP_ABI_VERSION 1U
#define UPUP_PPM_SCALE 1000000U
#define UPUP_HINT_MASK(kind) (UINT64_C(1) << (kind))

typedef enum {
    UPUP_DEVICE_CPU = 1,
    UPUP_DEVICE_GPU = 2,
    UPUP_DEVICE_NPU = 3,
    UPUP_DEVICE_MEMORY = 4,
    UPUP_DEVICE_STORAGE = 5,
    UPUP_DEVICE_NETWORK = 6,
    UPUP_DEVICE_INTERCONNECT = 7
} UpupDeviceKind;

enum {
    UPUP_FIELD_UTILIZATION = UINT64_C(1) << 0,
    UPUP_FIELD_FREQUENCY_KHZ = UINT64_C(1) << 1,
    UPUP_FIELD_TEMPERATURE_MC = UINT64_C(1) << 2,
    UPUP_FIELD_POWER_UW = UINT64_C(1) << 3,
    UPUP_FIELD_MEMORY_USED = UINT64_C(1) << 4,
    UPUP_FIELD_MEMORY_TOTAL = UINT64_C(1) << 5,
    UPUP_FIELD_BANDWIDTH_BPS = UINT64_C(1) << 6,
    UPUP_FIELD_QUEUE_DEPTH = UINT64_C(1) << 7
};

#define UPUP_KNOWN_OBSERVATION_FIELDS \
    (UPUP_FIELD_UTILIZATION | UPUP_FIELD_FREQUENCY_KHZ | \
     UPUP_FIELD_TEMPERATURE_MC | UPUP_FIELD_POWER_UW | \
     UPUP_FIELD_MEMORY_USED | UPUP_FIELD_MEMORY_TOTAL | \
     UPUP_FIELD_BANDWIDTH_BPS | UPUP_FIELD_QUEUE_DEPTH)

typedef struct {
    uint32_t abi_version;
    uint32_t struct_size;
    uint64_t sequence;
    uint64_t monotonic_time_ns;
    uint64_t provider_id;
    uint64_t device_id;
    uint32_t device_kind;
    uint32_t device_index;
    uint64_t valid_fields;
    uint32_t utilization_ppm;
    int32_t temperature_millicelsius;
    uint64_t frequency_khz;
    uint64_t power_microwatts;
    uint64_t memory_used_bytes;
    uint64_t memory_total_bytes;
    uint64_t bandwidth_bytes_per_second;
    uint64_t queue_depth;
} UpupObservation;

typedef enum {
    UPUP_HINT_OBSERVE_ONLY = 1,
    UPUP_HINT_PREFER_DEVICE = 2,
    UPUP_HINT_SEGMENT_BYTES = 3,
    UPUP_HINT_CPU_BUDGET_MILLICORES = 4,
    UPUP_HINT_MEMORY_BUDGET_BYTES = 5,
    UPUP_HINT_CHECKPOINT_INTERVAL_NS = 6
} UpupHintKind;

typedef struct {
    uint32_t abi_version;
    uint32_t struct_size;
    uint64_t allowed_hint_mask;
    uint64_t max_hint_ttl_ns;
    uint64_t max_segment_bytes;
    uint64_t max_memory_budget_bytes;
    uint64_t max_checkpoint_interval_ns;
    uint32_t max_cpu_millicores;
    uint32_t reserved;
} UpupPolicy;

typedef struct {
    uint32_t abi_version;
    uint32_t struct_size;
    uint64_t sequence;
    uint64_t workload_id;
    uint64_t model_id;
    uint64_t observation_sequence;
    uint64_t issued_at_ns;
    uint64_t expires_at_ns;
    uint64_t value;
    uint32_t kind;
    uint32_t target_device_kind;
    uint32_t confidence_ppm;
    uint32_t reserved;
} UpupHint;

/* Validates read-only telemetry before it enters the UPUP observation stream. */
int upup_validate_observation(const UpupObservation *observation);

/*
 * Validates an advisory hint against a policy snapshot. This is not an
 * authorization grant or a scheduler action. This is a stateless shape/quota
 * check only: the receiver must additionally reject replayed hint sequences,
 * verify the referenced observation/model provenance, and re-check current
 * kernel policy immediately before any effect is applied.
*/
int upup_validate_hint(const UpupHint *hnt,
                      const UpupPolicy *policy,
                      uint64_t now_ns);

#ifdef __cplusplus
}
#endif

#endif
