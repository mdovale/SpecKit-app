const ATOL = 1e-11;
const RTOL = 1e-9;
const EXPECTED_DIGEST =
  "8d2f75b3afe7c9f90e032e53cf8a4fa5abb659cb717def1325837126e8a93885";
const FIXTURE_SHA = "8067d1f523e897f6a25b60c561b63b0ae3c05345732ebc52839b1aa61a154378";
const FONT_SHA = "3fdf69cabf06049ea70a00b5919340e2ce1e6d02b0cc3c4b44fb6801bd1e0d22";
const ARRAY_NAMES = [
  "f",
  "asd",
  "asd_dev",
  "asd_emp_dev",
  "nu",
  "K",
  "band_lower",
  "band_upper",
  "one_average",
];
const PARITY_NAMES = ["asd", "asd_dev", "asd_emp_dev", "band_lower", "band_upper"];
const BYTE_COMPARE_METADATA = [
  ["Title", "spike-render example"],
  ["engine", "caller-supplied arrays"],
];

function api() {
  return window.__SPECKIT_WEB__;
}

async function sha256Hex(buffer) {
  const hash = await crypto.subtle.digest("SHA-256", buffer);
  return [...new Uint8Array(hash)]
    .map((byte) => byte.toString(16).padStart(2, "0"))
    .join("");
}

function writeWavPcm16(sampleRate, channels) {
  const n = channels[0].length;
  const nChannels = channels.length;
  const dataBytes = n * nChannels * 2;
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
  view.setUint16(22, nChannels, true);
  view.setUint32(24, sampleRate, true);
  view.setUint32(28, sampleRate * nChannels * 2, true);
  view.setUint16(32, nChannels * 2, true);
  view.setUint16(34, 16, true);
  writeStr(36, "data");
  view.setUint32(40, dataBytes, true);
  let offset = 44;
  for (let i = 0; i < n; i += 1) {
    for (let c = 0; c < nChannels; c += 1) {
      view.setInt16(offset, channels[c][i], true);
      offset += 2;
    }
  }
  return out;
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

function seededRandom(n, seed) {
  const out = new Float64Array(n);
  let state = seed >>> 0;
  for (let i = 0; i < n; i += 1) {
    state = (Math.imul(state, 1664525) + 1013904223) >>> 0;
    out[i] = state / 4294967296;
  }
  return out;
}

function closeEnough(browser, reference) {
  if (browser.length !== reference.length) {
    return {
      pass: false,
      reason: `length ${browser.length} != ${reference.length}`,
      worst: null,
    };
  }
  let worst = { index: 0, error: 0, browser: browser[0], reference: reference[0], ratio: 0 };
  let pass = true;
  for (let i = 0; i < browser.length; i += 1) {
    const b = browser[i];
    const r = reference[i];
    if (Number.isNaN(b) || Number.isNaN(r)) {
      if (!(Number.isNaN(b) && Number.isNaN(r))) {
        pass = false;
        worst = { index: i, error: NaN, browser: b, reference: r, ratio: Infinity };
      }
      continue;
    }
    const error = Math.abs(b - r);
    const limit = ATOL + RTOL * Math.abs(r);
    const ratio = limit === 0 ? error : error / limit;
    if (ratio > worst.ratio) {
      worst = { index: i, error, browser: b, reference: r, ratio, limit };
    }
    if (error > limit) pass = false;
  }
  return { pass, worst };
}

function parityAgainst(arrays, reference) {
  const out = {};
  let pass = true;
  let worst = { name: null, index: null, error: 0, ratio: 0 };
  for (const name of PARITY_NAMES) {
    const cmp = closeEnough(arrays[name], reference[name]);
    out[name] = cmp;
    if (!cmp.pass) pass = false;
    if (cmp.worst && cmp.worst.ratio > worst.ratio) worst = { name, ...cmp.worst };
  }
  return { pass, arrays: out, worst_bin: worst };
}

async function fetchBytes(url) {
  const response = await fetch(url, { cache: "no-store" });
  if (!response.ok) throw new Error(`${url} failed: ${response.status}`);
  return new Uint8Array(await response.arrayBuffer());
}

async function fetchF64(url) {
  const bytes = await fetchBytes(url);
  if (bytes.byteLength % 8 !== 0) throw new Error(`${url} is not float64 bytes`);
  return new Float64Array(bytes.buffer, bytes.byteOffset, bytes.byteLength / 8);
}

function bytesEqual(a, b) {
  if (a.byteLength !== b.byteLength) return false;
  for (let i = 0; i < a.byteLength; i += 1) {
    if (a[i] !== b[i]) return false;
  }
  return true;
}

function firstDiff(a, b) {
  const n = Math.min(a.byteLength, b.byteLength);
  for (let i = 0; i < n; i += 1) {
    if (a[i] !== b[i]) return { offset: i, left: a[i], right: b[i] };
  }
  if (a.byteLength !== b.byteLength) {
    return { offset: n, left: a.byteLength, right: b.byteLength, length_mismatch: true };
  }
  return null;
}

async function gzipSize(bytes) {
  if (typeof CompressionStream === "undefined") return null;
  const stream = new Blob([bytes]).stream().pipeThrough(new CompressionStream("gzip"));
  return new Uint8Array(await new Response(stream).arrayBuffer()).byteLength;
}

function sameArrays(a, b) {
  for (const name of ARRAY_NAMES) {
    if (!a[name] || !b[name] || a[name].length !== b[name].length) return false;
    for (let i = 0; i < a[name].length; i += 1) {
      const x = a[name][i];
      const y = b[name][i];
      if (Number.isNaN(x) && Number.isNaN(y)) continue;
      if (x !== y) return false;
    }
  }
  return true;
}

function pngChunks(bytes) {
  const chunks = [];
  let offset = 8;
  while (offset + 12 <= bytes.byteLength) {
    const length =
      (bytes[offset] << 24) |
      (bytes[offset + 1] << 16) |
      (bytes[offset + 2] << 8) |
      bytes[offset + 3];
    const type = String.fromCharCode(
      bytes[offset + 4],
      bytes[offset + 5],
      bytes[offset + 6],
      bytes[offset + 7]
    );
    chunks.push({
      type,
      data: bytes.subarray(offset + 8, offset + 8 + length),
    });
    offset += 12 + length;
  }
  return chunks;
}

async function inflateZlib(bytes) {
  const stream = new Blob([bytes]).stream().pipeThrough(new DecompressionStream("deflate"));
  return new Uint8Array(await new Response(stream).arrayBuffer());
}

async function pngPixels(bytes) {
  const bmp = await createImageBitmap(new Blob([bytes], { type: "image/png" }));
  const canvas = document.createElement("canvas");
  canvas.width = bmp.width;
  canvas.height = bmp.height;
  const ctx = canvas.getContext("2d");
  ctx.drawImage(bmp, 0, 0);
  return {
    width: bmp.width,
    height: bmp.height,
    data: ctx.getImageData(0, 0, bmp.width, bmp.height).data,
  };
}

async function postReport(report) {
  window.__SPECKIT_WEB_REPORT__ = report;
  await fetch("/report", {
    method: "POST",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify(report),
  });
}

async function postSession(bytes, path = "/session") {
  await fetch(path, {
    method: "POST",
    headers: { "Content-Type": "application/octet-stream" },
    body: bytes,
  });
}

async function runCase(report, name, fn) {
  try {
    const result = await fn();
    report.checks[name] = result;
    if (result.pass !== true) report.failed_cases.push(name);
  } catch (err) {
    report.checks[name] = {
      pass: false,
      error: String(err.message || err),
    };
    report.failed_cases.push(name);
  }
}

function fixtureOptions() {
  return {
    sampleRateHz: 20,
    sampleIntervalS: null,
    startTime: null,
    unit: "V",
    channel: "",
    timeColumn: "",
    gain: 1,
    offset: 0,
    start: 0,
    stop: 8000,
  };
}

export async function runCheck() {
  const page = api();
  const report = {
    outcome: "failed",
    prototype: true,
    browser: {
      userAgent: navigator.userAgent,
      language: navigator.language,
    },
    started_at: new Date().toISOString(),
    checks: {},
    failed_cases: [],
  };

  const wasmBytes = await fetchBytes("./pkg/spike_web_bg.wasm");
  report.wasm = {
    raw_bytes: wasmBytes.byteLength,
    gzip_bytes: await gzipSize(wasmBytes),
  };
  const fontHash = await sha256Hex(page.state.fontBytes);
  report.font = { sha256: fontHash, matches: fontHash === FONT_SHA };
  const fixture = await fetchBytes("./fixture.npy");
  report.fixture = {
    sha256: await sha256Hex(fixture),
    matches: (await sha256Hex(fixture)) === FIXTURE_SHA,
    nbytes: fixture.byteLength,
  };

  await runCase(report, "import", async () => {
    const t0 = performance.now();
    const inspection = await page.importBytes(
      fixture,
      "fixture.npy",
      "npy",
      page.PROPOSED_LIMIT,
      fixtureOptions()
    );
    return {
      pass: inspection.sha256 === FIXTURE_SHA && inspection.decoded_value_count === 8000,
      decoded_value_count: inspection.decoded_value_count,
      sha256: inspection.sha256,
      sample_rate_hz: inspection.sample_rate_hz,
      rate_origin: inspection.rate_origin,
      host_heap_bytes: page.noteHostHeap(),
      ms: performance.now() - t0,
    };
  });

  let computed = null;
  await runCase(report, "compute", async () => {
    const t0 = performance.now();
    computed = await page.computeFull();
    const first_result_ms = performance.now() - t0;
    report.timings = {
      cold_start_ms: page.state.cold_start_ms,
      first_result_ms,
    };
    return {
      pass:
        computed.result.plan_digest === EXPECTED_DIGEST &&
        computed.result.arrays.f.length === 33 &&
        computed.result.backend === "numpy_fallback" &&
        computed.result.engine.backend === "numpy_fallback",
      plan_digest: computed.result.plan_digest,
      bins: computed.result.arrays.f.length,
      backend: computed.result.backend,
      engine_backend: computed.result.engine.backend,
      backend_label: page.backendLabel(computed.result.backend),
      nan_positions: page.nanPositions(computed.result.arrays),
      first_result_ms,
    };
  });

  const native = {};
  for (const name of ARRAY_NAMES) {
    native[name] = await fetchF64(`./native/${name}.f64`);
  }

  await runCase(report, "parity", async () => {
    if (!computed) throw new Error("compute did not finish");
    const result = parityAgainst(computed.result.arrays, native);
    return {
      ...result,
      formula: "|error| <= 1e-11 + 1e-9*|reference|",
    };
  });

  await runCase(report, "single_bin", async () => {
    const single = await page.computeSingle();
    const nativeSingle = {};
    for (const name of ["f", "asd", "asd_dev", "asd_emp_dev", "band_lower", "band_upper"]) {
      nativeSingle[name] = await fetchF64(`./native/single_${name}.f64`);
    }
    const parity = parityAgainst(single.arrays, nativeSingle);
    return {
      pass: parity.pass && single.backend === "numpy_fallback",
      frequency_hz: single.frequency_hz,
      segment_length: single.segment_length,
      backend: single.backend,
      nan_positions: page.nanPositions(single.arrays),
      parity,
    };
  });

  await runCase(report, "backend_label", async () => {
    return {
      pass:
        page.backendLabel("numba") === "Numba" &&
        page.backendLabel("serial_numba") === "Serial Numba" &&
        page.backendLabel("numpy_fallback") === "NumPy fallback",
      numba: page.backendLabel("numba"),
      serial_numba: page.backendLabel("serial_numba"),
      numpy_fallback: page.backendLabel("numpy_fallback"),
    };
  });

  await runCase(report, "worker_backend", async () => {
    if (!computed) throw new Error("compute did not finish");
    return {
      pass: Boolean(
        computed.result.backend === computed.result.engine.backend &&
          computed.result.engine.versions &&
          computed.result.engine.versions.python
      ),
      reply_backend: computed.result.backend,
      described_backend: computed.result.engine.backend,
      versions: computed.result.engine.versions,
    };
  });

  await runCase(report, "render_bytes", async () => {
    const rendered = await page.renderCurrent(2);
    const nativePng = await fetchBytes("./native/figure-scale2.png");
    const nativeSvg = await fetchBytes("./native/figure.svg");
    const nativePdf = await fetchBytes("./native/figure.pdf");
    const nativeList = ARRAY_NAMES.map((name) => native[name]);
    const metadata = JSON.stringify(BYTE_COMPARE_METADATA);
    const { render_png, render_svg, render_pdf } = await import("./pkg/spike_web.js");
    const wasmPng = render_png(
      page.state.defaultLayoutText,
      ARRAY_NAMES,
      nativeList,
      page.state.fontId,
      page.state.fontBytes,
      metadata,
      2
    );
    const wasmSvg = new TextEncoder().encode(
      render_svg(
        page.state.defaultLayoutText,
        ARRAY_NAMES,
        nativeList,
        page.state.fontId,
        page.state.fontBytes,
        metadata
      )
    );
    const wasmPdf = render_pdf(
      page.state.defaultLayoutText,
      ARRAY_NAMES,
      nativeList,
      page.state.fontId,
      page.state.fontBytes,
      metadata
    );
    const wasmPix = await pngPixels(wasmPng);
    const nativePix = await pngPixels(nativePng);
    let pixelChannelsDifferent = 0;
    if (wasmPix.data.length === nativePix.data.length) {
      for (let i = 0; i < wasmPix.data.length; i += 1) {
        if (wasmPix.data[i] !== nativePix.data[i]) pixelChannelsDifferent += 1;
      }
    } else {
      pixelChannelsDifferent = -1;
    }
    const wasmIdat = pngChunks(wasmPng)
      .filter((chunk) => chunk.type === "IDAT")
      .map((chunk) => chunk.data);
    const nativeIdat = pngChunks(nativePng)
      .filter((chunk) => chunk.type === "IDAT")
      .map((chunk) => chunk.data);
    const wasmInflated = await inflateZlib(concatBytes(wasmIdat));
    const nativeInflated = await inflateZlib(concatBytes(nativeIdat));
    const inflatedEqual = bytesEqual(wasmInflated, nativeInflated);
    await fetch("/png", { method: "POST", body: wasmPng });
    const tPng2 = performance.now();
    await page.renderCurrent(2);
    report.timings = {
      ...(report.timings || {}),
      render_ms: rendered.render_ms,
      png_scale2_ms: performance.now() - tPng2,
    };
    const dimensionsEqual =
      wasmPix.width === nativePix.width && wasmPix.height === nativePix.height;
    const pixelsEqual = pixelChannelsDifferent === 0;
    return {
      pass:
        dimensionsEqual &&
        pixelsEqual &&
        inflatedEqual &&
        bytesEqual(wasmSvg, nativeSvg) &&
        bytesEqual(wasmPdf, nativePdf),
      arrays_used: "native NumPy arrays, same layout, font and byte-compare metadata",
      png: {
        file_bytes_equal: bytesEqual(wasmPng, nativePng),
        browser_bytes: wasmPng.byteLength,
        native_bytes: nativePng.byteLength,
        first_diff: firstDiff(wasmPng, nativePng),
        dimensions_equal: dimensionsEqual,
        width_px: wasmPix.width,
        height_px: wasmPix.height,
        decoded_pixels_equal: pixelsEqual,
        pixel_channels_different: pixelChannelsDifferent,
        idat_inflated_equal: inflatedEqual,
        compression:
          "PNG IDAT is written by png 0.18.1 through fdeflate 0.3.7, with flate2 1.2.0 also in the tree (miniz_oxide, zlib-rs). File bytes may differ across platforms when the compressor output differs. Inflated pixels must match.",
      },
      svg: {
        equal: bytesEqual(wasmSvg, nativeSvg),
        browser_bytes: wasmSvg.byteLength,
        native_bytes: nativeSvg.byteLength,
        first_diff: firstDiff(wasmSvg, nativeSvg),
      },
      pdf: {
        equal: bytesEqual(wasmPdf, nativePdf),
        browser_bytes: wasmPdf.byteLength,
        native_bytes: nativePdf.byteLength,
        first_diff: firstDiff(wasmPdf, nativePdf),
      },
      page_png_bytes: rendered.png.byteLength,
    };
  });

  await runCase(report, "fixture_memory", async () => {
    const host_peak_bytes = page.state.heapPeakHost;
    const pyodide_peak_bytes = page.state.heapPeakPyodide;
    const saved = page.saveSessionBytes();
    await postSession(saved);
    return {
      pass: host_peak_bytes > 0 && pyodide_peak_bytes > 0,
      method_host:
        "host_heap_bytes reads WebAssembly.Memory size in pages of 65536 bytes. This fixture measurement ran before any large record.",
      method_pyodide:
        "The Worker reads pyodide._module.HEAPU8.buffer.byteLength after boot and after each engine reply.",
      host_peak_bytes,
      pyodide_peak_bytes,
      session_bytes: saved.byteLength,
    };
  });

  await runCase(report, "session_roundtrip", async () => {
    const saved = page.saveSessionBytes();
    await postSession(saved);
    const opened = await page.openSessionBytes(saved);
    const savedStatus = page.state.resultStatus;
    const replay = await page.replayOpened();
    const replaySame = sameArrays(replay.arrays, computed.result.arrays);
    return {
      pass:
        replaySame &&
        replay.plan_digest === EXPECTED_DIGEST &&
        savedStatus === "saved",
      saved_bytes: saved.byteLength,
      opened_schema: opened.manifest.schema,
      opened_status: savedStatus,
      replay_digest: replay.plan_digest,
      arrays_identical: replaySame,
      backend_change: replay.backend_change,
    };
  });

  await runCase(report, "native_session", async () => {
    const nativeHead = await fetch("./native-numpy.speckitsession", {
      method: "HEAD",
      cache: "no-store",
    });
    if (!nativeHead.ok) {
      return { pass: true, skipped: true, reason: "native-numpy.speckitsession was not on the server" };
    }
    const nativeBytes = await fetchBytes("./native-numpy.speckitsession");
    const opened = await page.openSessionBytes(nativeBytes);
    const replay = await page.replayOpened();
    const parity = parityAgainst(replay.arrays, opened.arrays);
    return {
      pass: replay.plan_digest === EXPECTED_DIGEST && parity.pass,
      parity,
      skipped: false,
      digest: replay.plan_digest,
      backend_change: replay.backend_change,
    };
  });

  const replayCases = [
    ["replay_gain", "./native-gain.speckitsession"],
    ["replay_selection", "./native-selection.speckitsession"],
    ["replay_jdes60", "./native-jdes60.speckitsession"],
    ["replay_empirical", "./native-empirical.speckitsession"],
  ];
  for (const [name, url] of replayCases) {
    await runCase(report, name, async () => {
      const bytes = await fetchBytes(url);
      const opened = await page.openSessionBytes(bytes);
      const savedArrays = opened.arrays;
      const signal = opened.manifest.signals[0];
      const selection = opened.manifest.selections[0];
      const analysis = opened.manifest.analyses[0];
      const replay = await page.replayOpened();
      const parity = parityAgainst(replay.arrays, savedArrays);
      if (name === "replay_gain") {
        const saved = page.saveSessionBytes();
        await postSession(saved, "/session-calibrated");
      }
      return {
        pass: parity.pass,
        gain: signal.gain,
        offset: signal.offset,
        start: selection.start,
        stop: selection.stop,
        settings: analysis.settings,
        uncertainty: analysis.uncertainty,
        digest: replay.plan_digest,
        parity,
      };
    });
  }

  await runCase(report, "replay_repairs", async () => {
    const bytes = await fetchBytes("./native-repairs.speckitsession");
    await page.openSessionBytes(bytes);
    let error = null;
    try {
      await page.replayOpened();
    } catch (err) {
      error = String(err.message || err);
    }
    return {
      pass: Boolean(error) && error.toLowerCase().includes("repair"),
      error,
    };
  });

  await runCase(report, "save_after_second_import", async () => {
    await page.importBytes(fixture, "fixture.npy", "npy", page.PROPOSED_LIMIT, fixtureOptions());
    await page.computeFull();
    const second = writeNpyF64(seededRandom(128, 7));
    await page.importBytes(second, "second.npy", "npy", page.PROPOSED_LIMIT, {
      sampleRateHz: 20,
      sampleIntervalS: null,
      startTime: null,
      stop: 128,
    });
    let error = null;
    try {
      page.saveSessionBytes();
    } catch (err) {
      error = String(err.message || err);
    }
    return {
      pass: Boolean(error) && page.state.resultStatus === "previous",
      error,
      result_status: page.state.resultStatus,
      can_export: page.state.ledger.can_export(page.DEST),
    };
  });

  await runCase(report, "save_keeps_accepted_fields", async () => {
    await page.importBytes(fixture, "fixture.npy", "npy", page.PROPOSED_LIMIT, fixtureOptions());
    await page.computeFull();
    document.getElementById("unit").value = "m";
    document.getElementById("sample-rate").value = "10";
    const saved = page.saveSessionBytes();
    const opened = await page.openSessionBytes(saved);
    const signal = opened.manifest.signals[0];
    return {
      pass:
        signal.unit === "V" &&
        signal.sample_rate_hz === 20 &&
        signal.rate_origin === "user" &&
        (signal.channel == null || signal.channel === ""),
      unit: signal.unit,
      sample_rate_hz: signal.sample_rate_hz,
      rate_origin: signal.rate_origin,
      channel: signal.channel,
    };
  });

  await runCase(report, "csv_roundtrip", async () => {
    const rows = ["t,x"];
    const values = seededRandom(8000, 11);
    for (let i = 0; i < values.length; i += 1) {
      rows.push(`${(i / 20).toFixed(2)},${values[i]}`);
    }
    const csv = new TextEncoder().encode(rows.join("\n") + "\n");
    const inspection = await page.importBytes(csv, "table.csv", "csv", page.PROPOSED_LIMIT, {
      sampleRateHz: null,
      sampleIntervalS: null,
      startTime: null,
      timeColumn: "t",
      channel: "x",
      unit: "V",
      stop: 8000,
    });
    const computedCsv = await page.computeFull();
    const saved = page.saveSessionBytes();
    document.getElementById("time-column").value = "";
    const opened = await page.openSessionBytes(saved);
    const replay = await page.replayOpened();
    const parity = parityAgainst(replay.arrays, computedCsv.result.arrays);
    return {
      pass:
        inspection.rate_origin === "timestamps" &&
        opened.manifest.signals[0].channel === "x" &&
        opened.manifest.signals[0].rate_origin === "timestamps" &&
        opened.manifest.signals[0].time_column === "t" &&
        parity.pass,
      rate_origin: inspection.rate_origin,
      channel: opened.manifest.signals[0].channel,
      saved_rate_origin: opened.manifest.signals[0].rate_origin,
      time_column: opened.manifest.signals[0].time_column,
      parity,
    };
  });

  await runCase(report, "csv_reopen_stored_time_column", async () => {
    const rows = ["t,x"];
    const values = seededRandom(8000, 13);
    for (let i = 0; i < values.length; i += 1) {
      rows.push(`${(i / 20).toFixed(2)},${values[i]}`);
    }
    const csv = new TextEncoder().encode(rows.join("\n") + "\n");
    await page.importBytes(csv, "stored-time.csv", "csv", page.PROPOSED_LIMIT, {
      sampleRateHz: null,
      sampleIntervalS: null,
      startTime: null,
      timeColumn: "t",
      channel: "x",
      unit: "V",
      stop: 8000,
    });
    await page.computeFull();
    const saved = page.saveSessionBytes();
    document.getElementById("time-column").value = "";
    const opened = await page.openSessionBytes(saved);
    const restored = document.getElementById("time-column").value;
    return {
      pass:
        opened.manifest.schema === "speckit-session-spike/1" &&
        opened.manifest.signals[0].time_column === "t" &&
        opened.manifest.signals[0].rate_origin === "timestamps" &&
        restored === "t",
      schema: opened.manifest.schema,
      time_column: opened.manifest.signals[0].time_column,
      restored_time_column: restored,
    };
  });

  await runCase(report, "npy_interval_start_reopen", async () => {
    const bytes = writeNpyF64(seededRandom(8000, 17));
    document.getElementById("sample-rate").value = "";
    document.getElementById("sample-interval").value = "0.05";
    document.getElementById("start-time").value = "1.25";
    const inspection = await page.importBytes(bytes, "interval.npy", "npy", page.PROPOSED_LIMIT, {
      sampleRateHz: null,
      sampleIntervalS: 0.05,
      startTime: { kind: "seconds", value: 1.25 },
      timeColumn: "",
      channel: "",
      unit: "V",
      stop: 8000,
    });
    await page.computeFull();
    const saved = page.saveSessionBytes();
    const opened = await page.openSessionBytes(saved);
    const signal = opened.manifest.signals[0];
    return {
      pass:
        inspection.rate_origin === "interval" &&
        inspection.sample_rate_hz === 1 / 0.05 &&
        signal.rate_origin === "interval" &&
        signal.sample_interval_s === 0.05 &&
        signal.sample_rate_hz === 1 / 0.05 &&
        signal.start_time &&
        signal.start_time.kind === "seconds" &&
        signal.start_time.value === 1.25 &&
        document.getElementById("sample-interval").value === "0.05" &&
        document.getElementById("start-time").value === "1.25",
      rate_origin: signal.rate_origin,
      sample_interval_s: signal.sample_interval_s,
      sample_rate_hz: signal.sample_rate_hz,
      start_time: signal.start_time,
      restored_interval: document.getElementById("sample-interval").value,
      restored_start: document.getElementById("start-time").value,
    };
  });

  await runCase(report, "csv_channel_change_keeps_timestamps", async () => {
    const rows = ["t,x,y"];
    const values = seededRandom(8000, 31);
    for (let i = 0; i < values.length; i += 1) {
      rows.push(`${(i / 20).toFixed(2)},${values[i]},${values[i] * 0.5}`);
    }
    const csv = new TextEncoder().encode(rows.join("\n") + "\n");
    document.getElementById("sample-rate").value = "";
    document.getElementById("sample-interval").value = "";
    await page.importBytes(csv, "channels.csv", "csv", page.PROPOSED_LIMIT, {
      sampleRateHz: null,
      sampleIntervalS: null,
      startTime: null,
      timeColumn: "t",
      channel: "x",
      unit: "V",
      stop: 8000,
    });
    await page.computeFull();
    document.getElementById("channel").value = "y";
    document.getElementById("channel").dispatchEvent(new Event("change"));
    const origin = page.state.draft.rateOrigin;
    const timeColumn = page.state.draft.timeColumn;
    const status = page.state.resultStatus;
    let replayError = null;
    try {
      await page.replayOpened();
    } catch (err) {
      replayError = String(err.message || err);
    }
    let saveError = null;
    try {
      page.saveSessionBytes();
    } catch (err) {
      saveError = String(err.message || err);
    }
    return {
      pass:
        origin === "timestamps" &&
        timeColumn === "t" &&
        page.state.draft.channel === "y" &&
        status === "previous" &&
        Boolean(saveError) &&
        document.getElementById("sample-rate").value === "",
      rate_origin: origin,
      time_column: timeColumn,
      channel: page.state.draft.channel,
      result_status: status,
      save_error: saveError,
      replay_error: replayError,
      shown_rate: document.getElementById("sample-rate").value,
    };
  });

  await runCase(report, "csv_interval_after_timestamps", async () => {
    const rows = ["t,x"];
    const values = seededRandom(8000, 37);
    for (let i = 0; i < values.length; i += 1) {
      rows.push(`${(i / 20).toFixed(2)},${values[i]}`);
    }
    const csv = new TextEncoder().encode(rows.join("\n") + "\n");
    document.getElementById("sample-rate").value = "";
    await page.importBytes(csv, "interval-after.csv", "csv", page.PROPOSED_LIMIT, {
      sampleRateHz: null,
      sampleIntervalS: null,
      startTime: null,
      timeColumn: "t",
      channel: "x",
      unit: "V",
      stop: 8000,
    });
    document.getElementById("sample-interval").value = "0.05";
    let error = null;
    try {
      document.getElementById("sample-interval").dispatchEvent(new Event("change"));
    } catch (err) {
      error = String(err.message || err);
    }
    return {
      pass:
        !error &&
        page.state.draft.rateOrigin === "interval" &&
        page.state.draft.sampleIntervalS === 0.05 &&
        page.state.draft.timeColumn === "t" &&
        document.getElementById("sample-rate").value === "",
      error,
      rate_origin: page.state.draft.rateOrigin,
      sample_interval_s: page.state.draft.sampleIntervalS,
      shown_rate: document.getElementById("sample-rate").value,
    };
  });

  await runCase(report, "wav_edit_keeps_file_origin", async () => {
    const left = new Int16Array(8000);
    const right = new Int16Array(8000);
    for (let i = 0; i < 8000; i += 1) {
      left[i] = (i % 200) - 100;
      right[i] = 50 - (i % 100);
    }
    const wav = writeWavPcm16(8000, [left, right]);
    document.getElementById("sample-rate").value = "";
    const inspection = await page.importBytes(wav, "stereo.wav", "wav", page.PROPOSED_LIMIT, {
      sampleRateHz: null,
      sampleIntervalS: null,
      startTime: null,
      timeColumn: "",
      channel: "0",
      unit: "V",
      stop: 8000,
    });
    document.getElementById("channel").value = "1";
    document.getElementById("channel").dispatchEvent(new Event("change"));
    return {
      pass:
        inspection.rate_origin === "file" &&
        page.state.draft.rateOrigin === "file" &&
        page.state.draft.channel === "1" &&
        page.state.draft.sampleRateHz === 8000 &&
        document.getElementById("sample-rate").value === "",
      import_origin: inspection.rate_origin,
      rate_origin: page.state.draft.rateOrigin,
      channel: page.state.draft.channel,
      shown_rate: document.getElementById("sample-rate").value,
    };
  });

  await runCase(report, "wav_import_drops_leftover_interval_and_time_column", async () => {
    const rows = ["t,x"];
    const values = seededRandom(8000, 47);
    for (let i = 0; i < values.length; i += 1) {
      rows.push(`${(i / 20).toFixed(2)},${values[i]}`);
    }
    const csv = new TextEncoder().encode(rows.join("\n") + "\n");
    await page.importBytes(csv, "leftover.csv", "csv", page.PROPOSED_LIMIT, {
      sampleRateHz: null,
      sampleIntervalS: null,
      startTime: null,
      timeColumn: "t",
      channel: "x",
      unit: "V",
      stop: 8000,
    });
    document.getElementById("sample-interval").value = "0.001";
    document.getElementById("start-time").value = "0.5";
    const left = new Int16Array(8000);
    for (let i = 0; i < 8000; i += 1) left[i] = (i % 200) - 100;
    const wav = writeWavPcm16(8000, [left]);
    const inspection = await page.importBytes(wav, "leftover.wav", "wav", page.PROPOSED_LIMIT, {
      unit: "V",
      channel: "",
      stop: 8000,
    });
    await page.computeFull();
    const saved = page.saveSessionBytes();
    const opened = await page.openSessionBytes(saved);
    const signal = opened.manifest.signals[0];
    return {
      pass:
        inspection.rate_origin === "file" &&
        page.state.draft.timeColumn === "" &&
        page.state.draft.sampleIntervalS == null &&
        document.getElementById("time-column").value === "" &&
        document.getElementById("sample-interval").value === "" &&
        signal.rate_origin === "file" &&
        signal.time_column == null &&
        signal.sample_interval_s == null &&
        signal.start_time != null &&
        signal.start_time.kind === "seconds" &&
        signal.start_time.value === 0.5,
      rate_origin: inspection.rate_origin,
      draft_time_column: page.state.draft.timeColumn,
      draft_interval: page.state.draft.sampleIntervalS,
      shown_time_column: document.getElementById("time-column").value,
      shown_interval: document.getElementById("sample-interval").value,
      saved_time_column: signal.time_column,
      saved_interval: signal.sample_interval_s,
      saved_start: signal.start_time,
    };
  });

  await runCase(report, "npy_import_drops_leftover_time_column", async () => {
    const rows = ["t,x"];
    const values = seededRandom(8000, 53);
    for (let i = 0; i < values.length; i += 1) {
      rows.push(`${(i / 20).toFixed(2)},${values[i]}`);
    }
    const csv = new TextEncoder().encode(rows.join("\n") + "\n");
    await page.importBytes(csv, "npy-leftover.csv", "csv", page.PROPOSED_LIMIT, {
      sampleRateHz: null,
      sampleIntervalS: null,
      startTime: null,
      timeColumn: "t",
      channel: "x",
      unit: "V",
      stop: 8000,
    });
    const inspection = await page.importBytes(
      fixture,
      "fixture.npy",
      "npy",
      page.PROPOSED_LIMIT,
      { sampleRateHz: 20, unit: "V", channel: "", stop: 8000 }
    );
    await page.computeFull();
    const saved = page.saveSessionBytes();
    const opened = await page.openSessionBytes(saved);
    const signal = opened.manifest.signals[0];
    return {
      pass:
        inspection.format === "npy" &&
        page.state.draft.timeColumn === "" &&
        document.getElementById("time-column").value === "" &&
        signal.time_column == null &&
        signal.rate_origin === "user",
      format: inspection.format,
      draft_time_column: page.state.draft.timeColumn,
      shown_time_column: document.getElementById("time-column").value,
      saved_time_column: signal.time_column,
      rate_origin: signal.rate_origin,
    };
  });

  await runCase(report, "opened_csv_channel_change_keeps_timestamps", async () => {
    const rows = ["t,x,y"];
    const values = seededRandom(8000, 41);
    for (let i = 0; i < values.length; i += 1) {
      rows.push(`${(i / 20).toFixed(2)},${values[i]},${values[i] * 0.25}`);
    }
    const csv = new TextEncoder().encode(rows.join("\n") + "\n");
    await page.importBytes(csv, "opened-channels.csv", "csv", page.PROPOSED_LIMIT, {
      sampleRateHz: null,
      sampleIntervalS: null,
      startTime: null,
      timeColumn: "t",
      channel: "x",
      unit: "V",
      stop: 8000,
    });
    await page.computeFull();
    const saved = page.saveSessionBytes();
    await page.openSessionBytes(saved);
    document.getElementById("channel").value = "y";
    document.getElementById("channel").dispatchEvent(new Event("change"));
    let replayError = null;
    try {
      await page.replayOpened();
    } catch (err) {
      replayError = String(err.message || err);
    }
    return {
      pass:
        page.state.draft.rateOrigin === "timestamps" &&
        page.state.draft.timeColumn === "t" &&
        page.state.draft.channel === "y" &&
        Boolean(replayError) &&
        replayError.includes("open the session again") &&
        document.getElementById("sample-rate").value === "",
      rate_origin: page.state.draft.rateOrigin,
      time_column: page.state.draft.timeColumn,
      channel: page.state.draft.channel,
      replay_error: replayError,
      shown_rate: document.getElementById("sample-rate").value,
    };
  });

  await runCase(report, "malformed_start_time_refused_at_import", async () => {
    const bytes = writeNpyF64(seededRandom(128, 43));
    document.getElementById("sample-rate").value = "20";
    document.getElementById("start-time").value = "2026-12-27T17:57:00";
    let error = null;
    try {
      await page.importBytes(bytes, "bad-start.npy", "npy", page.PROPOSED_LIMIT, {
        sampleRateHz: 20,
        sampleIntervalS: null,
        startTime: { kind: "timestamp", value: "2026-12-27T17:57:00" },
        timeColumn: "",
        channel: "",
        unit: "V",
        stop: 128,
      });
    } catch (err) {
      error = String(err.message || err);
    }
    return {
      pass: Boolean(error) && /RFC 3339|start time/i.test(error),
      error,
    };
  });

  await runCase(report, "invalid_start_edit_keeps_result", async () => {
    await page.importBytes(fixture, "fixture.npy", "npy", page.PROPOSED_LIMIT, fixtureOptions());
    await page.computeFull();
    const beforeDraft = {
      startTime: page.state.draft.startTime,
      unit: page.state.draft.unit,
      revision: page.state.revision,
    };
    const accepted = page.state.accepted;
    document.getElementById("start-time").value = "not-a-time";
    let error = null;
    try {
      page.onDraftFieldChange();
    } catch (err) {
      error = String(err.message || err);
    }
    return {
      pass:
        Boolean(error) &&
        /RFC 3339|start time/i.test(error) &&
        page.state.draft.startTime === beforeDraft.startTime &&
        page.state.draft.unit === beforeDraft.unit &&
        page.state.revision === beforeDraft.revision &&
        page.state.accepted === accepted &&
        page.state.resultStatus === "current",
      error,
      draft_start: page.state.draft.startTime,
      result_status: page.state.resultStatus,
      revision: page.state.revision,
    };
  });

  await runCase(report, "time_column_and_start_refused_on_edit", async () => {
    const rows = ["t,x"];
    const values = seededRandom(8000, 47);
    for (let i = 0; i < values.length; i += 1) {
      rows.push(`${(i / 20).toFixed(2)},${values[i]}`);
    }
    const csv = new TextEncoder().encode(rows.join("\n") + "\n");
    await page.importBytes(csv, "edit-start.csv", "csv", page.PROPOSED_LIMIT, {
      sampleRateHz: null,
      sampleIntervalS: null,
      startTime: null,
      timeColumn: "t",
      channel: "x",
      unit: "V",
      stop: 8000,
    });
    await page.computeFull();
    const accepted = page.state.accepted;
    const beforeStart = page.state.draft.startTime;
    document.getElementById("start-time").value = "1.25";
    let error = null;
    try {
      page.onDraftFieldChange();
    } catch (err) {
      error = String(err.message || err);
    }
    return {
      pass:
        Boolean(error) &&
        /time column/i.test(error) &&
        page.state.draft.startTime === beforeStart &&
        page.state.accepted === accepted &&
        page.state.resultStatus === "current",
      error,
      draft_start: page.state.draft.startTime,
      result_status: page.state.resultStatus,
    };
  });

  await runCase(report, "failed_open_keeps_session", async () => {
    await page.importBytes(fixture, "fixture.npy", "npy", page.PROPOSED_LIMIT, fixtureOptions());
    await page.computeFull();
    const before = page.saveSessionBytes();
    let error = null;
    try {
      await page.openSessionBytes(await fetchBytes("./unsupported-schema.speckitsession"));
    } catch (err) {
      error = String(err.message || err);
    }
    const after = page.saveSessionBytes();
    return {
      pass: Boolean(error) && bytesEqual(after, before),
      error,
      saved_before: before.byteLength,
      saved_after: after.byteLength,
    };
  });

  await runCase(report, "replay_after_import", async () => {
    // Same length as the fixture, so the plan digest alone cannot tell them apart.
    const other = writeNpyF64(seededRandom(8000, 23));
    await page.openSessionBytes(await fetchBytes("./native-gain.speckitsession"));
    await page.importBytes(other, "other.npy", "npy", page.PROPOSED_LIMIT, fixtureOptions());
    const status = page.state.resultStatus;
    const shownSource = document.getElementById("source-label").textContent;
    let error = null;
    try {
      await page.replayOpened();
    } catch (err) {
      error = String(err.message || err);
    }
    return {
      pass:
        Boolean(error) &&
        error.includes("open the session again") &&
        status === "previous" &&
        shownSource === "fixture.npy" &&
        page.state.accepted === null,
      error,
      result_status: status,
      shown_source: shownSource,
    };
  });

  await runCase(report, "historical_result", async () => {
    const { write_session_bytes } = await import("./pkg/spike_web.js");
    const opened = await page.openSessionBytes(await fetchBytes("./native-gain.speckitsession"));
    const manifest = structuredClone(opened.manifest);
    const analysis = manifest.analyses[0];
    analysis.engine.versions.numpy = "0.0.0";
    const names = Object.keys(opened.arrays);
    const changed = write_session_bytes(
      JSON.stringify(manifest),
      manifest.sources[0].id,
      opened.sourceBytes,
      analysis.id,
      names,
      names.map((name) => opened.arrays[name])
    );
    await page.openSessionBytes(changed);
    let error = null;
    try {
      await page.replayOpened();
    } catch (err) {
      error = String(err.message || err);
    }
    const digest = document.getElementById("digest-label").textContent;
    const note = document.getElementById("historical-label").textContent;
    return {
      pass:
        Boolean(error) &&
        error.includes("0.0.0") &&
        page.state.resultStatus === "historical" &&
        digest === EXPECTED_DIGEST &&
        note.includes("historical"),
      error,
      result_status: page.state.resultStatus,
      shown_digest: digest,
      note,
    };
  });

  await runCase(report, "open_during_compute", async () => {
    const session = await fetchBytes("./native-numpy.speckitsession");
    await page.openSessionBytes(session);
    const long = writeNpyF64(seededRandom(1000000, 29));
    await page.importBytes(long, "long.npy", "npy", page.PROPOSED_LIMIT, {
      sampleRateHz: 20,
      sampleIntervalS: null,
      startTime: null,
      stop: 1000000,
    });
    const old = page
      .engineCall("full", "compute", {}, 300000, page.DEST, page.state.draft)
      .then(
        () => "accepted",
        (err) => String(err.message || err)
      );
    await new Promise((resolve) => setTimeout(resolve, 100));
    await page.openSessionBytes(session);
    const replay = await page.replayOpened();
    const oldOutcome = await old;
    const parity = parityAgainst(replay.arrays, native);
    return {
      pass: parity.pass && oldOutcome !== "accepted",
      old_request: oldOutcome,
      parity,
    };
  });

  await runCase(report, "import_form", async () => {
    const input = document.getElementById("record-file");
    const rate = document.getElementById("sample-rate");
    const choose = (n, name) => {
      const files = new DataTransfer();
      files.items.add(new File([writeNpyF64(seededRandom(n, n))], name));
      input.files = files.files;
    };
    document.getElementById("time-column").value = "";
    document.getElementById("channel").value = "";
    document.getElementById("sample-interval").value = "";
    document.getElementById("start-time").value = "";
    choose(8000, "short.npy");
    rate.value = "20";
    document.getElementById("unit").value = "V";
    await page.onImport();
    choose(9000, "longer.npy");
    await page.onImport();
    const stop = page.state.draft.stop;
    rate.value = "";
    let error = null;
    try {
      await page.onImport();
    } catch (err) {
      error = String(err.message || err);
    }
    const markup = await (await fetch("./index.html", { cache: "no-store" })).text();
    const blank = new DOMParser().parseFromString(markup, "text/html");
    const defaults = {
      sample_rate: blank.getElementById("sample-rate").getAttribute("value") || "",
      unit: blank.getElementById("unit").getAttribute("value") || "",
    };
    input.value = "";
    return {
      pass:
        stop === 9000 &&
        Boolean(error) &&
        error.includes("sample rate") &&
        defaults.sample_rate === "" &&
        defaults.unit === "",
      stop_after_longer_import: stop,
      blank_rate_error: error,
      form_defaults: defaults,
    };
  });

  await runCase(report, "cancel_late_reply", async () => {
    const longNpy = writeNpyF64(seededRandom(4000000, 3));
    await page.importBytes(longNpy, "long.npy", "npy", page.PROPOSED_LIMIT, {
      sampleRateHz: 20,
      sampleIntervalS: null,
      startTime: null,
      stop: 4000000,
    });
    const pending = page.engineCall("full", "compute", {}, 300000, page.DEST, page.state.draft);
    await new Promise((resolve) => setTimeout(resolve, 200));
    page.state.ledger.cancel();
    let late = null;
    try {
      const reply = await pending;
      late = { accepted: true, reply_id: reply.id };
    } catch (err) {
      late = {
        accepted: false,
        reason: err.rejection || String(err.message || err),
      };
    }
    return {
      pass: late.accepted === false && String(late.reason).includes("cancelled"),
      late_reply: late,
    };
  });

  await runCase(report, "cancel_terminate", async () => {
    const fixtureArrays = computed.result.arrays;
    const longNpy = writeNpyF64(seededRandom(4000000, 5));
    await page.importBytes(longNpy, "long2.npy", "npy", page.PROPOSED_LIMIT, {
      sampleRateHz: 20,
      sampleIntervalS: null,
      startTime: null,
      stop: 4000000,
    });
    const pending = page.engineCall("full", "compute", {}, 300000, page.DEST, page.state.draft);
    await new Promise((resolve) => setTimeout(resolve, 200));
    const t0 = performance.now();
    const cancelled = pending.then(
      () => ({ settled: "resolved" }),
      (err) => ({ settled: "rejected", error: String(err.message || err) })
    );
    await page.cancelWork();
    const settled = await Promise.race([
      cancelled,
      new Promise((resolve) => setTimeout(() => resolve({ settled: "timeout" }), 2000)),
    ]);
    const restart_ms = performance.now() - t0;
    await page.importBytes(fixture, "fixture.npy", "npy", page.PROPOSED_LIMIT, fixtureOptions());
    const recomputed = await page.computeFull();
    report.timings = { ...(report.timings || {}), restart_ms };
    return {
      pass:
        settled.settled === "rejected" &&
        String(settled.error).includes("cancelled") &&
        sameArrays(recomputed.result.arrays, fixtureArrays) &&
        recomputed.result.backend === "numpy_fallback",
      pending_wait: settled,
      restart_ms,
      arrays_identical: sameArrays(recomputed.result.arrays, fixtureArrays),
      backend_label: page.backendLabel(recomputed.result.backend),
    };
  });

  await runCase(report, "limits", async () => {
    const limitResults = {};
    for (const n of [8388607, 8388608, 8388609]) {
      const bytes = writeNpyF64(new Float64Array(n));
      try {
        const info = JSON.parse(
          (await import("./pkg/spike_web.js")).inspect_bytes(
            bytes,
            "npy",
            BigInt(page.PROPOSED_LIMIT),
            JSON.stringify({ sample_rate_hz: 20, time_column: null, csv_header: "detect" })
          )
        );
        page.noteHostHeap();
        let decoded = null;
        if (n <= 8388608) {
          decoded = (await import("./pkg/spike_web.js")).decode_channel_values(
            bytes,
            "npy",
            "",
            BigInt(page.PROPOSED_LIMIT),
            JSON.stringify({ sample_rate_hz: 20, time_column: null, csv_header: "detect" })
          );
          page.noteHostHeap();
        }
        limitResults[n] = {
          accepted: true,
          decoded_value_count: info.decoded_value_count,
          decoded_length: decoded ? decoded.length : null,
        };
      } catch (err) {
        limitResults[n] = { accepted: false, error: String(err.message || err) };
      }
    }
    const csvLimit = 5;
    const csvBytes = new TextEncoder().encode("t,x\n0.0,1.0\n0.05,2.0\n0.10,3.0\n");
    let csvOutcome;
    try {
      (await import("./pkg/spike_web.js")).inspect_bytes(
        csvBytes,
        "csv",
        BigInt(csvLimit),
        JSON.stringify({ sample_rate_hz: null, time_column: "t", csv_header: "present" })
      );
      csvOutcome = { accepted: true };
    } catch (err) {
      csvOutcome = { accepted: false, error: String(err.message || err) };
    }
    return {
      npy: limitResults,
      csv_injected_limit: csvLimit,
      csv_rows: 3,
      csv_values_counting_time: 6,
      csv: csvOutcome,
      pass:
        limitResults[8388607].accepted === true &&
        limitResults[8388608].accepted === true &&
        limitResults[8388609].accepted === false &&
        String(limitResults[8388609].error).includes("8388609") &&
        String(limitResults[8388609].error).includes("8388608") &&
        csvOutcome.accepted === false &&
        String(csvOutcome.error).includes("6") &&
        String(csvOutcome.error).includes("5"),
    };
  });

  await runCase(report, "bad_archives", async () => {
    await page.importBytes(fixture, "fixture.npy", "npy", page.PROPOSED_LIMIT, fixtureOptions());
    await page.computeFull();
    const saved = page.saveSessionBytes();
    const corrupt = saved.slice();
    corrupt[Math.floor(corrupt.length / 2)] ^= 0xff;
    let corruptError = null;
    try {
      await page.openSessionBytes(corrupt);
    } catch (err) {
      corruptError = String(err.message || err);
    }
    const stillWorks = page.saveSessionBytes();
    let schemaError = null;
    try {
      await page.openSessionBytes(await fetchBytes("./unsupported-schema.speckitsession"));
    } catch (err) {
      schemaError = String(err.message || err);
    }
    const stillWorks2 = page.saveSessionBytes();
    return {
      pass: Boolean(corruptError) && Boolean(schemaError) && stillWorks.byteLength > 0 && stillWorks2.byteLength > 0,
      corrupt_error: corruptError,
      schema_error: schemaError,
    };
  });

  await runCase(report, "large_record", async () => {
    const n = 8388608;
    const values = seededRandom(n, 19);
    const bytes = writeNpyF64(values);
    const steps = {};
    let stage = "import";
    try {
      let t0 = performance.now();
      await page.importBytes(bytes, "large.npy", "npy", page.PROPOSED_LIMIT, {
        sampleRateHz: 20,
        sampleIntervalS: null,
        startTime: null,
        stop: n,
      });
      steps.import_ms = performance.now() - t0;
      steps.host_after_import = page.noteHostHeap();
      stage = "compute";
      t0 = performance.now();
      const large = await page.computeFull();
      steps.compute_ms = performance.now() - t0;
      steps.pyodide_after_compute = page.state.heapPeakPyodide;
      steps.host_after_compute = page.noteHostHeap();
      steps.digest = large.result.plan_digest;
      steps.bins = large.result.arrays.f.length;
      stage = "render";
      t0 = performance.now();
      await page.renderCurrent(2);
      steps.render_ms = performance.now() - t0;
      stage = "save";
      t0 = performance.now();
      const saved = page.saveSessionBytes();
      steps.save_ms = performance.now() - t0;
      steps.session_bytes = saved.byteLength;
      stage = "reopen";
      t0 = performance.now();
      await page.openSessionBytes(saved);
      steps.reopen_ms = performance.now() - t0;
      stage = "replay";
      t0 = performance.now();
      const replay = await page.replayOpened();
      steps.replay_ms = performance.now() - t0;
      report.memory = {
        fixture: report.checks.fixture_memory,
        largest_accepted: {
          n,
          seed: 19,
          steps,
          host_peak_bytes: page.state.heapPeakHost,
          pyodide_peak_bytes: page.state.heapPeakPyodide,
        },
      };
      return {
        pass: sameArrays(replay.arrays, large.result.arrays),
        stage: "done",
        steps,
        host_peak_bytes: page.state.heapPeakHost,
        pyodide_peak_bytes: page.state.heapPeakPyodide,
      };
    } catch (err) {
      report.memory = {
        fixture: report.checks.fixture_memory,
        largest_accepted: {
          n,
          seed: 19,
          failed_stage: stage,
          steps,
          error: String(err.message || err),
          host_peak_bytes: page.state.heapPeakHost,
          pyodide_peak_bytes: page.state.heapPeakPyodide,
        },
      };
      return {
        pass: false,
        failed_stage: stage,
        steps,
        error: String(err.message || err),
      };
    }
  });

  report.outcome = report.failed_cases.length ? "failed" : "done";
  report.finished_at = new Date().toISOString();
  page.setStatus(
    report.failed_cases.length
      ? `Scripted check failed: ${report.failed_cases.join(", ")}`
      : "Scripted check done."
  );
  await postReport(report);
  return report;
}

function concatBytes(parts) {
  const total = parts.reduce((sum, part) => sum + part.byteLength, 0);
  const out = new Uint8Array(total);
  let offset = 0;
  for (const part of parts) {
    out.set(part, offset);
    offset += part.byteLength;
  }
  return out;
}
