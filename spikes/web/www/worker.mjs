/* Module Worker: Pyodide loads SpecKit and spike_engine.py here. */
import { loadPyodide } from "./pyodide/pyodide.mjs";

const INDEX_URL = new URL("./pyodide/", import.meta.url).href;
const WHEEL_URL = new URL("./speckit-1.1.0-py3-none-any.whl", import.meta.url).href;
const ENGINE_URL = new URL("./spike_engine.py", import.meta.url).href;
const WHEEL_SHA = "49aa83a0a29228cf58baed403f34a57fb25227e957bd6eba22b89949f754201d";

let pyodide = null;

function heapBytes() {
  if (!pyodide) return null;
  const heap =
    pyodide._module?.HEAPU8?.buffer ||
    pyodide.HEAPU8?.buffer ||
    pyodide._api?.wasmMemory?.buffer;
  return heap ? heap.byteLength : null;
}

async function sha256Hex(buffer) {
  const hash = await crypto.subtle.digest("SHA-256", buffer);
  return [...new Uint8Array(hash)]
    .map((byte) => byte.toString(16).padStart(2, "0"))
    .join("");
}

function post(message, transfer) {
  self.postMessage(message, transfer || []);
}

function describeEngine() {
  return JSON.parse(
    pyodide.runPython(`json.dumps(spike_engine.describe(${JSON.stringify(WHEEL_SHA)}))`)
  );
}

function ndarrayToFloat64(pyArray) {
  const view = pyArray.getBuffer("f64");
  const copy = new Float64Array(view.data.length);
  copy.set(view.data);
  view.release();
  pyArray.destroy();
  return copy;
}

function arraysFromPy(pyDict) {
  const names = pyDict.keys();
  const arrays = {};
  const transfer = [];
  for (const name of names) {
    const values = ndarrayToFloat64(pyDict.get(name));
    arrays[name] = values;
    transfer.push(values.buffer);
  }
  pyDict.destroy();
  names.destroy?.();
  return { arrays, transfer };
}

function clearRequestGlobals() {
  try {
    pyodide.runPython(`
for _name in ("samples", "arrays", "samples_js", "request", "digest", "plan"):
    if _name in globals():
        del globals()[_name]
`);
  } catch (_err) {
    /* the interpreter may already be gone */
  }
  try {
    pyodide.globals.delete("samples_js");
  } catch (_err) {
    /* already deleted */
  }
  try {
    pyodide.globals.delete("request_json");
  } catch (_err) {
    /* already deleted */
  }
}

async function boot() {
  const t0 = performance.now();
  pyodide = await loadPyodide({
    indexURL: INDEX_URL,
    packageBaseUrl: INDEX_URL,
  });
  await pyodide.loadPackage(["numpy", "scipy", "micropip"]);

  const wheelResp = await fetch(WHEEL_URL);
  if (!wheelResp.ok) {
    throw new Error(`wheel fetch failed: ${wheelResp.status}`);
  }
  const wheelBuf = await wheelResp.arrayBuffer();
  const wheelHash = await sha256Hex(wheelBuf);
  if (wheelHash !== WHEEL_SHA) {
    throw new Error(`wheel SHA-256 is ${wheelHash}, expected ${WHEEL_SHA}`);
  }
  pyodide.FS.writeFile("/tmp/speckit-1.1.0-py3-none-any.whl", new Uint8Array(wheelBuf));
  await pyodide.runPythonAsync(`
import micropip
await micropip.install("emfs:/tmp/speckit-1.1.0-py3-none-any.whl", deps=False)
`);

  const engineSrc = await (await fetch(ENGINE_URL)).text();
  pyodide.FS.writeFile("/tmp/spike_engine.py", engineSrc);
  pyodide.runPython(`
import json
import sys
import numpy as np
sys.path.insert(0, "/tmp")
import spike_engine

def try_import_speckit():
    try:
        import speckit
        return json.dumps({"ok": True})
    except Exception as error:
        return json.dumps({"ok": False, "error": f"{type(error).__name__}: {error}"})
`);

  let parsed = JSON.parse(pyodide.runPython("try_import_speckit()"));
  if (!parsed.ok) {
    await pyodide.loadPackage(["matplotlib"]);
    parsed = JSON.parse(pyodide.runPython("try_import_speckit()"));
  }
  if (!parsed.ok) {
    throw new Error(`speckit import failed: ${parsed.error}`);
  }

  const engine = describeEngine();
  post({
    type: "ready",
    engine,
    heap_bytes: heapBytes(),
    boot_ms: performance.now() - t0,
    pyodide_version: pyodide.version,
  });
}

function samplesFromMessage(msg) {
  const samples = msg.samples;
  if (!(samples instanceof Float64Array)) {
    throw new Error("samples must be a Float64Array");
  }
  return samples;
}

function replyBase(msg, engine) {
  return {
    type: "reply",
    id: msg.id,
    schema: msg.schema,
    revision: msg.revision,
    destination: msg.destination,
    kind: msg.kind,
    backend: engine.backend,
    engine,
    heap_bytes: heapBytes(),
  };
}

self.onmessage = async (event) => {
  const msg = event.data || {};
  try {
    if (msg.cmd === "boot") {
      await boot();
      return;
    }
    if (!pyodide) {
      throw new Error("worker is not ready");
    }
    if (msg.cmd === "heap") {
      post({ type: "heap", id: msg.id, heap_bytes: heapBytes() });
      return;
    }
    if (msg.cmd === "describe") {
      const engine = describeEngine();
      post(replyBase(msg, engine));
      return;
    }

    const samples = samplesFromMessage(msg);
    pyodide.globals.set("samples_js", samples);
    pyodide.globals.set("request_json", JSON.stringify(msg.request));
    pyodide.runPython("samples = np.asarray(samples_js.to_py(), dtype=np.float64)");
    pyodide.runPython("request = json.loads(request_json)");
    const engine = describeEngine();

    if (msg.cmd === "plan") {
      const digest = pyodide.runPython("spike_engine.plan_digest(samples, request)");
      const planJson = pyodide.runPython(
        'json.dumps({"L": [int(v) for v in spike_engine._analyzer(samples, request).spectral_plan().L]})'
      );
      const plan = JSON.parse(planJson);
      clearRequestGlobals();
      post({
        ...replyBase(msg, engine),
        plan_digest: digest,
        plan_L: plan.L,
      });
      return;
    }

    if (msg.cmd === "compute") {
      pyodide.runPython("digest, arrays = spike_engine.compute(samples, request)");
      const digest = pyodide.runPython("digest");
      const planL = JSON.parse(
        pyodide.runPython(
          "json.dumps([int(v) for v in spike_engine._analyzer(samples, request).spectral_plan().L])"
        )
      );
      const pyArrays = pyodide.runPython("arrays");
      const converted = arraysFromPy(pyArrays);
      clearRequestGlobals();
      post(
        {
          ...replyBase(msg, engine),
          plan_digest: digest,
          plan_L: planL,
          arrays: converted.arrays,
        },
        converted.transfer
      );
      return;
    }

    if (msg.cmd === "single_bin") {
      const pyArrays = pyodide.runPython("spike_engine.single_bin(samples, request)");
      const converted = arraysFromPy(pyArrays);
      clearRequestGlobals();
      post(
        {
          ...replyBase(msg, engine),
          arrays: converted.arrays,
        },
        converted.transfer
      );
      return;
    }

    throw new Error(`unknown cmd ${msg.cmd}`);
  } catch (err) {
    clearRequestGlobals();
    post({
      type: "error",
      id: msg.id,
      error: String(err),
      heap_bytes: heapBytes(),
    });
  }
};
