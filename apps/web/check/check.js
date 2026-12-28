import { Runtime, CAP, isEngineMemoryError } from "../runtime.js";

const ATOL = 1e-11;
const RTOL = 1e-9;
const EXPECTED_DIGEST =
  "8d2f75b3afe7c9f90e032e53cf8a4fa5abb659cb717def1325837126e8a93885";
const FIXTURE_SHA = "8067d1f523e897f6a25b60c561b63b0ae3c05345732ebc52839b1aa61a154378";
const SETTINGS = {
  Jdes: 40,
  Kdes: 10,
  win: "kaiser",
  psll: 200,
  order: 0,
  olap: 0.5,
  scheduler: "vectorized_ltf",
};

const statusEl = document.getElementById("status");
const summaryEl = document.getElementById("summary");

function setStatus(text) {
  statusEl.textContent = text;
}

async function sha256Hex(buffer) {
  const hash = await crypto.subtle.digest("SHA-256", buffer);
  return [...new Uint8Array(hash)]
    .map((byte) => byte.toString(16).padStart(2, "0"))
    .join("");
}

function hexToFloat(text) {
  if (typeof text === "number") return text;
  const raw = String(text).trim();
  const match = raw.match(/^([+-]?)0x([0-9a-fA-F]+)(?:\.([0-9a-fA-F]*))?p([+-]?\d+)$/);
  if (!match) return Number(raw);
  const sign = match[1] === "-" ? -1 : 1;
  const whole = parseInt(match[2], 16);
  const frac = match[3] || "";
  let value = whole;
  for (let i = 0; i < frac.length; i += 1) {
    value += parseInt(frac[i], 16) / 16 ** (i + 1);
  }
  return sign * value * 2 ** Number(match[4]);
}

function fileFromBytes(bytes, name, type) {
  return new File([bytes], name, { type: type || "application/octet-stream" });
}

async function fetchBytes(url) {
  const response = await fetch(url, { cache: "no-store" });
  if (!response.ok) throw new Error(`${url} failed: ${response.status}`);
  return new Uint8Array(await response.arrayBuffer());
}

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

function writeWavPcm16(sampleRate, samples) {
  const dataBytes = samples.length * 2;
  const out = new Uint8Array(44 + dataBytes);
  const view = new DataView(out.buffer);
  const writeStr = (offset, text) => {
    for (let i = 0; i < text.length; i += 1) out[offset + i] = text.charCodeAt(i);
  };
  writeStr(0, "RIFF");
  view.setUint32(4, 36 + dataBytes, true);
  writeStr(8, "WAVE");
  writeStr(12, "fmt ");
  view.setUint32(16, 16, true);
  view.setUint16(20, 1, true);
  view.setUint16(22, 1, true);
  view.setUint32(24, sampleRate, true);
  view.setUint32(28, sampleRate * 2, true);
  view.setUint16(32, 2, true);
  view.setUint16(34, 16, true);
  writeStr(36, "data");
  view.setUint32(40, dataBytes, true);
  for (let i = 0; i < samples.length; i += 1) {
    view.setInt16(44 + i * 2, samples[i], true);
  }
  return out;
}

function seededRandom(n, seed) {
  const out = new Float64Array(n);
  let state = seed >>> 0;
  for (let i = 0; i < n; i += 1) {
    state = (Math.imul(state, 1664525) + 1013904223) >>> 0;
    out[i] = state / 4294967296;
  }
  return out;
}

async function deflateRaw(bytes) {
  const stream = new Blob([bytes]).stream().pipeThrough(new CompressionStream("deflate-raw"));
  return new Uint8Array(await new Response(stream).arrayBuffer());
}

async function inflateRaw(bytes) {
  const stream = new Blob([bytes]).stream().pipeThrough(new DecompressionStream("deflate-raw"));
  return new Uint8Array(await new Response(stream).arrayBuffer());
}

function crc32(bytes) {
  let crc = 0xffffffff;
  for (let i = 0; i < bytes.length; i += 1) {
    crc ^= bytes[i];
    for (let j = 0; j < 8; j += 1) {
      crc = (crc >>> 1) ^ (crc & 1 ? 0xedb88320 : 0);
    }
  }
  return (crc ^ 0xffffffff) >>> 0;
}

async function writeZip(members, compress) {
  const locals = [];
  const centrals = [];
  let offset = 0;
  for (const member of members) {
    const nameBytes = new TextEncoder().encode(member.name);
    const raw = member.bytes;
    const payload = compress ? await deflateRaw(raw) : raw;
    const method = compress ? 8 : 0;
    const crc = crc32(raw);
    const local = new Uint8Array(30 + nameBytes.length + payload.length);
    const lv = new DataView(local.buffer);
    lv.setUint32(0, 0x04034b50, true);
    lv.setUint16(4, 20, true);
    lv.setUint16(8, method, true);
    lv.setUint32(14, crc, true);
    lv.setUint32(18, payload.length, true);
    lv.setUint32(22, raw.length, true);
    lv.setUint16(26, nameBytes.length, true);
    local.set(nameBytes, 30);
    local.set(payload, 30 + nameBytes.length);
    const central = new Uint8Array(46 + nameBytes.length);
    const cv = new DataView(central.buffer);
    cv.setUint32(0, 0x02014b50, true);
    cv.setUint16(4, 20, true);
    cv.setUint16(6, 20, true);
    cv.setUint16(10, method, true);
    cv.setUint32(16, crc, true);
    cv.setUint32(20, payload.length, true);
    cv.setUint32(24, raw.length, true);
    cv.setUint16(28, nameBytes.length, true);
    cv.setUint32(42, offset, true);
    central.set(nameBytes, 46);
    locals.push(local);
    centrals.push(central);
    offset += local.length;
  }
  const centralSize = centrals.reduce((sum, part) => sum + part.length, 0);
  const end = new Uint8Array(22);
  const ev = new DataView(end.buffer);
  ev.setUint32(0, 0x06054b50, true);
  ev.setUint16(8, members.length, true);
  ev.setUint16(10, members.length, true);
  ev.setUint32(12, centralSize, true);
  ev.setUint32(16, offset, true);
  const out = new Uint8Array(offset + centralSize + 22);
  let cursor = 0;
  for (const part of locals) {
    out.set(part, cursor);
    cursor += part.length;
  }
  for (const part of centrals) {
    out.set(part, cursor);
    cursor += part.length;
  }
  out.set(end, cursor);
  return out;
}

async function readZip(bytes) {
  const view = new DataView(bytes.buffer, bytes.byteOffset, bytes.byteLength);
  let eocd = bytes.byteLength - 22;
  while (eocd >= 0 && view.getUint32(eocd, true) !== 0x06054b50) eocd -= 1;
  if (eocd < 0) throw new Error("not a zip archive");
  const count = view.getUint16(eocd + 10, true);
  let central = view.getUint32(eocd + 16, true);
  const members = [];
  for (let i = 0; i < count; i += 1) {
    const method = view.getUint16(central + 10, true);
    const compressed = view.getUint32(central + 20, true);
    const nameLen = view.getUint16(central + 28, true);
    const extraLen = view.getUint16(central + 30, true);
    const commentLen = view.getUint16(central + 32, true);
    const localOff = view.getUint32(central + 42, true);
    const name = new TextDecoder().decode(bytes.subarray(central + 46, central + 46 + nameLen));
    const localNameLen = view.getUint16(localOff + 26, true);
    const localExtra = view.getUint16(localOff + 28, true);
    const dataStart = localOff + 30 + localNameLen + localExtra;
    const payload = bytes.subarray(dataStart, dataStart + compressed);
    const raw = method === 8 ? await inflateRaw(payload) : payload.slice();
    members.push({ name, bytes: raw });
    central += 46 + nameLen + extraLen + commentLen;
  }
  return members;
}

async function writeNpz(values, compress) {
  return writeZip([{ name: "x.npy", bytes: writeNpyF64(values) }], compress);
}

function closeEnough(browser, reference) {
  if (browser.length !== reference.length) {
    return { pass: false, reason: `length ${browser.length} != ${reference.length}`, worst: null };
  }
  let worst = { index: 0, error: 0, ratio: 0 };
  let pass = true;
  for (let i = 0; i < browser.length; i += 1) {
    const error = Math.abs(browser[i] - reference[i]);
    const limit = ATOL + RTOL * Math.abs(reference[i]);
    const ratio = error / limit;
    if (ratio > worst.ratio) worst = { index: i, error, ratio, browser: browser[i], reference: reference[i], limit };
    if (error > limit) pass = false;
  }
  return { pass, worst };
}

function bytesEqual(a, b) {
  if (a.byteLength !== b.byteLength) return false;
  for (let i = 0; i < a.byteLength; i += 1) if (a[i] !== b[i]) return false;
  return true;
}

async function pngPixels(bytes) {
  const bmp = await createImageBitmap(new Blob([bytes], { type: "image/png" }));
  const canvas = document.createElement("canvas");
  canvas.width = bmp.width;
  canvas.height = bmp.height;
  const ctx = canvas.getContext("2d");
  ctx.drawImage(bmp, 0, 0);
  return { width: bmp.width, height: bmp.height, data: ctx.getImageData(0, 0, bmp.width, bmp.height).data };
}

async function post(path, body, type) {
  await fetch(path, { method: "POST", headers: { "Content-Type": type }, body });
}

async function runCase(report, name, fn) {
  setStatus(`Running ${name}`);
  try {
    const result = await fn();
    report.checks[name] = result;
    if (result.pass !== true) report.failed_cases.push(name);
  } catch (err) {
    report.checks[name] = { pass: false, error: String(err.message || err) };
    report.failed_cases.push(name);
  }
}

function tableColumn(table, name) {
  return table.columns.find((column) => column.name === name).values;
}

async function arraysFromTable(runtime) {
  const table = await runtime.table();
  const arrays = {};
  for (const column of table.columns) {
    arrays[column.name] = column.values.map((value) => (value == null ? NaN : value));
  }
  return arrays;
}

const runtime = new Runtime((info) => setStatus(info.step));

async function createReference(storage) {
  const fixture = await fetchBytes("./fixture.npy");
  return runtime.create({
    file: fileFromBytes(fixture, "fixture.npy"),
    storage,
    sample_rate_hz: 20,
    unit: "V",
    settings: SETTINGS,
    path: "fixture.npy",
  });
}

window.speckitCreate = async (options) => {
  const bytes = options.bytes instanceof Uint8Array ? options.bytes : await fetchBytes(options.url);
  const created = await runtime.create({
    ...options,
    file: fileFromBytes(bytes, options.name),
  });
  return { state: created.state, bytes: created.archive.byteLength };
};

window.speckitReplay = async (sessionBytes, sourceBytes, sourceName) => {
  const session = fileFromBytes(sessionBytes, "session.speckitsession");
  const source = sourceBytes ? fileFromBytes(sourceBytes, sourceName || "source.bin") : null;
  return runtime.replay(session, source);
};

window.speckitExport = async (sessionBytes, format, sourceBytes, sourceName) => {
  const session = fileFromBytes(sessionBytes, "session.speckitsession");
  const source = sourceBytes ? fileFromBytes(sourceBytes, sourceName || "source.bin") : null;
  const payload = await runtime.exportSession(session, format, source);
  return payload;
};

window.__SPECKIT_CHECK__ = { runtime };

async function runCheck() {
  const report = {
    outcome: "failed",
    browser: { userAgent: navigator.userAgent, language: navigator.language },
    started_at: new Date().toISOString(),
    checks: {},
    failed_cases: [],
    timings: {},
    memory: {},
  };
  const tBoot = performance.now();
  await runtime.boot();
  report.timings.cold_start_ms = performance.now() - tBoot;
  report.memory.fixture_host_peak = runtime.heapPeakHost;
  report.memory.fixture_engine_peak = runtime.heapPeakEngine;

  const fixture = await fetchBytes("./fixture.npy");
  report.fixture = { sha256: await sha256Hex(fixture), matches: (await sha256Hex(fixture)) === FIXTURE_SHA };

  let referenceArrays = null;
  await runCase(report, "reference", async () => {
    const created = await createReference("embedded");
    const arrays = await arraysFromTable(runtime);
    referenceArrays = arrays;
    const json = JSON.parse(await (await fetch("./reference.json")).text());
    const names = ["asd", "asd_dev", "asd_emp_dev"];
    const parity = {};
    let pass = created.state.result.plan_digest === EXPECTED_DIGEST && arrays.f.length === 33;
    let worst = { name: null, ratio: 0 };
    for (const name of names) {
      const reference = json.arrays[name].map(hexToFloat);
      const cmp = closeEnough(arrays[name], reference);
      parity[name] = cmp;
      if (!cmp.pass) pass = false;
      if (cmp.worst && cmp.worst.ratio > worst.ratio) worst = { name, ...cmp.worst };
    }
    const fCmp = closeEnough(arrays.f, json.f.map(hexToFloat));
    if (!fCmp.pass) pass = false;
    await post("/artifact?name=web-embedded.speckitsession", created.archive, "application/octet-stream");
    const svg = await runtime.exportFigure("svg");
    const pdf = await runtime.exportFigure("pdf");
    const png = await runtime.exportFigure("png", 4);
    const script = await runtime.exportScript();
    await post("/artifact?name=web.svg", svg, "image/svg+xml");
    await post("/artifact?name=web.pdf", pdf, "application/pdf");
    await post("/artifact?name=web.png", png, "image/png");
    await post("/artifact?name=web.py", script, "text/x-python");
    return {
      pass: pass && created.state.result.engine_label === "NumPy fallback",
      digest: created.state.result.plan_digest,
      bins: arrays.f.length,
      engine_label: created.state.result.engine_label,
      worst_fraction_of_limit: worst.ratio,
      worst,
      parity,
      f: fCmp,
    };
  });

  const formats = [];
  await runCase(report, "formats_embedded_linked", async () => {
    const values = seededRandom(8000, 11);
    const npy = writeNpyF64(values);
    const npz = await writeNpz(values, true);
    const csvRows = ["x"];
    const tsvRows = ["x"];
    const timed = ["t,x"];
    for (let i = 0; i < values.length; i += 1) {
      csvRows.push(String(values[i]));
      tsvRows.push(String(values[i]));
      timed.push(`${i / 20},${values[i]}`);
    }
    const wav = writeWavPcm16(20, Array.from(values, (v) => Math.max(-32767, Math.min(32767, Math.round(v * 1000)))));
    const cases = [
      ["npy", npy, "record.npy", { sample_rate_hz: 20, unit: "V" }],
      ["npz", npz, "record.npz", { sample_rate_hz: 20, unit: "V", channel: "x" }],
      ["csv", new TextEncoder().encode(csvRows.join("\n") + "\n"), "record.csv", { sample_rate_hz: 20, unit: "V", csv_header: "present" }],
      ["tsv", new TextEncoder().encode(tsvRows.join("\n") + "\n"), "record.tsv", { sample_rate_hz: 20, unit: "V", csv_header: "present" }],
      ["wav", wav, "record.wav", { unit: "V" }],
      ["csv-time", new TextEncoder().encode(timed.join("\n") + "\n"), "timed.csv", { time_column: "t", channel: "x", unit: "V", csv_header: "present" }],
    ];
    const results = {};
    let pass = true;
    for (const [name, bytes, fileName, extra] of cases) {
      for (const storage of ["embedded", "linked"]) {
        const created = await runtime.create({
          file: fileFromBytes(bytes, fileName),
          storage,
          settings: SETTINGS,
          path: fileName,
          ...extra,
        });
        const opened = await runtime.replay(
          fileFromBytes(created.archive, "session.speckitsession"),
          storage === "linked" ? fileFromBytes(bytes, fileName) : null
        );
        const ok = opened.status === "verified";
        results[`${name}-${storage}`] = { status: opened.status, digest: opened.plan_digest };
        if (!ok) pass = false;
        formats.push({ name, storage, archive: created.archive, source: bytes, fileName });
      }
    }
    return { pass, results };
  });

  await runCase(report, "calibration_range_repair", async () => {
    const values = seededRandom(8000, 21);
    values[10] = NaN;
    const bytes = writeNpyF64(values);
    const created = await runtime.create({
      file: fileFromBytes(bytes, "repair.npy"),
      storage: "embedded",
      sample_rate_hz: 20,
      unit: "V",
      gain: 0.5,
      offset: 0.25,
      repairs: [{ kind: "interpolate_nonfinite" }],
      start: 100,
      stop: 7900,
      settings: SETTINGS,
    });
    const replayed = await runtime.replay(fileFromBytes(created.archive, "repair.speckitsession"));
    return {
      pass: replayed.status === "verified" && created.state.signal.gain === 0.5,
      status: replayed.status,
      gain: created.state.signal.gain,
      offset: created.state.signal.offset,
      start: created.state.analysis.start,
      stop: created.state.analysis.stop,
    };
  });

  await runCase(report, "linked_changed_source", async () => {
    const values = seededRandom(8000, 5);
    const bytes = writeNpyF64(values);
    const created = await runtime.create({
      file: fileFromBytes(bytes, "linked.npy"),
      storage: "linked",
      sample_rate_hz: 20,
      unit: "V",
      settings: SETTINGS,
      path: "linked.npy",
    });
    values[0] += 1;
    const changed = writeNpyF64(values);
    let error = null;
    try {
      await runtime.replay(
        fileFromBytes(created.archive, "linked.speckitsession"),
        fileFromBytes(changed, "linked.npy")
      );
    } catch (err) {
      error = String(err.message || err);
    }
    const missing = await runtime.replay(fileFromBytes(created.archive, "linked.speckitsession"));
    return {
      pass: Boolean(error) && missing.status === "needs_source",
      changed_error: error,
      missing_status: missing.status,
    };
  });

  await runCase(report, "altered_digest_pin_schema", async () => {
    const created = await createReference("embedded");
    const members = await readZip(created.archive);
    const manifestMember = members.find((item) => item.name === "session.json" || item.name.endsWith("manifest.json") || item.name === "manifest.json");
    const jsonName = members.find((item) => item.name.endsWith(".json")).name;
    const manifest = JSON.parse(new TextDecoder().decode(members.find((item) => item.name === jsonName).bytes));
    const digestCopy = structuredClone(members);
    const digestManifest = structuredClone(manifest);
    if (digestManifest.analyses?.[0]) digestManifest.analyses[0].plan_digest = "0".repeat(64);
    digestCopy.find((item) => item.name === jsonName).bytes = new TextEncoder().encode(JSON.stringify(digestManifest));
    const digestArchive = await writeZip(digestCopy, false);
    const digestReplay = await runtime.replay(fileFromBytes(digestArchive, "digest.speckitsession"));

    const pinCopy = structuredClone(members);
    const pinManifest = structuredClone(manifest);
    if (pinManifest.analyses?.[0]?.engine?.versions) pinManifest.analyses[0].engine.versions.numpy = "0.0.0";
    pinCopy.find((item) => item.name === jsonName).bytes = new TextEncoder().encode(JSON.stringify(pinManifest));
    const pinArchive = await writeZip(pinCopy, false);
    const pinReplay = await runtime.replay(fileFromBytes(pinArchive, "pin.speckitsession"));

    const spike = await writeZip(
      [{ name: "session.json", bytes: new TextEncoder().encode('{"schema":"speckit-session-spike/1"}') }],
      false
    );
    let schemaError = null;
    try {
      await runtime.openSession(fileFromBytes(spike, "spike.speckitsession"));
    } catch (err) {
      schemaError = String(err.message || err);
    }
    return {
      pass:
        digestReplay.status === "mismatch" &&
        pinReplay.status === "mismatch" &&
        Boolean(schemaError),
      digest_status: digestReplay.status,
      digest_reasons: digestReplay.reasons,
      pin_status: pinReplay.status,
      pin_reasons: pinReplay.reasons,
      schema_error: schemaError,
      manifest_name: jsonName,
      unused: Boolean(manifestMember),
    };
  });

  await runCase(report, "python_exchange", async () => {
    const nativeHead = await fetch("./python-embedded.speckitsession", { method: "HEAD", cache: "no-store" });
    if (!nativeHead.ok) {
      return { pass: false, error: "python-embedded.speckitsession is not on the server" };
    }
    const native = await fetchBytes("./python-embedded.speckitsession");
    const replayed = await runtime.replay(fileFromBytes(native, "python-embedded.speckitsession"));
    const svg = await runtime.exportFigure("svg");
    const pdf = await runtime.exportFigure("pdf");
    const png = await runtime.exportFigure("png", 4);
    await post("/artifact?name=from-python.svg", svg, "image/svg+xml");
    await post("/artifact?name=from-python.pdf", pdf, "application/pdf");
    await post("/artifact?name=from-python.png", png, "image/png");
    let pythonSvg = null;
    let pythonPdf = null;
    let pythonPng = null;
    try {
      pythonSvg = await fetchBytes("./python.svg");
      pythonPdf = await fetchBytes("./python.pdf");
      pythonPng = await fetchBytes("./python.png");
    } catch (err) {
      return { pass: false, replay: replayed, error: String(err.message || err) };
    }
    const pixA = await pngPixels(png);
    const pixB = await pngPixels(pythonPng);
    let pixelsEqual = pixA.data.length === pixB.data.length;
    if (pixelsEqual) {
      for (let i = 0; i < pixA.data.length; i += 1) {
        if (pixA.data[i] !== pixB.data[i]) {
          pixelsEqual = false;
          break;
        }
      }
    }
    return {
      pass: replayed.status === "verified" && bytesEqual(svg, pythonSvg) && bytesEqual(pdf, pythonPdf) && pixelsEqual,
      status: replayed.status,
      svg_equal: bytesEqual(svg, pythonSvg),
      pdf_equal: bytesEqual(pdf, pythonPdf),
      png_pixels_equal: pixelsEqual,
    };
  });

  await runCase(report, "terminate_engine", async () => {
    await createReference("embedded");
    const before = await arraysFromTable(runtime);
    /* Long enough that the calculation is certainly running when it stops. */
    const values = new Float64Array(1000000);
    for (let i = 0; i < values.length; i += 1) values[i] = Math.sin(i * 1.7) + ((i * 7919) % 101) / 101;
    await runtime.importFile(fileFromBytes(writeNpyF64(values), "long.npy"));
    await runtime.configureImport({ sample_rate_hz: 20 });
    await runtime.confirmImport();
    const pending = runtime.compute().then(
      () => null,
      (err) => String(err.message || err)
    );
    while (!runtime.state.pending) await new Promise((resolve) => setTimeout(resolve, 20));
    await new Promise((resolve) => setTimeout(resolve, 500));
    await runtime.terminateEngineDuringCompute();
    const pendingError = await pending;
    const kept = runtime.state.signal?.n_samples === 1000000 && !runtime.state.pending;
    await createReference("embedded");
    const after = await arraysFromTable(runtime);
    const same = ["f", "asd", "asd_dev", "band_lower", "band_upper"].every((name) =>
      before[name].every((value, index) => value === after[name][index] || (Number.isNaN(value) && Number.isNaN(after[name][index])))
    );
    return { pass: same && kept && pendingError !== null, pending_error: pendingError, record_kept: kept, arrays_identical: same };
  });

  await runCase(report, "engine_failure_recovers", async () => {
    await createReference("embedded");
    let error = null;
    try {
      await runtime.engineHandle({ schema: "speckit-request/1", id: 0, op: "describe" }, "not samples");
    } catch (err) {
      error = String(err.message || err);
    }
    await runtime.setAnalysis({ start: 10, stop: 7000 });
    await runtime.compute();
    return { pass: error !== null && runtime.state.result.current, error };
  });

  await runCase(report, "cap", async () => {
    const results = { npy: {}, npz: {}, csv: {} };
    for (const n of [8388607, 8388608, 8388609]) {
      const npy = writeNpyF64(new Float64Array(n));
      try {
        await runtime.importFile(fileFromBytes(npy, `n${n}.npy`));
        results.npy[n] = { accepted: true, decoded: runtime.state.draft.decoded_values };
        await runtime.discardImport();
      } catch (err) {
        results.npy[n] = { accepted: false, error: String(err.message || err) };
      }
      const npz = await writeNpz(new Float64Array(n), true);
      try {
        await runtime.importFile(fileFromBytes(npz, `n${n}.npz`));
        results.npz[n] = { accepted: true, decoded: runtime.state.draft.decoded_values };
        await runtime.discardImport();
      } catch (err) {
        results.npz[n] = { accepted: false, error: String(err.message || err) };
      }
    }
    const csvCounts = [
      [4194303, 8388606],
      [4194304, 8388608],
      [4194305, 8388610],
    ];
    for (const [rows, values] of csvCounts) {
      const parts = ["t,x\n"];
      for (let i = 0; i < rows; i += 1) parts.push(`${i},1\n`);
      const csv = new TextEncoder().encode(parts.join(""));
      try {
        await runtime.importFile(fileFromBytes(csv, `n${values}.csv`));
        results.csv[values] = { accepted: true, decoded: runtime.state.draft.decoded_values, rows };
        await runtime.discardImport();
      } catch (err) {
        results.csv[values] = { accepted: false, error: String(err.message || err), rows };
      }
    }
    const times = {};
    try {
      const n = 8388608;
      const bytes = writeNpyF64(seededRandom(n, 19));
      let t0 = performance.now();
      await runtime.importFile(fileFromBytes(bytes, "large.npy"));
      await runtime.configureImport({ sample_rate_hz: 20, unit: "V" });
      await runtime.confirmImport();
      await runtime.setAnalysis({ settings: SETTINGS });
      times.decode_ms = performance.now() - t0;
      t0 = performance.now();
      await runtime.compute();
      times.compute_ms = performance.now() - t0;
      t0 = performance.now();
      await runtime.pagePng(1);
      times.render_ms = performance.now() - t0;
      times.host_peak = runtime.heapPeakHost;
      times.engine_peak = runtime.heapPeakEngine;
    } catch (err) {
      times.error = String(err.message || err);
    }
    report.memory.cap = times;
    const pass =
      results.npy[8388607].accepted &&
      results.npy[8388608].accepted &&
      results.npy[8388609].accepted === false &&
      results.npz[8388607].accepted &&
      results.npz[8388608].accepted &&
      results.npz[8388609].accepted === false &&
      results.csv[8388606].accepted &&
      results.csv[8388608].accepted &&
      results.csv[8388610].accepted === false;
    return {
      pass,
      results,
      times,
      note: "A CSV with a time column and one signal column always has an even decoded count, so 8388607 and 8388609 cannot occur. Those two counts are tested on .npy and compressed .npz.",
      cap: CAP,
    };
  });

  await runCase(report, "open_keeps_comparison", async () => {
    const created = await createReference("embedded");
    const opened = await runtime.replay(fileFromBytes(created.archive, "once.speckitsession"));
    const comparison = runtime.state?.result?.comparison || [];
    return {
      pass: opened.status === "verified" && comparison.length > 0,
      status: opened.status,
      comparison: comparison.length,
      can_compute: runtime.state?.can?.compute,
    };
  });

  await runCase(report, "apply_during_compute", async () => {
    await createReference("embedded");
    const pending = runtime.compute();
    await runtime.setAnalysis({ settings: { ...SETTINGS, Jdes: 50 } });
    let error = null;
    try {
      await pending;
      await runtime.compute();
    } catch (err) {
      error = String(err.message || err);
    }
    return {
      pass: !error && runtime.state?.result?.current === true && runtime.state.analysis.settings.Jdes === 50,
      error,
      current: runtime.state?.result?.current,
      jdes: runtime.state?.analysis?.settings?.Jdes,
    };
  });

  await runCase(report, "host_journal_recover", async () => {
    await createReference("embedded");
    await runtime.setAnalysis({ start: 10, stop: 7000 });
    await runtime.compute();
    const before = JSON.stringify(runtime.state);
    await runtime.failHost();
    await runtime.refreshState();
    const after = JSON.stringify(runtime.state);
    const beforeState = JSON.parse(before);
    const afterState = JSON.parse(after);
    const changed = Object.keys(beforeState).filter(
      (key) => JSON.stringify(beforeState[key]) !== JSON.stringify(afterState[key])
    );
    return {
      pass: before === after,
      before_revision: beforeState.revision,
      after_revision: afterState.revision,
      changed,
      before_result: Boolean(beforeState.result),
      after_result: Boolean(afterState.result),
    };
  });

  await runCase(report, "memory_error_text", async () => {
    return {
      pass:
        isEngineMemoryError("MemoryError: ") &&
        isEngineMemoryError("numpy._core._exceptions._ArrayMemoryError: Unable to allocate") &&
        !isEngineMemoryError("zoom failed"),
    };
  });

  await runCase(report, "save_asks_destination_first", async () => {
    const app = await (await fetch("../app.js", { cache: "no-store" })).text();
    const saveStart = app.indexOf("async function saveSession");
    const exportStart = app.indexOf("async function exportFormat");
    const saveBody = app.slice(saveStart, exportStart);
    const exportBody = app.slice(exportStart, app.indexOf("function bind"));
    return {
      pass:
        saveBody.indexOf("pickDestination") >= 0 &&
        saveBody.indexOf("pickDestination") < saveBody.indexOf("askStorage") &&
        saveBody.indexOf("pickDestination") < saveBody.indexOf("runtime.save") &&
        saveBody.includes("writeUnsaved") &&
        exportBody.indexOf("pickDestination") >= 0 &&
        exportBody.indexOf("pickDestination") < exportBody.indexOf("runtime.export"),
    };
  });

  await runCase(report, "dialog_errors_inside_dialog", async () => {
    const html = await (await fetch("../index.html", { cache: "no-store" })).text();
    const dialogs = ["import-dialog", "storage-dialog", "replace-dialog", "source-dialog"];
    const missing = dialogs.filter((id) => {
      const start = html.indexOf(`id="${id}"`);
      const end = html.indexOf("</dialog>", start);
      return start < 0 || !html.slice(start, end).includes("dialog-error");
    });
    return { pass: missing.length === 0, missing };
  });

  await runCase(report, "page_scale_matches_display", async () => {
    const app = await (await fetch("../app.js", { cache: "no-store" })).text();
    return {
      pass:
        app.includes("cssWidth * dpr") &&
        app.includes("pageWidthAt1") &&
        app.includes("resize") &&
        app.includes("scheduleDraw"),
    };
  });

  await runCase(report, "compute_shows_elapsed_time", async () => {
    const runtimeSrc = await (await fetch("../runtime.js", { cache: "no-store" })).text();
    const app = await (await fetch("../app.js", { cache: "no-store" })).text();
    return {
      pass:
        !runtimeSrc.includes("15 * 60") &&
        !runtimeSrc.includes("180000") &&
        !runtimeSrc.includes("900000") &&
        app.includes("Computing the spectrum.") &&
        app.includes("seconds"),
    };
  });

  await runCase(report, "download_url_revoked_later", async () => {
    const app = await (await fetch("../app.js", { cache: "no-store" })).text();
    return {
      pass: app.includes("setTimeout(() => URL.revokeObjectURL(url), 60000)"),
    };
  });

  await runCase(report, "service_worker_cache_name", async () => {
    const sw = await (await fetch("../sw.js", { cache: "no-store" })).text();
    const manifest = await (await fetch("../sw-manifest.json", { cache: "no-store" })).json();
    return {
      pass: sw.includes(manifest.cache) && !sw.includes("__SPECKIT_WEB_CACHE__") && !manifest.files.some((name) => name.includes("check/")),
      cache: manifest.cache,
    };
  });

  await runCase(report, "download_size", async () => {
    const manifest = await (await fetch("../sw-manifest.json")).json();
    let total = 0;
    for (const file of manifest.files) {
      const bytes = await fetchBytes(".." + file.slice(1));
      total += bytes.byteLength;
    }
    report.download_bytes = total;
    return { pass: total > 0, download_bytes: total, files: manifest.files.length };
  });

  report.outcome = report.failed_cases.length ? "failed" : "done";
  report.finished_at = new Date().toISOString();
  report.memory.host_peak = runtime.heapPeakHost;
  report.memory.engine_peak = runtime.heapPeakEngine;
  summaryEl.textContent = JSON.stringify(report, null, 2);
  window.__SPECKIT_WEB_REPORT__ = report;
  setStatus(report.outcome === "done" ? "Check done." : `Check failed: ${report.failed_cases.join(", ")}`);
  await post("/report", JSON.stringify(report), "application/json");
  return report;
}

runCheck().catch((err) => {
  setStatus(String(err.message || err));
  summaryEl.textContent = JSON.stringify({ outcome: "failed", error: String(err.message || err) });
});
