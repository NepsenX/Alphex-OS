#include "upup.h"
#include <stdio.h>
#include <string.h>

static int fail(const char *message) {
    fprintf(stderr, "UPUP TEST FAILED: %s\n", message);
    return 1;
}

int main(void) {
    UpupObservation observation = {0};
    UpupPolicy policy = {0};
    UpupHint hint = {0};

    observation.abi_version = UPUP_ABI_VERSION;
    observation.struct_size = (uint32_t)sizeof(observation);
    observation.sequence = 1;
    observation.monotonic_time_ns = 100;
    observation.provider_id = 7;
    observation.device_id = 11;
    observation.device_kind = UPUP_DEVICE_CPU;
    observation.valid_fields = UPUP_FIELD_UTILIZATION | UPUP_FIELD_FREQUENCY_KHZ;
    observation.utilization_ppm = 650000;
    observation.frequency_khz = 3200000;
    if (upup_validate_observation(&observation) != 0) return fail("valid observation rejected");

    observation.provider_id = 0;
    if (upup_validate_observation(&observation) == 0) return fail("missing provider accepted");
    observation.provider_id = 7;
    observation.utilization_ppm = UPUP_PPM_SCALE + 1U;
    if (upup_validate_observation(&observation) == 0) return fail("invalid utilization accepted");

    policy.abi_version = UPUP_ABI_VERSION;
    policy.struct_size = (uint32_t)sizeof(policy);
    policy.allowed_hint_mask = UPUP_HINT_MASK(UPUP_HINT_SEGMENT_BYTES);
    policy.max_hint_ttl_ns = 5000;
    policy.max_segment_bytes = 1024U * 1024U;

    hint.abi_version = UPUP_ABI_VERSION;
    hint.struct_size = (uint32_t)sizeof(hint);
    hint.sequence = 1;
    hint.workload_id = 42;
    hint.model_id = 3;
    hint.observation_sequence = 1;
    hint.issued_at_ns = 1000;
    hint.expires_at_ns = 3000;
    hint.value = 512U * 1024U;
    hint.kind = UPUP_HINT_SEGMENT_BYTES;
    hint.confidence_ppm = 850000;
    if (upup_validate_hint(&hint, &policy, 1500) != 0) return fail("valid hint rejected");
    hint.value = 2U * 1024U * 1024U;
    if (upup_validate_hint(&hint, &policy, 1500) == 0) return fail("over-budget hint accepted");
    hint.value = 512U * 1024U;
    hint.expires_at_ns = 1001;
    if (upup_validate_hint(&hint, &policy, 1500) == 0) return fail("expired hint accepted");

    puts("ALPHEX_UPUP_CONTRACT_TEST=PASS");
    return 0;
}
