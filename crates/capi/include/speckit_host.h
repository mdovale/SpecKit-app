/* C interface to the shared SpecKit host, for the macOS and Windows apps.
 *
 * docs/reference/host-contract.md describes the commands and replies.
 * One document may be used from one thread at a time.
 */
#ifndef SPECKIT_HOST_H
#define SPECKIT_HOST_H

#include <stddef.h>
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

typedef struct SpeckitDocument SpeckitDocument;

/* Memory owned by the host. Release it with speckit_buffer_free. */
typedef struct {
    uint8_t *data;
    size_t len;
} SpeckitBuffer;

/* max_decoded_values is 0 for no limit. */
SpeckitDocument *speckit_document_new(uint64_t max_decoded_values);
void speckit_document_free(SpeckitDocument *document);

/* Run one command. `command` is UTF-8 JSON. `payload` may be NULL when
 * payload_len is 0. Both outputs are always set, also on failure.
 * Returns 0 when the reply has "ok": true, 1 when it has "ok": false, and
 * 2 for an invalid pointer or text that is not UTF-8. */
int32_t speckit_document_call(SpeckitDocument *document,
                              const uint8_t *command, size_t command_len,
                              const uint8_t *payload, size_t payload_len,
                              SpeckitBuffer *reply_json,
                              SpeckitBuffer *reply_payload);

void speckit_buffer_free(SpeckitBuffer buffer);

#ifdef __cplusplus
}
#endif

#endif
