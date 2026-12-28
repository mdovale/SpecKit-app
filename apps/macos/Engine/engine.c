/* XPC engine: embed the bundled CPython and answer host requests.

The host sends JSON and an optional shared-memory sample array. SpecKit
runs inside this process. The service writes no bytecode into the bundle.
Cache folders are set before Python starts.
*/

#define PY_SSIZE_T_CLEAN
#include <Python.h>

#include <dispatch/dispatch.h>
#include <mach-o/dyld.h>
#include <pwd.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/mman.h>
#include <sys/stat.h>
#include <unistd.h>
#include <xpc/xpc.h>

static char g_resources[4096];
static char g_python_home[4096];
static char g_cache_dir[4096];
static char g_mpl_dir[4096];
static int g_python_ready = 0;
/* One request at a time. SpecKit selects Numba's workqueue threading layer,
   which aborts the process when two threads calculate at once. */
static dispatch_queue_t g_requests;

static void die(const char *message) {
    fprintf(stderr, "engine: %s\n", message);
    exit(1);
}

static void mkdir_p(const char *path) {
    char tmp[4096];
    snprintf(tmp, sizeof(tmp), "%s", path);
    for (char *p = tmp + 1; *p; p++) {
        if (*p == '/') {
            *p = 0;
            mkdir(tmp, 0755);
            *p = '/';
        }
    }
    mkdir(tmp, 0755);
}

static void resolve_paths(void) {
    char exe[4096];
    uint32_t n = sizeof(exe);
    if (_NSGetExecutablePath(exe, &n) != 0) {
        die("executable path is too long");
    }
    char *slash = strrchr(exe, '/');
    if (!slash) {
        die("executable path has no directory");
    }
    *slash = 0; /* MacOS */
    slash = strrchr(exe, '/');
    if (!slash) {
        die("could not find Contents");
    }
    *slash = 0; /* Contents */
    snprintf(g_resources, sizeof(g_resources), "%s/Resources", exe);
    snprintf(g_python_home, sizeof(g_python_home), "%s/python", g_resources);

    const char *numba = getenv("NUMBA_CACHE_DIR");
    const char *mpl = getenv("MPLCONFIGDIR");
    if (numba && numba[0] && mpl && mpl[0]) {
        snprintf(g_cache_dir, sizeof(g_cache_dir), "%s", numba);
        snprintf(g_mpl_dir, sizeof(g_mpl_dir), "%s", mpl);
    } else {
        const char *home = getenv("HOME");
        if (!home || !home[0]) {
            struct passwd *pw = getpwuid(getuid());
            home = (pw && pw->pw_dir) ? pw->pw_dir : NULL;
        }
        if (!home) {
            die("cannot resolve a home directory for the engine cache");
        }
        snprintf(
            g_cache_dir,
            sizeof(g_cache_dir),
            "%s/Library/Caches/org.speckit.macos/numba",
            home
        );
        snprintf(
            g_mpl_dir,
            sizeof(g_mpl_dir),
            "%s/Library/Caches/org.speckit.macos/matplotlib",
            home
        );
    }
    mkdir_p(g_cache_dir);
    mkdir_p(g_mpl_dir);
}

static int init_python(void) {
    resolve_paths();
    setenv("PYTHONHOME", g_python_home, 1);
    setenv("PYTHONDONTWRITEBYTECODE", "1", 1);
    setenv("PYTHONNOUSERSITE", "1", 1);
    setenv("NUMBA_CACHE_DIR", g_cache_dir, 1);
    setenv("MPLCONFIGDIR", g_mpl_dir, 1);
    setenv("NUMBA_NUM_THREADS", "1", 1);

    PyStatus status;
    PyConfig config;
    PyConfig_InitPythonConfig(&config);
    config.site_import = 1;
    config.write_bytecode = 0;
    config.user_site_directory = 0;
    status = PyConfig_SetBytesString(&config, &config.home, g_python_home);
    if (PyStatus_Exception(status)) {
        PyConfig_Clear(&config);
        fprintf(stderr, "engine: PyConfig home failed\n");
        return -1;
    }
    status = PyConfig_SetBytesString(&config, &config.program_name, "SpecKitEngine");
    if (PyStatus_Exception(status)) {
        PyConfig_Clear(&config);
        fprintf(stderr, "engine: PyConfig program_name failed\n");
        return -1;
    }
    status = Py_InitializeFromConfig(&config);
    PyConfig_Clear(&config);
    if (PyStatus_Exception(status)) {
        fprintf(stderr, "engine: Py_InitializeFromConfig failed\n");
        return -1;
    }

    PyObject *path = PySys_GetObject("path");
    PyObject *resources = PyUnicode_FromString(g_resources);
    if (!path || !resources || PyList_Insert(path, 0, resources) != 0) {
        Py_XDECREF(resources);
        fprintf(stderr, "engine: could not prepend Resources to sys.path\n");
        return -1;
    }
    Py_DECREF(resources);
    return 0;
}

static int start_python(void) {
    static dispatch_once_t once;
    dispatch_once(&once, ^{
        if (init_python() == 0) {
            PyEval_SaveThread();
            g_python_ready = 1;
        }
    });
    return g_python_ready ? 0 : -1;
}

static void unmap_samples(void *mapped, size_t maplen) {
    if (mapped) {
        munmap(mapped, maplen);
    }
}

static PyObject *samples_from_event(xpc_object_t event, void **mapped_out, size_t *maplen_out) {
    *mapped_out = NULL;
    *maplen_out = 0;
    xpc_object_t shm = xpc_dictionary_get_value(event, "samples");
    if (!shm || xpc_get_type(shm) != XPC_TYPE_SHMEM) {
        Py_RETURN_NONE;
    }
    void *mapped = NULL;
    size_t maplen = xpc_shmem_map(shm, &mapped);
    uint64_t nsamples = xpc_dictionary_get_uint64(event, "nsamples");
    if (!mapped || nsamples * sizeof(double) > maplen) {
        PyErr_SetString(PyExc_ValueError, "shared sample array is missing or short");
        return NULL;
    }
    /* Map the region read-only for NumPy. The mapping stays until the reply. */
    if (mprotect(mapped, maplen, PROT_READ) != 0) {
        /* Continue with the original mapping if the kernel refuses the change. */
    }
    *mapped_out = mapped;
    *maplen_out = maplen;
    PyObject *view = PyMemoryView_FromMemory(
        (char *)mapped, (Py_ssize_t)(nsamples * sizeof(double)), PyBUF_READ
    );
    if (!view) {
        return NULL;
    }
    PyObject *numpy = PyImport_ImportModule("numpy");
    if (!numpy) {
        Py_DECREF(view);
        return NULL;
    }
    PyObject *frombuffer = PyObject_GetAttrString(numpy, "frombuffer");
    PyObject *dtype = PyUnicode_FromString("<f8");
    PyObject *array = PyObject_CallFunctionObjArgs(frombuffer, view, dtype, NULL);
    Py_DECREF(dtype);
    Py_DECREF(frombuffer);
    Py_DECREF(numpy);
    Py_DECREF(view);
    return array;
}

static void reply_error(xpc_object_t event, const char *message) {
    xpc_object_t reply = xpc_dictionary_create_reply(event);
    if (!reply) {
        return;
    }
    xpc_dictionary_set_string(reply, "error", message);
    xpc_connection_t remote = xpc_dictionary_get_remote_connection(event);
    xpc_connection_send_message(remote, reply);
    xpc_release(reply);
}

static void handle_request(xpc_object_t event) {
    if (start_python() != 0) {
        reply_error(event, "Python failed to start");
        return;
    }
    const char *request_json = xpc_dictionary_get_string(event, "request");
    const char *wheel = xpc_dictionary_get_string(event, "wheel_sha256");
    if (!request_json || !wheel) {
        reply_error(event, "request and wheel_sha256 are required");
        return;
    }

    PyGILState_STATE gil = PyGILState_Ensure();
    void *mapped = NULL;
    size_t maplen = 0;
    PyObject *samples = samples_from_event(event, &mapped, &maplen);
    if (!samples) {
        PyErr_Print();
        PyGILState_Release(gil);
        unmap_samples(mapped, maplen);
        reply_error(event, "could not map the sample array");
        return;
    }

    PyObject *module = PyImport_ImportModule("engine_runtime");
    PyObject *result = NULL;
    if (module) {
        PyObject *handle = PyObject_GetAttrString(module, "handle");
        PyObject *req = PyUnicode_FromString(request_json);
        PyObject *sha = PyUnicode_FromString(wheel);
        if (handle && req && sha) {
            result = PyObject_CallFunctionObjArgs(handle, req, samples, sha, NULL);
        }
        Py_XDECREF(sha);
        Py_XDECREF(req);
        Py_XDECREF(handle);
        Py_DECREF(module);
    }
    Py_DECREF(samples);

    if (!result) {
        PyErr_Print();
        PyGILState_Release(gil);
        unmap_samples(mapped, maplen);
        reply_error(event, "engine_runtime.handle failed");
        return;
    }

    PyObject *header_obj = PyTuple_GetItem(result, 0);
    PyObject *arrays_obj = PyTuple_GetItem(result, 1);
    const char *header = header_obj ? PyUnicode_AsUTF8(header_obj) : NULL;
    if (!header || !arrays_obj || !PyList_Check(arrays_obj)) {
        Py_DECREF(result);
        PyGILState_Release(gil);
        unmap_samples(mapped, maplen);
        reply_error(event, "engine reply had the wrong shape");
        return;
    }

    xpc_object_t reply = xpc_dictionary_create_reply(event);
    if (!reply) {
        Py_DECREF(result);
        PyGILState_Release(gil);
        unmap_samples(mapped, maplen);
        return;
    }
    xpc_dictionary_set_string(reply, "header", header);
    xpc_object_t array_list = xpc_array_create(NULL, 0);
    Py_ssize_t n = PyList_Size(arrays_obj);
    int complete = 1;
    for (Py_ssize_t i = 0; i < n; i++) {
        PyObject *item = PyList_GetItem(arrays_obj, i);
        PyObject *bytes = PyObject_CallMethod(item, "tobytes", NULL);
        if (!bytes) {
            PyErr_Print();
            complete = 0;
            break;
        }
        char *data = NULL;
        Py_ssize_t size = 0;
        if (PyBytes_AsStringAndSize(bytes, &data, &size) == 0) {
            xpc_array_set_data(array_list, XPC_ARRAY_APPEND, data, (size_t)size);
        }
        Py_DECREF(bytes);
    }
    xpc_dictionary_set_value(reply, "arrays", array_list);
    xpc_release(array_list);
    Py_DECREF(result);
    PyGILState_Release(gil);
    unmap_samples(mapped, maplen);
    if (complete) {
        xpc_connection_send_message(xpc_dictionary_get_remote_connection(event), reply);
    } else {
        reply_error(event, "an array could not be copied into the reply");
    }
    xpc_release(reply);
}

static void handle_connection(xpc_connection_t peer) {
    xpc_connection_set_event_handler(peer, ^(xpc_object_t event) {
        xpc_type_t type = xpc_get_type(event);
        if (type == XPC_TYPE_ERROR) {
            return;
        }
        if (type == XPC_TYPE_DICTIONARY) {
            dispatch_sync(g_requests, ^{
                handle_request(event);
            });
        }
    });
    xpc_connection_resume(peer);
}

int main(void) {
    g_requests = dispatch_queue_create("org.speckit.macos.engine.requests", NULL);
    xpc_main(handle_connection);
    return 0;
}
