import { Runtime } from "../runtime.js";

const statusEl = document.getElementById("status");
const summaryEl = document.getElementById("summary");
const params = new URLSearchParams(location.search);
const n = Number(params.get("n") || "8388608");
const defaults = params.get("defaults") === "1";
const SETTINGS = {
  Jdes: 40,
  Kdes: 10,
  win: "kaiser",
  psll: 200,
  order: 0,
  olap: 0.5,
  scheduler: "vectorized_ltf",
};

function writeNpyF64(values) {
  const dict = `{'descr': '<f8', 'fortran_order': False, 'shape': (${values.length},), }`;
  const prefix = 10;
  let header = dict;
  const unpadded = header.length + 1;
  const pad = (64 - ((prefix + unpadded) % 64)) % 64;
  header += " ".repeat(pad) + "\n";
  const out = new Uint8Array(prefix + header.length + values.length * 8);
  out[0] = 0x93;
  out.set([0x4e, 0x55, 0x4d, 0x50, 0x59], 1);
  out[6] = 1;
  out[7] = 0;
  out[8] = header.length & 0xff;
  out[9] = (header.length >> 8) & 0xff;
  for (let i = 0; i < header.length; i += 1) out[prefix + i] = header.charCodeAt(i);
  const view = new DataView(out.buffer);
  let offset = prefix + header.length;
  for (let i = 0; i < values.length; i += 1) {
    view.setFloat64(offset, values[i], true);
    offset += 8;
  }
  return out;
}

function seededRandom(count, seed) {
  const out = new Float64Array(count);
  let state = seed >>> 0;
  for (let i = 0; i < count; i += 1) {
    state = (Math.imul(state, 1664525) + 1013904223) >>> 0;
    out[i] = state / 4294967296;
  }
  return out;
}

async function post(path, body, type) {
  await fetch(path, { method: "POST", headers: { "Content-Type": type }, body });
}

const runtime = new Runtime((info) => {
  statusEl.textContent = info.step;
});

async function run() {
  const report = {
    n,
    defaults,
    visible: document.visibilityState,
    started_at: new Date().toISOString(),
  };
  await runtime.boot();
  const bytes = writeNpyF64(seededRandom(n, 19));
  let t0 = performance.now();
  await runtime.importFile(new File([bytes], "large.npy"));
  await runtime.configureImport({ sample_rate_hz: 20, unit: "V" });
  await runtime.confirmImport();
  report.decode_ms = performance.now() - t0;
  if (!defaults) {
    await runtime.setAnalysis({ settings: SETTINGS });
  }
  report.settings = runtime.state.analysis.settings;
  t0 = performance.now();
  try {
    await runtime.compute();
    report.compute_ms = performance.now() - t0;
    report.ok = true;
    report.current = runtime.state?.result?.current || false;
    report.engine_label = runtime.state?.result?.engine_label || null;
  } catch (err) {
    report.compute_ms = performance.now() - t0;
    report.ok = false;
    report.error = String(err.message || err);
    report.session_kept = Boolean(runtime.state?.signal);
    if (runtime.state?.signal) {
      const stop = Math.max(2, Math.floor(runtime.state.signal.n_samples / 2));
      try {
        await runtime.setAnalysis({ start: 0, stop });
        const t1 = performance.now();
        await runtime.compute();
        report.shorter_ok = runtime.state?.result?.current === true;
        report.shorter_ms = performance.now() - t1;
        report.shorter_stop = stop;
      } catch (shortErr) {
        report.shorter_ok = false;
        report.shorter_error = String(shortErr.message || shortErr);
      }
    }
  }
  report.host_peak = runtime.heapPeakHost;
  report.engine_peak = runtime.heapPeakEngine;
  report.finished_at = new Date().toISOString();
  summaryEl.textContent = JSON.stringify(report, null, 2);
  window.__SPECKIT_WEB_MEASURE__ = report;
  statusEl.textContent = report.ok ? "Measure done." : "Measure failed.";
  await post("/report", JSON.stringify(report), "application/json");
}

run().catch((err) => {
  statusEl.textContent = String(err.message || err);
  summaryEl.textContent = JSON.stringify({ ok: false, error: String(err.message || err) });
});
