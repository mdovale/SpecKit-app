/* Host-side XPC client for the bundled SpecKit engine. */

#include "EngineXPC.h"

#include <stdlib.h>
#include <string.h>
#include <sys/mman.h>
#include <unistd.h>
#include <xpc/xpc.h>

struct SpeckitEngine {
    xpc_connection_t connection;
};

static const char *kService = "org.speckit.macos.engine";

static size_t page_round(size_t n) {
    size_t page = (size_t)sysconf(_SC_PAGESIZE);
    if (n == 0) {
        return page;
    }
    return (n + page - 1) & ~(page - 1);
}

static char *dup_or_null(const char *text) {
    if (!text) {
        return NULL;
    }
    return strdup(text);
}

SpeckitEngine *speckit_engine_connect(void) {
    SpeckitEngine *engine = calloc(1, sizeof(SpeckitEngine));
    if (!engine) {
        return NULL;
    }
    engine->connection = xpc_connection_create(kService, NULL);
    if (!engine->connection) {
        free(engine);
        return NULL;
    }
    xpc_connection_set_event_handler(engine->connection, ^(xpc_object_t event) {
        (void)event;
    });
    xpc_connection_resume(engine->connection);
    return engine;
}

void speckit_engine_close(SpeckitEngine *engine) {
    if (!engine) {
        return;
    }
    if (engine->connection) {
        xpc_connection_cancel(engine->connection);
        xpc_release(engine->connection);
    }
    free(engine);
}

int speckit_engine_pid_hint(SpeckitEngine *engine) {
    (void)engine;
    return 0;
}

int speckit_engine_call(
    SpeckitEngine *engine,
    const char *request_json,
    const uint8_t *samples,
    uint64_t nsamples,
    const char *wheel_sha256,
    SpeckitEngineReply *reply
) {
    memset(reply, 0, sizeof(*reply));
    if (!engine || !engine->connection || !request_json || !wheel_sha256) {
        reply->error = strdup("the engine connection is not open");
        return 1;
    }

    void *mapped = MAP_FAILED;
    size_t maplen = 0;
    xpc_object_t shm = NULL;
    if (samples && nsamples > 0) {
        size_t nbytes = (size_t)nsamples * sizeof(double);
        maplen = page_round(nbytes);
        mapped = mmap(NULL, maplen, PROT_READ | PROT_WRITE, MAP_ANON | MAP_PRIVATE, -1, 0);
        if (mapped == MAP_FAILED) {
            reply->error = strdup("could not allocate shared sample memory");
            return 1;
        }
        memcpy(mapped, samples, nbytes);
        shm = xpc_shmem_create(mapped, maplen);
        if (!shm) {
            munmap(mapped, maplen);
            reply->error = strdup("could not create the shared sample region");
            return 1;
        }
    }

    xpc_object_t msg = xpc_dictionary_create(NULL, NULL, 0);
    xpc_dictionary_set_string(msg, "request", request_json);
    xpc_dictionary_set_string(msg, "wheel_sha256", wheel_sha256);
    if (shm) {
        xpc_dictionary_set_uint64(msg, "nsamples", nsamples);
        xpc_dictionary_set_value(msg, "samples", shm);
    }

    xpc_object_t answer = xpc_connection_send_message_with_reply_sync(engine->connection, msg);
    xpc_release(msg);
    if (shm) {
        xpc_release(shm);
    }
    if (mapped != MAP_FAILED) {
        munmap(mapped, maplen);
    }

    if (!answer || xpc_get_type(answer) == XPC_TYPE_ERROR) {
        const char *desc = answer ? xpc_dictionary_get_string(answer, XPC_ERROR_KEY_DESCRIPTION) : NULL;
        reply->error = dup_or_null(desc ? desc : "the engine process stopped");
        if (answer) {
            xpc_release(answer);
        }
        return 1;
    }

    const char *engine_error = xpc_dictionary_get_string(answer, "error");
    if (engine_error) {
        reply->error = strdup(engine_error);
        xpc_release(answer);
        return 1;
    }
    const char *header = xpc_dictionary_get_string(answer, "header");
    if (!header) {
        reply->error = strdup("the engine reply has no header");
        xpc_release(answer);
        return 1;
    }
    reply->header_json = strdup(header);

    xpc_object_t arrays = xpc_dictionary_get_value(answer, "arrays");
    size_t count = arrays ? xpc_array_get_count(arrays) : 0;
    size_t total = 0;
    for (size_t i = 0; i < count; i++) {
        size_t nbytes = 0;
        (void)xpc_array_get_data(arrays, i, &nbytes);
        total += nbytes;
    }
    if (total > 0) {
        reply->arrays = malloc(total);
        reply->arrays_len = total;
        size_t offset = 0;
        for (size_t i = 0; i < count; i++) {
            size_t nbytes = 0;
            const void *bytes = xpc_array_get_data(arrays, i, &nbytes);
            (void)bytes;
            if (bytes && nbytes) {
                (void)memcpy(reply->arrays + offset, bytes, nbytes);
            }
            offset += nbytes;
        }
    }
    xpc_release(answer);
    return 0;
}

void speckit_engine_reply_free(SpeckitEngineReply reply) {
    free(reply.header_json);
    free(reply.arrays);
    free(reply.error);
}
