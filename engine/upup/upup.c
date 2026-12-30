#include "upup.h"

#include <stddef.h>

static int device_kind_valid(uint32_t kind) {
    return kind >= UPUP_DEVICE_CPU && kind <= UPUP_DEVICE_INTERCONNECT;
}

int upup_validate_observation(const UpupObservation *observation) {
    const uint64_t fields = observation ? observation->valid_fields : 0U;

    if (observation == NULL) return -1;
    if (observation->abi_version != UPUP_ABI_VERSION ||
        observation->struct_size < (uint32_t)sizeof(*observation)) return -2;
    if (observation->sequence == 0U || observation->monotonic_time_ns == 0U ||
        observation->provider_id == 0U || observation->device_id == 0U ||
        !device_kind_valid(observation->device_kind)) return -3;
    if ((fields & ~((uint64_t)UPUP_KNOWN_OBSERVATION_FIELDS)) != 0U) return -4;

    if ((fields & UPUP_FIELD_UTILIZATION) != 0U) {
        if (observation->utilization_ppm > UPUP_PPM_SCALE) return -5;
    } else if (observation->utilization_ppm != 0U) {
        return -6;
    }

    if ((fields & UPUP_FIELD_FREQUENCY_KHZ) != 0U) {
        if (observation->frequency_khz == 0U) return -7;
    } else if (observation->frequency_khz != 0U) {
        return -8;
    }

    if ((fields & UPUP_FIELD_TEMPERATURE_MC) != 0U) {
        if (observation->temperature_millicelsius < -100000 ||
            observation->temperature_millicelsius > 250000) return -9;
    } else if (observation->temperature_millicelsius != 0) {
        return -10;
    }

    if ((fields & UPUP_FIELD_POWER_UW) == 0U && observation->power_microwatts != 0U)
        return -11;

    if (((fields & UPUP_FIELD_MEMORY_USED) != 0U) !=
        ((fields & UPUP_FIELD_MEMORY_TOTAL) != 0U)) return -12;
    if ((fields & UPUP_FIELD_MEMORY_TOTAL) != 0U) {
        if (observation->memory_total_bytes == 0U ||
            observation->memory_used_bytes > observation->memory_total_bytes) return -13;
    } else if (observation->memory_used_bytes != 0U ||
               observation->memory_total_bytes != 0U) {
        return -14;
    }

    if ((fields & UPUP_FIELD_BANDWIDTH_BPS) == 0U &&
        observation->bandwidth_bytes_per_second != 0U) return -15;
    if ((fields & UPUP_FIELD_QUEUE_DEPTH) == 0U && observation->queue_depth != 0U)
        return -16;

    return 0;
}

static int hint_kind_valid(uint32_t kind) {
    return kind >= UPUP_HINT_OBSERVE_ONLY &&
           kind <= UPUP_HINT_CHECKPOINT_INTERVAL_NS;
}

int upup_validate_hint(const UpupHint *hint,
                       const UpupPolicy *policy,
                       uint64_t now_ns) {
    uint64_t ttl;

    if (hint == NULL || policy == NULL) return -1;
    if (hint->abi_version != UPUP_ABI_VERSION ||
        hint->struct_size < (uint32_t)sizeof(*hint) ||
        policy->abi_version != UPUP_ABI_VERSION ||
        policy->struct_size < (uint32_t)sizeof(*policy) ||
        hint->reserved != 0U || policy->reserved != 0U) return -2;
    if (hint->sequence == 0U || hint->workload_id == 0U ||
        hint->model_id == 0U || hint->observation_sequence == 0U ||
        hint->issued_at_ns == 0U || hint->expires_at_ns <= now_ns ||
        hint->issued_at_ns > now_ns || hint->confidence_ppm > UPUP_PPM_SCALE)
        return -3;
    if (!hint_kind_valid(hint->kind)) return -4;
    if ((policy->allowed_hint_mask & UPUP_HINT_MASK(hint->kind)) == 0U)
        return -5;
    if (policy->max_hint_ttl_ns == 0U) return -6;
    ttl = hint->expires_at_ns - hint->issued_at_ns;
    if (ttl > policy->max_hint_ttl_ns) return -7;

    switch (hint->kind) {
        case UPUP_HINT_OBSERVE_ONLY:
            if (hint->value != 0U || hint->target_device_kind != 0U) return -8;
            break;
        case UPUP_HINT_PREFER_DEVICE:
            if (!device_kind_valid(hint->target_device_kind) || hint->value != 0U)
                return -9;
            break;
        case UPUP_HINT_SEGMENT_BYTES:
            if (hint->target_device_kind != 0U || hint->value == 0U ||
                policy->max_segment_bytes == 0U ||
                hint->value > policy->max_segment_bytes) return -10;
            break;
        case UPUP_HINT_CPU_BUDGET_MILLICORES:
            if (hint->target_device_kind != 0U || hint->value == 0U ||
                policy->max_cpu_millicores == 0U ||
                hint->value > policy->max_cpu_millicores) return -11;
            break;
        case UPUP_HINT_MEMORY_BUDGET_BYTES:
            if (hint->target_device_kind != 0U || hint->value == 0U ||
                policy->max_memory_budget_bytes == 0U ||
                hint->value > policy->max_memory_budget_bytes) return -12;
            break;
        case UPUP_HINT_CHECKPOINT_INTERVAL_NS:
            if (hint->target_device_kind != 0U || hint->value == 0U ||
                policy->max_checkpoint_interval_ns == 0U ||
                hint->value > policy->max_checkpoint_interval_ns) return -13;
            break;
        default:
            return -14;
    }

    return 0;
}
