import init, {
  OpenedSession,
  RequestLedger,
  compare_engine_pins,
  decode_channel_values,
  host_heap_bytes,
  inspect_bytes,
  is_rfc3339,
  render_pdf,
  render_png,
  render_svg,
  request_schema,
  verify_linked_source,
  write_session_bytes,
} from "./pkg/spike_web.js";

const PROPOSED_LIMIT = 8388608;
const SESSION_MEMBER_LIMIT = 268435456;
const SESSION_TOTAL_LIMIT = 536870912;
const DEST = "spectrum";
const SETTINGS = {
  Jdes: 40,
  Kdes: 10,
  win: "kaiser",
  psll: 200,
  order: 0,
  olap: 0.5,
  scheduler: "vectorized_ltf",
};
const UNCERTAINTY = { kind: "analytic", sigma: 1 };

const statusEl = document.getElementById("status");
const errorEl = document.getElementById("error");
const backendEl = document.getElementById("backend-label");
const unitEl = document.getElementById("unit-label");
const asdUnitEl = document.getElementById("asd-unit-label");
const digestEl = document.getElementById("digest-label");
const sourceEl = document.getElementById("source-label");
const historicalEl = document.getElementById("historical-label");
const figureEl = document.getElementById("figure");
const arrayBody = document.getElementById("array-body");

const state = {
  hostReady: false,
  ledger: null,
  schema: "",
  revision: 0,
  worker: null,
  engine: null,
  draft: emptyDraft(),
  accepted: null,
  opened: null,
  resultStatus: "none",
  layoutText: "",
  defaultLayoutText: "",
  fontBytes: null,
  fontId: "body",
  figureUrl: null,
  lastPng: null,
  lastSvg: null,
  lastPdf: null,
  valueLimit: PROPOSED_LIMIT,
  heapPeakHost: 0,
  heapPeakPyodide: 0,
  pendingRejects: new Set(),
  cold_start_ms: null,
};

function emptyDraft() {
  return {
    sourceBytes: null,
    sourceName: "",
    sourceFormat: "",
    channel: "",
    timeColumn: "",
    sampleIntervalS: null,
    startTime: null,
    inspection: null,
    samples: null,
    sampleRateHz: 20,
    userRateHz: null,
    rateOrigin: "user",
    unit: "V",
    gain: 1,
    offset: 0,
    start: 0,
    stop: 0,
    settings: { ...SETTINGS },
    uncertainty: { ...UNCERTAINTY },
    repairs: [],
  };
}

function setStatus(text) {
  statusEl.textContent = text;
}

function setError(text) {
  errorEl.textContent = text || "";
}

function asNumber(value) {
  return typeof value === "bigint" ? Number(value) : value;
}

function backendLabel(backend) {
  if (backend === "numpy_fallback") return "NumPy fallback";
  if (backend === "serial_numba") return "Serial Numba";
  if (backend === "numba") return "Numba";
  return backend || "none";
}

function noteHostHeap() {
  const bytes = asNumber(host_heap_bytes());
  if (bytes > state.heapPeakHost) state.heapPeakHost = bytes;
  return bytes;
}

function notePyHeap(bytes) {
  if (bytes && bytes > state.heapPeakPyodide) state.heapPeakPyodide = bytes;
}

function formatFromName(name) {
  const lower = name.toLowerCase();
  if (lower.endsWith(".npy")) return "npy";
  if (lower.endsWith(".npz")) return "npz";
  if (lower.endsWith(".csv")) return "csv";
  if (lower.endsWith(".tsv")) return "tsv";
  if (lower.endsWith(".wav")) return "wav";
  throw new Error(`unsupported file name '${name}'`);
}

function numberField(id) {
  const text = document.getElementById(id).value.trim();
  const value = Number(text);
  return text !== "" && Number.isFinite(value) ? value : null;
}

function parseStartTime(text) {
  const trimmed = text.trim();
  if (!trimmed) return null;
  if (/^[+-]?(?:\d+\.?\d*|\.\d+)(?:[eE][+-]?\d+)?$/.test(trimmed)) {
    const value = Number(trimmed);
    if (Number.isFinite(value)) return { kind: "seconds", value };
  }
  return { kind: "timestamp", value: trimmed };
}

function requireStartTime(startTime) {
  if (startTime == null) return null;
  if (startTime.kind === "seconds") {
    if (!Number.isFinite(startTime.value)) {
      throw new Error("start time seconds must be a finite number");
    }
    return startTime;
  }
  if (startTime.kind === "timestamp") {
    if (!is_rfc3339(startTime.value || "")) {
      throw new Error(
        "start time must be a finite number of seconds or an RFC 3339 timestamp with Z or a numeric offset"
      );
    }
    return startTime;
  }
  throw new Error(
    "start time must be a finite number of seconds or an RFC 3339 timestamp with Z or a numeric offset"
  );
}

function requireTimeFields(fields) {
  const startTime = requireStartTime(fields.startTime || null);
  if (fields.timeColumn && startTime) {
    throw new Error("a time column already gives the start time");
  }
  return startTime;
}

function userRateFromFields(fields) {
  return Number.isFinite(fields.sampleRateHz) ? fields.sampleRateHz : null;
}

function showDerivedRate(rateHz, origin) {
  const el = document.getElementById("derived-rate-label");
  if (!Number.isFinite(rateHz)) {
    el.textContent = "none";
    return;
  }
  el.textContent = origin ? `${rateHz} Hz (${origin})` : `${rateHz} Hz`;
}

function restoreDraftFields() {
  const draft = state.draft;
  document.getElementById("sample-rate").value =
    draft.userRateHz == null ? "" : String(draft.userRateHz);
  document.getElementById("sample-interval").value =
    draft.sampleIntervalS == null ? "" : String(draft.sampleIntervalS);
  document.getElementById("start-time").value = startTimeText(draft.startTime);
  document.getElementById("unit").value = draft.unit || "";
  document.getElementById("gain").value = String(draft.gain);
  document.getElementById("offset").value = String(draft.offset);
  document.getElementById("start").value = String(draft.start);
  document.getElementById("stop").value = draft.stop == null ? "" : String(draft.stop);
  if (draft.inspection) offerInspectionChoices(draft.inspection);
  document.getElementById("channel").value = draft.channel || "";
  document.getElementById("time-column").value = draft.timeColumn || "";
  showDerivedRate(draft.sampleRateHz, draft.rateOrigin);
}

function startTimeText(startTime) {
  if (!startTime) return "";
  if (startTime.kind === "seconds") return String(startTime.value);
  return startTime.value || "";
}

function readUiDraftFields() {
  return {
    sampleRateHz: numberField("sample-rate"),
    sampleIntervalS: numberField("sample-interval"),
    startTime: parseStartTime(document.getElementById("start-time").value),
    unit: document.getElementById("unit").value.trim(),
    gain: numberField("gain") ?? 1,
    offset: numberField("offset") ?? 0,
    start: numberField("start") ?? 0,
    stop: numberField("stop"),
    timeColumn: document.getElementById("time-column").value,
    channel: document.getElementById("channel").value,
  };
}

function fillSelect(select, values, selected) {
  const current = selected ?? select.value;
  select.replaceChildren();
  for (const value of values) {
    const option = document.createElement("option");
    option.value = value;
    option.textContent = value === "" ? (select.id === "channel" ? "1-D file" : "none") : value;
    select.appendChild(option);
  }
  if ([...select.options].some((option) => option.value === current)) {
    select.value = current;
  }
}

function offerInspectionChoices(inspection) {
  const names = inspection.channels
    .map((channel) => channel.name)
    .filter((name) => name != null);
  fillSelect(document.getElementById("time-column"), ["", ...names], state.draft.timeColumn);
  fillSelect(
    document.getElementById("channel"),
    names.length ? names : [""],
    state.draft.channel
  );
}

function dropUnusedTimeFields(format, fields) {
  if (format === "wav") {
    fields.timeColumn = "";
    fields.sampleIntervalS = null;
  } else if (format === "npy" || format === "npz") {
    fields.timeColumn = "";
  }
  return fields;
}

function optionsJson(format, fields) {
  const sampleRate = fields.sampleRateHz;
  const interval = fields.sampleIntervalS;
  const useInterval = Number.isFinite(interval);
  if (useInterval && Number.isFinite(sampleRate)) {
    throw new Error("supply a sample rate or a sample interval, not both");
  }
  return JSON.stringify({
    sample_rate_hz: !useInterval && Number.isFinite(sampleRate) ? sampleRate : null,
    sample_interval_s: useInterval ? interval : null,
    time_column: fields.timeColumn ? fields.timeColumn : null,
    csv_header: "detect",
  });
}

function decodeFieldsFromSignal(signal) {
  return {
    sampleRateHz: signal.rate_origin === "user" ? signal.sample_rate_hz : null,
    sampleIntervalS: signal.sample_interval_s,
    timeColumn: signal.time_column || "",
  };
}

function requireMatchingRate(inspection, stored) {
  if (inspection.sample_rate_hz !== stored) {
    throw new Error(
      `inspected sample rate ${inspection.sample_rate_hz} does not match the stored sample rate ${stored}`
    );
  }
}

function requestFromRecord(record) {
  return {
    start: record.start,
    stop: record.stop,
    gain: record.gain,
    offset: record.offset,
    sample_rate_hz: record.sampleRateHz,
    settings: record.settings,
    uncertainty: record.uncertainty,
    repairs: record.repairs || [],
  };
}

function markHistorical() {
  state.accepted = null;
  state.resultStatus = "historical";
  showVisibleResult();
}

function bumpRevision() {
  const next = asNumber(state.ledger.revision()) + 1;
  state.ledger.edit(BigInt(next));
  state.revision = next;
  if (state.accepted || state.opened) {
    state.resultStatus = "previous";
    showVisibleResult();
  }
}

function startWorker() {
  return new Worker(new URL("./worker.mjs", window.location.href), { type: "module" });
}

function waitFor(worker, predicate, timeoutMs) {
  return new Promise((resolve, reject) => {
    const timer = setTimeout(() => {
      cleanup();
      reject(new Error("timeout waiting for worker"));
    }, timeoutMs);
    function onMessage(event) {
      const data = event.data || {};
      if (data.type === "error" && (data.id == null || predicate(data))) {
        cleanup();
        reject(new Error(data.error || "worker error"));
        return;
      }
      if (predicate(data)) {
        cleanup();
        resolve(data);
      }
    }
    function onError(event) {
      cleanup();
      reject(new Error(event.message || "worker onerror"));
    }
    function onCancel(reason) {
      cleanup();
      reject(reason instanceof Error ? reason : new Error(String(reason || "cancelled")));
    }
    function cleanup() {
      clearTimeout(timer);
      worker.removeEventListener("message", onMessage);
      worker.removeEventListener("error", onError);
      state.pendingRejects.delete(onCancel);
    }
    state.pendingRejects.add(onCancel);
    worker.addEventListener("message", onMessage);
    worker.addEventListener("error", onError);
  });
}

function settlePending(reason) {
  for (const reject of [...state.pendingRejects]) reject(reason);
}

async function bootWorker() {
  const worker = startWorker();
  const t0 = performance.now();
  worker.postMessage({ cmd: "boot" });
  const ready = await waitFor(worker, (data) => data.type === "ready", 180000);
  ready.cold_start_ms = performance.now() - t0;
  notePyHeap(ready.heap_bytes);
  state.worker = worker;
  state.engine = ready.engine;
  state.cold_start_ms = ready.cold_start_ms;
  return ready;
}

function replyEnvelope(reply) {
  return JSON.stringify({
    id: asNumber(reply.id),
    schema: reply.schema,
    revision: asNumber(reply.revision),
    destination: reply.destination,
    kind: reply.kind,
    backend: reply.backend,
  });
}

function acceptReply(reply) {
  return JSON.parse(state.ledger.accept(replyEnvelope(reply)));
}

async function engineCall(kind, cmd, extra, timeoutMs, destination, record) {
  const source = record || state.draft;
  if (!source.samples) throw new Error("import a record first");
  if (source.repairs && source.repairs.length) {
    throw new Error("this prototype cannot replay a repair");
  }
  const id = asNumber(state.ledger.issue(destination, kind));
  const revision = asNumber(state.ledger.revision());
  const samples = source.samples.slice();
  const payload = {
    cmd,
    id,
    schema: state.schema,
    revision,
    destination,
    kind,
    samples,
    request: { ...requestFromRecord(source), ...(extra || {}) },
  };
  state.worker.postMessage(payload, [samples.buffer]);
  const reply = await waitFor(
    state.worker,
    (data) => (data.type === "reply" || data.type === "error") && asNumber(data.id) === id,
    timeoutMs
  );
  notePyHeap(reply.heap_bytes);
  if (reply.type === "error") {
    throw new Error(reply.error);
  }
  if (!reply.engine || !reply.backend) {
    throw new Error("worker reply is missing the engine description");
  }
  state.engine = reply.engine;
  const outcome = acceptReply(reply);
  if (!outcome.accepted) {
    const err = new Error(`reply ${id} rejected: ${outcome.reason}`);
    err.rejection = outcome.reason;
    err.reply = reply;
    throw err;
  }
  return reply;
}

function nanPositions(arrays) {
  const out = {};
  for (const [name, values] of Object.entries(arrays)) {
    const idx = [];
    for (let i = 0; i < values.length; i += 1) {
      if (Number.isNaN(values[i])) idx.push(i);
    }
    if (idx.length) out[name] = idx;
  }
  return out;
}

function showArrays(arrays) {
  arrayBody.replaceChildren();
  const n = arrays.f.length;
  for (let i = 0; i < n; i += 1) {
    const tr = document.createElement("tr");
    const cells = [
      String(i),
      String(arrays.f[i]),
      String(arrays.asd[i]),
      String(arrays.asd_dev[i]),
      String(arrays.asd_emp_dev[i]),
      String(arrays.band_lower[i]),
      String(arrays.band_upper[i]),
      String(arrays.nu[i]),
      String(arrays.K[i]),
    ];
    for (const text of cells) {
      const td = document.createElement("td");
      td.textContent = text;
      tr.appendChild(td);
    }
    arrayBody.appendChild(tr);
  }
}

function arrayBundle(arrays) {
  const names = Object.keys(arrays);
  return { names, list: names.map((name) => arrays[name]) };
}

function figureMetadata(record) {
  return [
    ["Title", "SpecKit ASD"],
    ["backend", record.backend],
    ["plan_digest", record.plan_digest],
    ["schema", "speckit-session-spike/1"],
  ];
}

function visibleRecord() {
  // Opening a session clears the accepted result, so its saved arrays show.
  return state.accepted || state.opened?.display || null;
}

async function renderRecord(record, scale) {
  const { names, list } = arrayBundle(record.arrays);
  const metadata = JSON.stringify(figureMetadata(record));
  const layoutText = record.layoutText;
  const t0 = performance.now();
  const png = render_png(
    layoutText,
    names,
    list,
    state.fontId,
    state.fontBytes,
    metadata,
    scale
  );
  const render_ms = performance.now() - t0;
  const svg = render_svg(
    layoutText,
    names,
    list,
    state.fontId,
    state.fontBytes,
    metadata
  );
  const pdf = render_pdf(
    layoutText,
    names,
    list,
    state.fontId,
    state.fontBytes,
    metadata
  );
  noteHostHeap();
  state.lastPng = png;
  state.lastSvg = svg;
  state.lastPdf = pdf;
  if (state.figureUrl) URL.revokeObjectURL(state.figureUrl);
  state.figureUrl = URL.createObjectURL(new Blob([png], { type: "image/png" }));
  figureEl.src = state.figureUrl;
  return { png, svg, pdf, render_ms };
}

async function renderCurrent(scale) {
  const record = visibleRecord();
  if (!record) throw new Error("no result to render");
  return renderRecord(record, scale);
}

function showVisibleResult() {
  const record = visibleRecord();
  if (!record) {
    backendEl.textContent = "none";
    digestEl.textContent = "none";
    historicalEl.textContent = "";
    return;
  }
  backendEl.textContent = backendLabel(record.backend);
  digestEl.textContent = record.plan_digest || "none";
  unitEl.textContent = record.unit;
  asdUnitEl.textContent = `${record.unit}/√Hz`;
  sourceEl.textContent = record.sourceName;
  if (state.resultStatus === "previous") {
    historicalEl.textContent =
      "This result belongs to the previous input. Compute again before saving.";
  } else if (state.resultStatus === "saved") {
    historicalEl.textContent =
      "Saved arrays are shown. They have not been replayed yet.";
  } else if (state.resultStatus === "historical") {
    historicalEl.textContent =
      "Cached arrays are historical. Replay stopped before recomputing.";
  } else {
    historicalEl.textContent = "";
  }
  showArrays(record.arrays);
}

function chooseChannel(inspection, requested, timeColumn) {
  if (requested != null && requested !== "") return requested;
  const named = inspection.channels.filter((channel) => channel.name != null);
  if (named.length === 0) return "";
  if (named.length === 1 && !timeColumn) return named[0].name;
  const candidates = named.filter((channel) => channel.name !== timeColumn);
  if (candidates.length === 1) return candidates[0].name;
  throw new Error("choose a channel from the inspected columns");
}

async function importBytes(bytes, name, format, limit, options = {}) {
  if (!format) throw new Error("source format is required");
  const fields = {
    ...readUiDraftFields(),
    start: 0,
    stop: null,
    settings: { ...SETTINGS },
    uncertainty: { ...UNCERTAINTY },
    ...options,
  };
  if (!fields.unit) throw new Error("enter the signal unit");
  dropUnusedTimeFields(format, fields);
  fields.startTime = requireTimeFields(fields);
  const userRateHz = userRateFromFields(fields);
  const inspection = JSON.parse(
    inspect_bytes(bytes, format, BigInt(limit), optionsJson(format, fields))
  );
  noteHostHeap();
  offerInspectionChoices(inspection);
  const channel = chooseChannel(inspection, fields.channel, fields.timeColumn);
  const samples = decode_channel_values(
    bytes,
    format,
    channel,
    BigInt(limit),
    optionsJson(format, fields)
  );
  noteHostHeap();
  const stop = fields.stop == null ? samples.length : fields.stop;
  bumpRevision();
  state.draft = {
    sourceBytes: bytes,
    sourceName: name,
    sourceFormat: format,
    channel,
    timeColumn: fields.timeColumn || "",
    sampleIntervalS: Number.isFinite(fields.sampleIntervalS) ? fields.sampleIntervalS : null,
    startTime: fields.startTime || null,
    inspection,
    samples,
    sampleRateHz: inspection.sample_rate_hz,
    userRateHz,
    rateOrigin: inspection.rate_origin,
    unit: fields.unit,
    gain: fields.gain,
    offset: fields.offset,
    start: fields.start,
    stop,
    settings: fields.settings,
    uncertainty: fields.uncertainty,
    repairs: [],
  };
  document.getElementById("sample-rate").value =
    userRateHz == null ? "" : String(userRateHz);
  showDerivedRate(inspection.sample_rate_hz, inspection.rate_origin);
  document.getElementById("sample-interval").value =
    Number.isFinite(fields.sampleIntervalS) ? String(fields.sampleIntervalS) : "";
  document.getElementById("start-time").value = startTimeText(fields.startTime);
  document.getElementById("time-column").value = fields.timeColumn || "";
  document.getElementById("channel").value = channel;
  document.getElementById("unit").value = fields.unit;
  document.getElementById("gain").value = String(fields.gain);
  document.getElementById("offset").value = String(fields.offset);
  document.getElementById("start").value = String(fields.start);
  document.getElementById("stop").value = String(stop);
  setError("");
  setStatus(`Imported ${inspection.decoded_value_count} decoded values from ${name}.`);
  return inspection;
}

function freezeRecord(reply, draft) {
  return {
    sourceBytes: draft.sourceBytes,
    sha256: draft.inspection.sha256,
    sourceName: draft.sourceName,
    sourceFormat: draft.sourceFormat,
    channel: draft.channel,
    timeColumn: draft.timeColumn,
    sampleIntervalS: draft.sampleIntervalS,
    startTime: draft.startTime,
    sampleRateHz: draft.sampleRateHz,
    rateOrigin: draft.rateOrigin,
    unit: draft.unit,
    gain: draft.gain,
    offset: draft.offset,
    start: draft.start,
    stop: draft.stop,
    settings: { ...draft.settings },
    uncertainty: { ...draft.uncertainty },
    repairs: [...(draft.repairs || [])],
    engine: reply.engine,
    backend: reply.backend,
    plan_digest: reply.plan_digest,
    plan_L: reply.plan_L,
    arrays: reply.arrays,
    layoutText: state.defaultLayoutText,
    nSamples: draft.samples.length,
    inspection: draft.inspection,
  };
}

async function computeFull() {
  setStatus("Computing the spectrum.");
  const plan = await engineCall("preview", "plan", {}, 180000, "plan", state.draft);
  const reply = await engineCall("full", "compute", {}, 900000, DEST, state.draft);
  if (reply.plan_digest !== plan.plan_digest) {
    throw new Error("plan digest changed between preview and compute");
  }
  state.accepted = freezeRecord(reply, state.draft);
  state.opened = null;
  state.resultStatus = "current";
  showVisibleResult();
  await renderCurrent(2);
  setStatus("Full result is ready.");
  return { plan, result: state.accepted };
}

async function computeSingle() {
  if (!state.accepted || state.resultStatus !== "current") {
    throw new Error("compute a full result for the current input first");
  }
  const mid = Math.floor(state.accepted.arrays.f.length / 2);
  const frequency_hz = state.accepted.arrays.f[mid];
  const segment_length = state.accepted.plan_L[mid];
  const reply = await engineCall(
    "full",
    "single_bin",
    { frequency_hz, segment_length },
    180000,
    "single-bin",
    state.draft
  );
  state.single = {
    frequency_hz,
    segment_length,
    arrays: reply.arrays,
    backend: reply.backend,
    engine: reply.engine,
  };
  setStatus(`Single bin at ${frequency_hz} Hz with segment length ${segment_length}.`);
  return state.single;
}

function currentManifest(record) {
  const sourceId = "src-1";
  const analysisId = "an-1";
  const arraysMeta = {};
  for (const name of Object.keys(record.arrays)) {
    arraysMeta[name] = {
      member: `results/${analysisId}/${name}.npy`,
      len: record.arrays[name].length,
      sha256: "0".repeat(64),
    };
  }
  return {
    schema: "speckit-session-spike/1",
    session_id: "web-1",
    revision: state.revision,
    sources: [
      {
        id: sourceId,
        original_name: record.sourceName,
        format: record.sourceFormat,
        sha256: record.sha256,
        byte_len: record.sourceBytes.byteLength,
        storage: {
          kind: "embedded",
          member: `sources/${sourceId}/${record.sourceName}`,
        },
      },
    ],
    signals: [
      {
        id: "sig-1",
        source_id: sourceId,
        channel: record.channel === "" ? null : record.channel,
        n_samples: record.nSamples,
        sample_rate_hz: record.sampleRateHz,
        rate_origin: record.rateOrigin,
        time_column: record.timeColumn ? record.timeColumn : null,
        sample_interval_s: record.sampleIntervalS == null ? null : record.sampleIntervalS,
        start_time: record.startTime == null ? null : record.startTime,
        unit: record.unit,
        gain: record.gain,
        offset: record.offset,
        repairs: record.repairs || [],
      },
    ],
    selections: [
      {
        id: "sel-1",
        name: "all",
        start: record.start,
        stop: record.stop,
      },
    ],
    analyses: [
      {
        id: analysisId,
        signal_ids: ["sig-1"],
        selection_id: "sel-1",
        settings: record.settings,
        uncertainty: record.uncertainty,
        plan_digest: record.plan_digest,
        engine: record.engine,
        arrays: arraysMeta,
      },
    ],
    figures: [
      {
        id: "fig-1",
        analysis_id: analysisId,
        layout: JSON.parse(record.layoutText),
      },
    ],
  };
}

function saveSessionBytes() {
  if (!state.accepted || state.resultStatus !== "current") {
    throw new Error("save needs an accepted full result for the current input");
  }
  if (!state.ledger.can_export(DEST)) {
    throw new Error("export needs an accepted full result for this revision");
  }
  const record = state.accepted;
  const { names, list } = arrayBundle(record.arrays);
  const bytes = write_session_bytes(
    JSON.stringify(currentManifest(record)),
    "src-1",
    new Uint8Array(record.sourceBytes),
    "an-1",
    names,
    list
  );
  noteHostHeap();
  return bytes;
}

async function openSessionBytes(bytes) {
  const opened = OpenedSession.open(
    bytes,
    BigInt(SESSION_MEMBER_LIMIT),
    BigInt(SESSION_TOTAL_LIMIT)
  );
  noteHostHeap();
  try {
    const manifest = JSON.parse(opened.manifest_json());
    const source = manifest.sources[0];
    const signal = manifest.signals[0];
    const selection = manifest.selections[0];
    const analysis = manifest.analyses[0];
    const figure = manifest.figures[0];
    let sourceBytes = opened.source_bytes(source.id);
    if (source.storage.kind === "linked") {
      const linked = JSON.parse(
        verify_linked_source(JSON.stringify(source), new Uint8Array(), false)
      );
      throw new Error(`linked source is ${linked.status}; this prototype embeds sources`);
    }
    if (sourceBytes.byteLength !== source.byte_len) {
      throw new Error("embedded source length does not match the manifest");
    }
    const sourceCopy = sourceBytes.buffer.slice(
      sourceBytes.byteOffset,
      sourceBytes.byteOffset + sourceBytes.byteLength
    );
    const fields = decodeFieldsFromSignal(signal);
    const inspection = JSON.parse(
      inspect_bytes(
        new Uint8Array(sourceCopy),
        source.format,
        BigInt(state.valueLimit),
        optionsJson(source.format, fields)
      )
    );
    if (inspection.sha256 !== source.sha256) {
      throw new Error("source checksum does not match the manifest");
    }
    requireMatchingRate(inspection, signal.sample_rate_hz);
    const channel = signal.channel == null ? "" : signal.channel;
    const samples = decode_channel_values(
      new Uint8Array(sourceCopy),
      source.format,
      channel,
      BigInt(state.valueLimit),
      optionsJson(source.format, fields)
    );
    const names = opened.array_names(analysis.id);
    const arrays = {};
    for (const name of names) {
      arrays[name] = opened.array_values(analysis.id, name);
    }
    const layoutText = JSON.stringify(figure.layout);
    const display = {
      sourceBytes: new Uint8Array(sourceCopy),
      sha256: source.sha256,
      sourceName: source.original_name,
      sourceFormat: source.format,
      channel,
      timeColumn: fields.timeColumn,
      sampleIntervalS: signal.sample_interval_s,
      startTime: signal.start_time,
      sampleRateHz: signal.sample_rate_hz,
      rateOrigin: signal.rate_origin,
      unit: signal.unit,
      gain: signal.gain,
      offset: signal.offset,
      start: selection.start,
      stop: selection.stop,
      settings: analysis.settings,
      uncertainty: analysis.uncertainty,
      repairs: signal.repairs || [],
      engine: analysis.engine,
      backend: analysis.engine.backend,
      plan_digest: analysis.plan_digest,
      plan_L: [],
      arrays,
      layoutText,
      nSamples: signal.n_samples,
      inspection,
      samples,
    };
    state.opened = { manifest, sourceBytes: new Uint8Array(sourceCopy), arrays, display };
    state.draft = {
      sourceBytes: new Uint8Array(sourceCopy),
      sourceName: source.original_name,
      sourceFormat: source.format,
      channel,
      timeColumn: fields.timeColumn,
      sampleIntervalS: signal.sample_interval_s,
      startTime: signal.start_time,
      inspection,
      samples,
      sampleRateHz: signal.sample_rate_hz,
      userRateHz: signal.rate_origin === "user" ? signal.sample_rate_hz : null,
      rateOrigin: inspection.rate_origin,
      unit: signal.unit,
      gain: signal.gain,
      offset: signal.offset,
      start: selection.start,
      stop: selection.stop,
      settings: analysis.settings,
      uncertainty: analysis.uncertainty,
      repairs: signal.repairs || [],
    };
    state.accepted = null;
    state.layoutText = layoutText;
    // Keep the ledger, so a reply to an older request can never reuse an id.
    settlePending(new Error("cancelled: another session was opened"));
    const next = Math.max(asNumber(state.ledger.revision()), manifest.revision) + 1;
    state.ledger.edit(BigInt(next));
    state.revision = next;
    state.opened.revision = next;
    document.getElementById("sample-rate").value =
      signal.rate_origin === "user" ? String(signal.sample_rate_hz) : "";
    showDerivedRate(signal.sample_rate_hz, signal.rate_origin);
    document.getElementById("sample-interval").value =
      signal.sample_interval_s == null ? "" : String(signal.sample_interval_s);
    document.getElementById("start-time").value = startTimeText(signal.start_time);
    document.getElementById("unit").value = signal.unit;
    document.getElementById("gain").value = String(signal.gain);
    document.getElementById("offset").value = String(signal.offset);
    document.getElementById("start").value = String(selection.start);
    document.getElementById("stop").value = String(selection.stop);
    offerInspectionChoices(inspection);
    document.getElementById("channel").value = channel;
    document.getElementById("time-column").value = fields.timeColumn;
    sourceEl.textContent = source.original_name;
    if (names.length) {
      state.resultStatus = "saved";
      showVisibleResult();
      await renderRecord(display, 2);
    }
    setStatus(`Opened session ${manifest.session_id}. Saved arrays have not been replayed.`);
    return state.opened;
  } finally {
    opened.free();
  }
}

async function replayOpened() {
  if (!state.opened) throw new Error("open a session first");
  if (asNumber(state.ledger.revision()) !== state.opened.revision) {
    throw new Error("the input changed; open the session again to replay it");
  }
  const analysis = state.opened.manifest.analyses[0];
  const source = state.opened.manifest.sources[0];
  const signal = state.opened.manifest.signals[0];
  if (signal.repairs && signal.repairs.length) {
    throw new Error("this prototype cannot replay a repair");
  }
  const fields = decodeFieldsFromSignal(signal);
  const inspection = JSON.parse(
    inspect_bytes(
      new Uint8Array(state.opened.sourceBytes),
      source.format,
      BigInt(state.valueLimit),
      optionsJson(source.format, fields)
    )
  );
  if (inspection.sha256 !== source.sha256) {
    markHistorical();
    throw new Error("source checksum mismatch; cached arrays are historical");
  }
  if (inspection.sample_rate_hz !== signal.sample_rate_hz) {
    markHistorical();
    throw new Error(
      `inspected sample rate ${inspection.sample_rate_hz} does not match the stored sample rate ${signal.sample_rate_hz}`
    );
  }
  const pins = JSON.parse(
    compare_engine_pins(JSON.stringify(analysis.engine), JSON.stringify(state.engine))
  );
  if (pins.mismatches.length) {
    markHistorical();
    const detail = pins.mismatches
      .map((item) => `${item.field}: saved ${item.saved}, current ${item.current}`)
      .join("; ");
    throw new Error(`version pin mismatch: ${detail}`);
  }
  const record = state.opened.display;
  const plan = await engineCall("preview", "plan", {}, 180000, "plan", record);
  if (plan.plan_digest !== analysis.plan_digest) {
    markHistorical();
    throw new Error(
      `plan digest mismatch: saved ${analysis.plan_digest}, rebuilt ${plan.plan_digest}`
    );
  }
  const reply = await engineCall("full", "compute", {}, 900000, DEST, record);
  state.accepted = {
    ...state.opened.display,
    engine: reply.engine,
    backend: reply.backend,
    plan_digest: reply.plan_digest,
    plan_L: reply.plan_L,
    arrays: reply.arrays,
  };
  state.resultStatus = "current";
  showVisibleResult();
  await renderCurrent(2);
  return {
    pins,
    backend_change: pins.backend_change,
    plan_digest: reply.plan_digest,
    arrays: reply.arrays,
    record: state.accepted,
  };
}

async function cancelWork() {
  const keptStatus = state.resultStatus;
  state.ledger.cancel();
  settlePending(new Error("cancelled"));
  if (state.worker) {
    state.worker.terminate();
    state.worker = null;
  }
  await bootWorker();
  state.ledger.restart_engine();
  state.resultStatus = keptStatus === "current" ? "current" : keptStatus;
  showVisibleResult();
  setStatus("Cancelled. The last completed result keeps its backend label.");
}

async function restartEngine() {
  settlePending(new Error("cancelled"));
  if (state.worker) {
    state.worker.terminate();
    state.worker = null;
  }
  const t0 = performance.now();
  await bootWorker();
  state.ledger.restart_engine();
  return performance.now() - t0;
}

async function loadSupportFiles() {
  const layoutResp = await fetch("./layout.json", { cache: "no-store" });
  state.defaultLayoutText = await layoutResp.text();
  state.layoutText = state.defaultLayoutText;
  const fontResp = await fetch("./DejaVuSans.ttf", { cache: "no-store" });
  state.fontBytes = new Uint8Array(await fontResp.arrayBuffer());
}

async function bootHost() {
  await init();
  noteHostHeap();
  state.schema = request_schema();
  state.ledger = new RequestLedger(0n);
  state.revision = 0;
  await loadSupportFiles();
  const ready = await bootWorker();
  state.hostReady = true;
  setStatus(`Host ready. Worker cold start ${ready.cold_start_ms.toFixed(1)} ms.`);
  return ready;
}

async function onImport() {
  const file = document.getElementById("record-file").files[0];
  if (!file) throw new Error("choose a record file");
  const bytes = new Uint8Array(await file.arrayBuffer());
  const format = formatFromName(file.name);
  // A selection made on the previous file does not apply to this one.
  await importBytes(bytes, file.name, format, state.valueLimit);
}

async function onOpen() {
  const file = document.getElementById("session-file").files[0];
  if (!file) throw new Error("choose a session file");
  await openSessionBytes(new Uint8Array(await file.arrayBuffer()));
}

function applyDraftFieldChange() {
  if (!state.draft.samples || !state.draft.sourceBytes) return;
  const ui = readUiDraftFields();
  dropUnusedTimeFields(state.draft.sourceFormat, ui);
  if (state.draft.sourceFormat === "wav") {
    document.getElementById("time-column").value = "";
    document.getElementById("sample-interval").value = "";
  } else if (state.draft.sourceFormat === "npy" || state.draft.sourceFormat === "npz") {
    document.getElementById("time-column").value = "";
  }
  ui.startTime = requireTimeFields(ui);
  const userRateHz = userRateFromFields(ui);
  const decodeChanged =
    userRateHz !== state.draft.userRateHz ||
    ui.sampleIntervalS !== state.draft.sampleIntervalS ||
    ui.channel !== state.draft.channel ||
    ui.timeColumn !== state.draft.timeColumn;
  const changed =
    decodeChanged ||
    JSON.stringify(ui.startTime) !== JSON.stringify(state.draft.startTime) ||
    ui.unit !== state.draft.unit ||
    ui.gain !== state.draft.gain ||
    ui.offset !== state.draft.offset ||
    ui.start !== state.draft.start ||
    (ui.stop != null && ui.stop !== state.draft.stop);
  if (!changed) return;
  const fields = {
    sampleRateHz: userRateHz,
    sampleIntervalS: ui.sampleIntervalS,
    timeColumn: ui.timeColumn,
  };
  if (decodeChanged) {
    optionsJson(state.draft.sourceFormat, fields);
  }
  bumpRevision();
  if (decodeChanged) {
    const inspection = JSON.parse(
      inspect_bytes(
        state.draft.sourceBytes,
        state.draft.sourceFormat,
        BigInt(state.valueLimit),
        optionsJson(state.draft.sourceFormat, fields)
      )
    );
    const channel = chooseChannel(inspection, ui.channel, ui.timeColumn);
    const samples = decode_channel_values(
      state.draft.sourceBytes,
      state.draft.sourceFormat,
      channel,
      BigInt(state.valueLimit),
      optionsJson(state.draft.sourceFormat, fields)
    );
    state.draft.inspection = inspection;
    state.draft.samples = samples;
    state.draft.sampleRateHz = inspection.sample_rate_hz;
    state.draft.userRateHz = userRateHz;
    state.draft.rateOrigin = inspection.rate_origin;
    state.draft.channel = channel;
    state.draft.timeColumn = ui.timeColumn;
    state.draft.sampleIntervalS = Number.isFinite(ui.sampleIntervalS) ? ui.sampleIntervalS : null;
    if (ui.stop == null || ui.stop > samples.length) {
      state.draft.stop = samples.length;
      document.getElementById("stop").value = String(samples.length);
    }
    offerInspectionChoices(inspection);
    document.getElementById("channel").value = channel;
    showDerivedRate(inspection.sample_rate_hz, inspection.rate_origin);
  } else {
    state.draft.userRateHz = userRateHz;
    state.draft.channel = ui.channel;
    state.draft.timeColumn = ui.timeColumn;
    state.draft.sampleIntervalS = ui.sampleIntervalS;
  }
  state.draft.startTime = ui.startTime;
  if (ui.unit) state.draft.unit = ui.unit;
  state.draft.gain = ui.gain;
  state.draft.offset = ui.offset;
  state.draft.start = ui.start;
  if (ui.stop != null) state.draft.stop = ui.stop;
}

function onDraftFieldChange() {
  try {
    applyDraftFieldChange();
    setError("");
  } catch (err) {
    restoreDraftFields();
    setError(String(err.message || err));
    throw err;
  }
}

function bindUi() {
  const wrap = (fn) => async () => {
    try {
      setError("");
      await fn();
    } catch (err) {
      setError(String(err.message || err));
    }
  };
  document.getElementById("import-btn").addEventListener("click", wrap(onImport));
  document.getElementById("compute-btn").addEventListener("click", wrap(computeFull));
  document.getElementById("single-btn").addEventListener("click", wrap(computeSingle));
  document.getElementById("cancel-btn").addEventListener("click", wrap(cancelWork));
  document.getElementById("save-btn").addEventListener(
    "click",
    wrap(async () => {
      const bytes = saveSessionBytes();
      const blob = new Blob([bytes], { type: "application/zip" });
      const url = URL.createObjectURL(blob);
      const a = document.createElement("a");
      a.href = url;
      a.download = "web.speckitsession";
      a.click();
      URL.revokeObjectURL(url);
      setStatus("Session archive is ready to download.");
    })
  );
  document.getElementById("open-btn").addEventListener("click", wrap(onOpen));
  document.getElementById("replay-btn").addEventListener("click", wrap(replayOpened));
  document.getElementById("check-btn").addEventListener(
    "click",
    wrap(async () => {
      const { runCheck } = await import("./check.js");
      await runCheck();
    })
  );
  for (const id of [
    "sample-rate",
    "sample-interval",
    "start-time",
    "unit",
    "gain",
    "offset",
    "start",
    "stop",
    "channel",
    "time-column",
  ]) {
    document.getElementById(id).addEventListener("change", () => {
      try {
        onDraftFieldChange();
      } catch (_err) {
        // The form is restored and the error is already shown.
      }
    });
  }
}

const api = {
  state,
  PROPOSED_LIMIT,
  SETTINGS,
  UNCERTAINTY,
  bootHost,
  importBytes,
  onImport,
  onDraftFieldChange,
  computeFull,
  computeSingle,
  saveSessionBytes,
  openSessionBytes,
  replayOpened,
  cancelWork,
  restartEngine,
  renderCurrent,
  engineCall,
  acceptReply,
  nanPositions,
  backendLabel,
  noteHostHeap,
  settlePending,
  setStatus,
  setError,
  DEST,
};

window.__SPECKIT_WEB__ = api;

bindUi();
bootHost().catch((err) => {
  setError(String(err.message || err));
  setStatus("Host failed to start.");
});

if (new URLSearchParams(window.location.search).get("check") === "1") {
  const waitReady = async () => {
    for (let i = 0; i < 600; i += 1) {
      if (state.hostReady) {
        const { runCheck } = await import("./check.js");
        await runCheck();
        return;
      }
      await new Promise((resolve) => setTimeout(resolve, 500));
    }
    setError("scripted check timed out waiting for the host");
  };
  waitReady();
}
