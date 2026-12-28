/* Python Worker: Pyodide runs speckit_engine.handle unchanged. */

import { loadPyodide } from "./pyodide/pyodide.mjs";

const INDEX_URL = new URL("./pyodide/", import.meta.url).href;
const WHEEL_NAME = "speckit-1.1.0-py3-none-any.whl";
const WHEEL_URL = new URL(`./${WHEEL_NAME}`, import.meta.url).href;
const ENGINE_URL = new URL("./speckit_engine.py", import.meta.url).href;
const WHEEL_SHA = "c01b6d41f127c5d953419dd6075bcd0a79fa6789168c26df1db0cf7f1dc0d42a";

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

function progress(step, received, total) {
  post({ type: "progress", step, received: received ?? null, total: total ?? null });
}

async function fetchWithProgress(url, step) {
  const response = await fetch(url);
  if (!response.ok) {
    throw new Error(`${step} failed: ${response.status}`);
  }
  const total = Number(response.headers.get("Content-Length")) || null;
  if (!response.body) {
    const buffer = await response.arrayBuffer();
    progress(step, buffer.byteLength, total || buffer.byteLength);
    return buffer;
  }
  const reader = response.body.getReader();
  const chunks = [];
  let received = 0;
  for (;;) {
    const { done, value } = await reader.read();
    if (done) break;
    chunks.push(value);
    received += value.byteLength;
    progress(step, received, total);
  }
  const out = new Uint8Array(received);
  let offset = 0;
  for (const chunk of chunks) {
    out.set(chunk, offset);
    offset += chunk.byteLength;
  }
  return out.buffer;
}

function clearRequestGlobals() {
  if (!pyodide) return;
  try {
    pyodide.runPython(`
for _name in ("samples", "header", "arrays", "request_json", "packed"):
    if _name in globals():
        del globals()[_name]
`);
  } catch (_err) {
    /* the interpreter may already be gone */
  }
  try {
    pyodide.FS.unlink("/tmp/samples.f64");
  } catch (_err) {
    /* the file may already be gone */
  }
}

function packArrays(header, pyArrays) {
  const names = (header.arrays || []).map((item) => item[0]);
  const parts = [];
  let total = 0;
  for (const name of names) {
    const pyArray = pyArrays.get(name);
    const view = pyArray.getBuffer("f64");
    const copy = new Float64Array(view.data.length);
    copy.set(view.data);
    view.release();
    pyArray.destroy();
    parts.push(new Uint8Array(copy.buffer));
    total += copy.byteLength;
  }
  pyArrays.destroy();
  const packed = new Uint8Array(total);
  let offset = 0;
  for (const part of parts) {
    packed.set(part, offset);
    offset += part.byteLength;
  }
  return packed;
}

async function boot() {
  progress("Starting Python");
  pyodide = await loadPyodide({
    indexURL: INDEX_URL,
    packageBaseUrl: INDEX_URL,
  });
  progress("Loading NumPy and SciPy");
  await pyodide.loadPackage(["numpy", "scipy", "micropip"]);

  progress("Checking the SpecKit wheel");
  const wheelBuf = await fetchWithProgress(WHEEL_URL, "Downloading the SpecKit wheel");
  const wheelHash = await sha256Hex(wheelBuf);
  if (wheelHash !== WHEEL_SHA) {
    throw new Error(`wheel SHA-256 is ${wheelHash}, expected ${WHEEL_SHA}`);
  }
  pyodide.FS.writeFile(`/tmp/${WHEEL_NAME}`, new Uint8Array(wheelBuf));
  progress("Installing SpecKit");
  await pyodide.runPythonAsync(`
import micropip
await micropip.install("emfs:/tmp/${WHEEL_NAME}", deps=False)
`);

  const engineSrc = await (await fetch(ENGINE_URL)).text();
  pyodide.FS.writeFile("/tmp/speckit_engine.py", engineSrc);
  pyodide.runPython(`
import json
import sys
import numpy as np
sys.path.insert(0, "/tmp")
import speckit
import speckit_engine
`);

  const described = runHandle({ schema: "speckit-request/1", id: 0, op: "describe" }, null);
  post({
    type: "ready",
    engine: described.header.engine,
    header: described.header,
    heap_bytes: heapBytes(),
    pyodide_version: pyodide.version,
  });
}

function sampleBytes(samples) {
  if (samples instanceof Float64Array) {
    if (samples.byteOffset === 0 && samples.byteLength === samples.buffer.byteLength) {
      return new Uint8Array(samples.buffer);
    }
    return new Uint8Array(samples.buffer.slice(samples.byteOffset, samples.byteOffset + samples.byteLength));
  }
  if (samples instanceof Uint8Array) {
    if (samples.byteOffset === 0 && samples.byteLength === samples.buffer.byteLength) {
      return samples;
    }
    return new Uint8Array(samples.buffer.slice(samples.byteOffset, samples.byteOffset + samples.byteLength));
  }
  throw new Error("samples must be float64 bytes");
}

function runHandle(request, samples) {
  pyodide.globals.set("request_json", JSON.stringify(request));
  if (samples == null) {
    pyodide.runPython("samples = None");
  } else {
    pyodide.FS.writeFile("/tmp/samples.f64", sampleBytes(samples));
    pyodide.runPython("samples = np.fromfile('/tmp/samples.f64', dtype='<f8')");
  }
  pyodide.runPython(`
request = json.loads(request_json)
header, arrays = speckit_engine.handle(request, samples, ${JSON.stringify(WHEEL_SHA)})
`);
  const header = JSON.parse(pyodide.runPython("json.dumps(header, allow_nan=False)"));
  const pyArrays = pyodide.runPython("arrays");
  const packed = packArrays(header, pyArrays);
  clearRequestGlobals();
  return { header, packed };
}

self.onmessage = async (event) => {
  const msg = event.data || {};
  try {
    if (msg.cmd === "boot") {
      await boot();
      return;
    }
    if (!pyodide) {
      throw new Error("the Python worker is not ready");
    }
    if (msg.cmd === "heap") {
      post({ type: "heap", id: msg.id, heap_bytes: heapBytes() });
      return;
    }
    if (msg.cmd === "handle") {
      const samples = msg.samples == null ? null : msg.samples;
      if (samples != null && !(samples instanceof Float64Array) && !(samples instanceof Uint8Array)) {
        throw new Error("samples must be float64 bytes");
      }
      let values = null;
      if (samples instanceof Float64Array) {
        values = samples;
      } else if (samples instanceof Uint8Array) {
        values = new Float64Array(samples.buffer, samples.byteOffset, samples.byteLength / 8);
      }
      const result = runHandle(msg.request, values);
      post(
        {
          type: "reply",
          id: msg.id,
          header: result.header,
          payload: result.packed,
          heap_bytes: heapBytes(),
        },
        [result.packed.buffer]
      );
      return;
    }
    throw new Error(`unknown engine command ${msg.cmd}`);
  } catch (err) {
    clearRequestGlobals();
    post({
      type: "error",
      id: msg.id,
      error: String(err && err.message ? err.message : err),
      heap_bytes: heapBytes(),
    });
  }
};
