/* Host process for the macOS packaging prototype.

The host lives in SpecKitSpike.app, talks to the bundled XPC engine, and
writes JSON plus float64 arrays. It does not estimate a spectrum.
*/

#include <errno.h>
#include <libgen.h>
#include <mach-o/dyld.h>
#include <stdbool.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/mman.h>
#include <sys/stat.h>
#include <time.h>
#include <unistd.h>
#include <xpc/xpc.h>

static const char *kService = "org.speckit.spike.engine";
static const char *kWheelDefault =
    "c01b6d41f127c5d953419dd6075bcd0a79fa6789168c26df1db0cf7f1dc0d42a";

static void usage(void) {
    fprintf(
        stderr,
        "usage: SpecKitSpike describe|compute|single-bin|plan|read-file|pid\n"
        "  --samples PATH     raw little-endian float64 samples\n"
        "  --out DIR          write header.json and arrays\n"
        "  --frequency HZ     single-bin frequency\n"
        "  --segment L        single-bin segment length\n"
        "  --wheel SHA256     SpecKit wheel hash recorded by the engine\n"
        "  --repeat N         send the request N times to one engine process\n"
        "  --clients N        first send the request from N connections at once\n"
        "  --pause SECONDS    wait between repeated requests\n"
    );
}

static size_t page_round(size_t n) {
    size_t page = (size_t)sysconf(_SC_PAGESIZE);
    return (n + page - 1) & ~(page - 1);
}

static xpc_connection_t connect_engine(void) {
    xpc_connection_t conn = xpc_connection_create(kService, NULL);
    xpc_connection_set_event_handler(conn, ^(xpc_object_t event) {
        if (xpc_get_type(event) == XPC_TYPE_ERROR) {
            const char *desc = xpc_dictionary_get_string(event, XPC_ERROR_KEY_DESCRIPTION);
            fprintf(stderr, "host: XPC error: %s\n", desc ? desc : "unknown");
        }
    });
    xpc_connection_resume(conn);
    return conn;
}

static int write_file(const char *path, const void *data, size_t n) {
    FILE *f = fopen(path, "wb");
    if (!f) {
        perror(path);
        return -1;
    }
    if (n && fwrite(data, 1, n, f) != n) {
        fclose(f);
        return -1;
    }
    fclose(f);
    return 0;
}

static int mkdir_p(const char *path) {
    char tmp[4096];
    snprintf(tmp, sizeof(tmp), "%s", path);
    for (char *p = tmp + 1; *p; p++) {
        if (*p == '/') {
            *p = 0;
            mkdir(tmp, 0755);
            *p = '/';
        }
    }
    return mkdir(tmp, 0755) == 0 || errno == EEXIST ? 0 : -1;
}

int main(int argc, char **argv) {
    if (argc < 2) {
        usage();
        return 2;
    }
    const char *op = argv[1];
    const char *samples_path = NULL;
    const char *out_dir = NULL;
    const char *wheel = kWheelDefault;
    double frequency = 0.0;
    long segment = 0;
    long repeat = 1;
    long pause = 0;
    long clients = 0;
    for (int i = 2; i < argc; i++) {
        if (strcmp(argv[i], "--samples") == 0 && i + 1 < argc) {
            samples_path = argv[++i];
        } else if (strcmp(argv[i], "--out") == 0 && i + 1 < argc) {
            out_dir = argv[++i];
        } else if (strcmp(argv[i], "--frequency") == 0 && i + 1 < argc) {
            frequency = atof(argv[++i]);
        } else if (strcmp(argv[i], "--segment") == 0 && i + 1 < argc) {
            segment = atol(argv[++i]);
        } else if (strcmp(argv[i], "--repeat") == 0 && i + 1 < argc) {
            repeat = atol(argv[++i]);
        } else if (strcmp(argv[i], "--clients") == 0 && i + 1 < argc) {
            clients = atol(argv[++i]);
        } else if (strcmp(argv[i], "--pause") == 0 && i + 1 < argc) {
            pause = atol(argv[++i]);
        } else if (strcmp(argv[i], "--wheel") == 0 && i + 1 < argc) {
            wheel = argv[++i];
        } else {
            usage();
            return 2;
        }
    }

    const char *engine_op = op;
    if (strcmp(op, "pid") == 0) {
        engine_op = "describe";
    } else if (strcmp(op, "single-bin") == 0) {
        engine_op = "single_bin";
    } else if (strcmp(op, "read-file") == 0) {
        engine_op = "read_file";
    }

    double *mapped = MAP_FAILED;
    size_t maplen = 0;
    uint64_t nsamples = 0;
    xpc_object_t shm = NULL;
    int need_samples = strcmp(engine_op, "describe") != 0 && strcmp(engine_op, "read_file") != 0;
    if (need_samples) {
        if (!samples_path) {
            fprintf(stderr, "host: --samples is required\n");
            return 2;
        }
        FILE *f = fopen(samples_path, "rb");
        if (!f) {
            perror(samples_path);
            return 1;
        }
        if (fseek(f, 0, SEEK_END) != 0) {
            fclose(f);
            return 1;
        }
        long size = ftell(f);
        rewind(f);
        if (size < 0 || size % 8 != 0) {
            fprintf(stderr, "host: sample file is not a whole number of float64 values\n");
            fclose(f);
            return 1;
        }
        nsamples = (uint64_t)size / 8;
        maplen = page_round((size_t)size ? (size_t)size : (size_t)sysconf(_SC_PAGESIZE));
        mapped = mmap(NULL, maplen, PROT_READ | PROT_WRITE, MAP_ANON | MAP_PRIVATE, -1, 0);
        if (mapped == MAP_FAILED) {
            perror("mmap");
            fclose(f);
            return 1;
        }
        if (size && fread(mapped, 1, (size_t)size, f) != (size_t)size) {
            fprintf(stderr, "host: short read of %s\n", samples_path);
            fclose(f);
            return 1;
        }
        fclose(f);
        shm = xpc_shmem_create(mapped, maplen);
        if (!shm) {
            fprintf(stderr, "host: xpc_shmem_create failed\n");
            return 1;
        }
    }

    char request[4096];
    if (strcmp(engine_op, "single_bin") == 0) {
        snprintf(
            request,
            sizeof(request),
            "{\"id\":1,\"schema_version\":0,\"op\":\"single_bin\","
            "\"sample_rate_hz\":20.0,\"start\":0,\"stop\":%llu,"
            "\"gain\":1.0,\"offset\":0.0,\"repairs\":[],"
            "\"settings\":{\"Jdes\":40,\"Kdes\":10,\"win\":\"kaiser\",\"psll\":200,"
            "\"order\":0,\"olap\":0.5,\"scheduler\":\"vectorized_ltf\"},"
            "\"uncertainty\":{\"kind\":\"analytic\",\"sigma\":1},"
            "\"frequency_hz\":%.17g,\"segment_length\":%ld}",
            (unsigned long long)nsamples,
            frequency,
            segment
        );
    } else if (strcmp(engine_op, "read_file") == 0) {
        if (!samples_path) {
            fprintf(stderr, "host: --samples is required\n");
            return 2;
        }
        snprintf(
            request,
            sizeof(request),
            "{\"id\":1,\"schema_version\":0,\"op\":\"read_file\",\"samples_path\":\"%s\"}",
            samples_path
        );
    } else {
        snprintf(
            request,
            sizeof(request),
            "{\"id\":1,\"schema_version\":0,\"op\":\"%s\","
            "\"sample_rate_hz\":20.0,\"start\":0,\"stop\":%llu,"
            "\"gain\":1.0,\"offset\":0.0,\"repairs\":[],"
            "\"settings\":{\"Jdes\":40,\"Kdes\":10,\"win\":\"kaiser\",\"psll\":200,"
            "\"order\":0,\"olap\":0.5,\"scheduler\":\"vectorized_ltf\"},"
            "\"uncertainty\":{\"kind\":\"analytic\",\"sigma\":1}}",
            engine_op,
            (unsigned long long)(need_samples ? nsamples : 8000)
        );
    }

    xpc_connection_t conn = connect_engine();
    xpc_object_t msg = xpc_dictionary_create(NULL, NULL, 0);
    xpc_dictionary_set_string(msg, "request", request);
    xpc_dictionary_set_string(msg, "wheel_sha256", wheel);
    if (shm) {
        xpc_dictionary_set_uint64(msg, "nsamples", nsamples);
        xpc_dictionary_set_value(msg, "samples", shm);
    }

    /* Two rounds: the first starts Python, the second finds it running. */
    for (int round = 1; clients > 0 && round <= 2; round++) {
        __block long answered = 0;
        dispatch_group_t group = dispatch_group_create();
        dispatch_queue_t queue = dispatch_queue_create("replies", NULL);
        for (long i = 0; i < clients; i++) {
            dispatch_group_enter(group);
            xpc_connection_send_message_with_reply(
                connect_engine(), msg, queue, ^(xpc_object_t answer) {
                    if (xpc_get_type(answer) == XPC_TYPE_DICTIONARY &&
                        xpc_dictionary_get_string(answer, "header")) {
                        answered++;
                    }
                    dispatch_group_leave(group);
                });
        }
        dispatch_time_t limit = dispatch_time(DISPATCH_TIME_NOW, 60 * NSEC_PER_SEC);
        long timed_out = dispatch_group_wait(group, limit);
        fprintf(stderr, "round %d: %ld of %ld clients answered\n", round, answered, clients);
        if (timed_out || answered != clients) {
            return 1;
        }
    }

    xpc_object_t reply = NULL;
    for (long i = 0; i < repeat || i == 0; i++) {
        if (reply) {
            xpc_release(reply);
            sleep((unsigned int)pause);
        }
        uint64_t start = clock_gettime_nsec_np(CLOCK_UPTIME_RAW);
        reply = xpc_connection_send_message_with_reply_sync(conn, msg);
        uint64_t stop = clock_gettime_nsec_np(CLOCK_UPTIME_RAW);
        fprintf(stderr, "request %ld: %.4f s\n", i + 1, (double)(stop - start) / 1e9);
        if (xpc_get_type(reply) == XPC_TYPE_ERROR) {
            break;
        }
    }
    if (xpc_get_type(reply) == XPC_TYPE_ERROR) {
        const char *desc = xpc_dictionary_get_string(reply, XPC_ERROR_KEY_DESCRIPTION);
        fprintf(stderr, "host: engine reply error: %s\n", desc ? desc : "unknown");
        return 1;
    }
    const char *engine_error = xpc_dictionary_get_string(reply, "error");
    if (engine_error) {
        fprintf(stderr, "host: %s\n", engine_error);
        return 1;
    }
    const char *header_view = xpc_dictionary_get_string(reply, "header");
    if (!header_view) {
        fprintf(stderr, "host: reply has no header\n");
        return 1;
    }
    char *header = strdup(header_view);
    if (!header) {
        fprintf(stderr, "host: out of memory\n");
        return 1;
    }
    fputs(header, stdout);
    fputc('\n', stdout);

    if (out_dir) {
        if (mkdir_p(out_dir) != 0) {
            perror(out_dir);
            return 1;
        }
        char path[4096];
        snprintf(path, sizeof(path), "%s/header.json", out_dir);
        if (write_file(path, header, strlen(header)) != 0) {
            return 1;
        }
        xpc_object_t arrays = xpc_dictionary_get_value(reply, "arrays");
        size_t count = arrays ? xpc_array_get_count(arrays) : 0;
        for (size_t i = 0; i < count; i++) {
            size_t nbytes = 0;
            const void *bytes = xpc_array_get_data(arrays, i, &nbytes);
            snprintf(path, sizeof(path), "%s/array-%zu.f64", out_dir, i);
            if (write_file(path, bytes, nbytes) != 0) {
                return 1;
            }
        }
    }

    if (strcmp(op, "pid") == 0) {
        /* The header already contains pid; print it on a second line for scripts. */
        const char *p = strstr(header, "\"pid\":");
        if (p) {
            fprintf(stderr, "pid %s\n", p + 6);
        }
    }

    xpc_release(reply);
    xpc_release(msg);
    if (shm) {
        xpc_release(shm);
    }
    xpc_release(conn);
    if (mapped != MAP_FAILED) {
        munmap(mapped, maplen);
    }
    int ok = strstr(header, "\"ok\": true") || strstr(header, "\"ok\":true");
    free(header);
    return ok ? 0 : 1;
}
