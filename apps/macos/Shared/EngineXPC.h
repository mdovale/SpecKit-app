#ifndef SPECKIT_ENGINE_XPC_H
#define SPECKIT_ENGINE_XPC_H

#include <stddef.h>
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

typedef struct SpeckitEngine SpeckitEngine;

typedef struct {
    char *header_json;
    uint8_t *arrays;
    size_t arrays_len;
    char *error;
} SpeckitEngineReply;

SpeckitEngine *speckit_engine_connect(void);
void speckit_engine_close(SpeckitEngine *engine);
int speckit_engine_pid_hint(SpeckitEngine *engine);

/* Send one request. samples may be NULL when nsamples is 0.
 * Returns 0 on a dictionary reply, 1 when the engine process died or
 * the connection failed. The caller frees the reply with
 * speckit_engine_reply_free. */
int speckit_engine_call(
    SpeckitEngine *engine,
    const char *request_json,
    const uint8_t *samples,
    uint64_t nsamples,
    const char *wheel_sha256,
    SpeckitEngineReply *reply
);

void speckit_engine_reply_free(SpeckitEngineReply reply);

#ifdef __cplusplus
}
#endif

#endif
