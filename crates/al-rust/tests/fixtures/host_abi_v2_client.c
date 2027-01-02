#include "agentlang-abi-v2.h"

#include <stdint.h>
#include <stdio.h>
#include <string.h>

struct host_state {
    unsigned calls;
    unsigned releases;
    int invalid_call;
};

static int32_t invoke_host(
    void *user_data,
    const uint8_t *operation_ptr,
    size_t operation_len,
    const uint8_t *request_ptr,
    size_t request_len,
    const uint8_t **response_ptr,
    size_t *response_len
) {
    struct host_state *state = user_data;
    const char *operation = state->calls == 0 ? "order::inspect" : "order::mark";
    const char *request = "{\"args\":[]}";
    const char *response = "\"before\"";
    if (state->calls > 1) {
        state->invalid_call = 1;
        return AGENTLANG_HOST_CALLBACK_UNAVAILABLE;
    }
    if (state->calls == 1) {
        response = "null";
    }
    if (operation_len != strlen(operation)
        || memcmp(operation_ptr, operation, operation_len) != 0
        || request_len != strlen(request)
        || memcmp(request_ptr, request, request_len) != 0) {
        state->invalid_call = 1;
        return AGENTLANG_HOST_CALLBACK_UNAVAILABLE;
    }
    state->calls += 1;
    *response_ptr = (const uint8_t *)response;
    *response_len = strlen(response);
    return AGENTLANG_HOST_CALLBACK_OK;
}

static void release_host_response(
    void *user_data,
    const uint8_t *response_ptr,
    size_t response_len
) {
    struct host_state *state = user_data;
    if (response_ptr == NULL || response_len == 0) {
        state->invalid_call = 1;
    }
    state->releases += 1;
}

int main(void) {
    static const uint8_t input[] = "{\"args\":[]}";
    static const uint8_t expected_output[] = "\"before\"";
    struct host_state state = {0};
    agentlang_host_api_v2 api = {
        .abi_version = 2,
        .struct_size = sizeof(agentlang_host_api_v2),
        .user_data = &state,
        .invoke = invoke_host,
        .release = release_host_response,
    };
    uint8_t output[64] = {0};
    size_t output_len = 0;
    int32_t status = agentlang_entrypoint_v2(
        &api, input, sizeof(input) - 1, output, sizeof(output), &output_len);

    if (status != AGENTLANG_ABI_V2_OK || state.invalid_call
        || state.calls != 2 || state.releases != 2
        || output_len != sizeof(expected_output) - 1
        || memcmp(output, expected_output, output_len) != 0) {
        fprintf(stderr,
            "ABI v2 mismatch: status=%d calls=%u releases=%u invalid=%d len=%zu\n",
            status, state.calls, state.releases, state.invalid_call, output_len);
        return 1;
    }
    api.struct_size -= 1;
    output_len = SIZE_MAX;
    status = agentlang_entrypoint_v2(
        &api, input, sizeof(input) - 1, output, sizeof(output), &output_len);
    if (status != AGENTLANG_ABI_V2_HOST_UNAVAILABLE || output_len != 0
        || state.calls != 2 || state.releases != 2) {
        fprintf(stderr,
            "invalid host table was not rejected: status=%d calls=%u releases=%u len=%zu\n",
            status, state.calls, state.releases, output_len);
        return 2;
    }
    return 0;
}
