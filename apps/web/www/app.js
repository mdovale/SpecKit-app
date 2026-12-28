import { Runtime } from "./runtime.js";

const bootEl = document.getElementById("boot");
const bootStep = document.getElementById("boot-step");
const bootBytes = document.getElementById("boot-bytes");
const bootSteps = document.getElementById("boot-steps");
const appEl = document.getElementById("app");

const runtime = new Runtime((info) => {
  bootStep.textContent = info.step;
  if (info.received != null) {
    const total = info.total != null ? ` of ${info.total} bytes` : " bytes";
    bootBytes.textContent = `${info.received}${total} received`;
  } else {
    bootBytes.textContent = "";
  }
  const item = document.createElement("li");
  item.textContent =
    info.received != null
      ? `${info.step}: ${info.received} bytes received`
      : info.step;
  bootSteps.appendChild(item);
  setProgress(item.textContent);
});

const ui = {
  dirtyPrompt: true,
  computing: false,
  figureUrl: null,
  writeUnsaved: false,
  analysisTouched: false,
  pageWidthAt1: 0,
  drawTimer: 0,
  computeClock: 0,
};

function $(id) {
  return document.getElementById(id);
}

function setProgress(text) {
  const el = $("progress");
  if (el) el.textContent = text || "";
}

function openDialog() {
  return document.querySelector("dialog[open]");
}

function setError(text) {
  const message = text || "";
  const dialog = openDialog();
  const dialogError = dialog ? dialog.querySelector(".dialog-error") : null;
  if (dialogError) {
    dialogError.textContent = message;
    $("error").textContent = "";
    $("error-actions").hidden = true;
    return;
  }
  $("error").textContent = message;
  $("error-actions").hidden = !message;
}

function clearDialogErrors() {
  for (const node of document.querySelectorAll(".dialog-error")) node.textContent = "";
}

function findingText(finding) {
  const names = {
    nan: "NaN",
    infinity: "infinity",
    gaps: "a gap",
    non_uniform_timestamps: "non-uniform timestamps",
    clipping: "clipping",
  };
  const label = names[finding.kind] || finding.kind;
  return `${label}: ${finding.count} at first index ${finding.first_index}`;
}

function fillSelect(select, values, selected, emptyLabel) {
  select.replaceChildren();
  const empty = document.createElement("option");
  empty.value = "";
  empty.textContent = emptyLabel;
  select.appendChild(empty);
  for (const value of values) {
    const option = document.createElement("option");
    option.value = value;
    option.textContent = value;
    select.appendChild(option);
  }
  select.value = selected || "";
}

function startTimeText(startTime) {
  if (!startTime) return "";
  if (startTime.kind === "seconds") return String(startTime.value);
  return startTime.value || "";
}

function parseStartTime(text) {
  const trimmed = text.trim();
  if (!trimmed) return null;
  if (/^[+-]?(?:\d+\.?\d*|\.\d+)(?:[eE][+-]?\d+)?$/.test(trimmed)) {
    return { kind: "seconds", value: Number(trimmed) };
  }
  return { kind: "timestamp", value: trimmed };
}

/* An empty or invalid number must never become 0. */
function numberFrom(id, label) {
  const value = Number($(id).value.trim() || NaN);
  if (!Number.isFinite(value)) throw new Error(`Enter a number for ${label}.`);
  return value;
}

function sessionDirty() {
  return Boolean(runtime.state?.dirty || ui.writeUnsaved);
}

function downloadBytes(bytes, name, type) {
  const blob = new Blob([bytes], { type });
  const url = URL.createObjectURL(blob);
  const a = document.createElement("a");
  a.href = url;
  a.download = name;
  a.click();
  setTimeout(() => URL.revokeObjectURL(url), 60000);
}

async function pickDestination(suggestedName, mime) {
  if (!window.showSaveFilePicker) return { kind: "download" };
  try {
    const handle = await window.showSaveFilePicker({
      suggestedName,
      types: [{ description: suggestedName, accept: { [mime]: [`.${suggestedName.split(".").pop()}`] } }],
    });
    return { kind: "handle", handle };
  } catch (err) {
    if (err && err.name === "AbortError") return null;
    throw err;
  }
}

async function writeDestination(dest, bytes, suggestedName, mime) {
  if (dest.kind === "handle") {
    const writable = await dest.handle.createWritable();
    await writable.write(bytes);
    await writable.close();
    return dest.handle.name || suggestedName;
  }
  downloadBytes(bytes, suggestedName, mime);
  return suggestedName;
}

function showDraft(draft) {
  $("import-summary").textContent = `${draft.name}: ${draft.decoded_values} decoded values.`;
  const needs = draft.needs || [];
  if (needs.includes("rate") && needs.includes("channel")) {
    $("import-needs").textContent = "Which channel, and what is the sample rate?";
  } else if (needs.includes("rate")) {
    $("import-needs").textContent = "What is the sample rate?";
  } else if (needs.includes("channel")) {
    $("import-needs").textContent = "Which channel?";
  } else {
    $("import-needs").textContent = "";
  }
  const names = (draft.channels || []).map((channel) => channel.name).filter(Boolean);
  fillSelect($("draft-channel"), names, draft.channel, names.length ? "choose a channel" : "1-D file");
  fillSelect($("draft-time-column"), names, draft.time_column, "none");
  $("draft-rate").value =
    draft.rate_origin === "user" && draft.sample_rate_hz != null ? String(draft.sample_rate_hz) : "";
  $("draft-interval").value = draft.sample_interval_s == null ? "" : String(draft.sample_interval_s);
  $("draft-start-time").value = startTimeText(draft.start_time);
  $("draft-csv-header").value = draft.csv_header || "detect";
  $("draft-unit").value = draft.unit || "";
  $("draft-gain").value = String(draft.gain ?? 1);
  $("draft-offset").value = String(draft.offset ?? 0);
  $("draft-repair").checked = (draft.repairs || []).some((item) => item.kind === "interpolate_nonfinite");
  $("import-findings").textContent = (draft.findings || []).map(findingText).join(" ");
  $("import-confirm").disabled = !draft.can_confirm;
  $("draft-csv-header").disabled = !(draft.format === "csv" || draft.format === "tsv");
}

async function applyDraftFromForm() {
  const fields = {};
  const channel = $("draft-channel").value;
  fields.channel = channel === "" ? null : channel;
  const rateText = $("draft-rate").value.trim();
  const intervalText = $("draft-interval").value.trim();
  if (rateText && intervalText) {
    throw new Error("supply a sample rate or a sample interval, not both");
  }
  fields.sample_rate_hz = rateText ? Number(rateText) : null;
  fields.sample_interval_s = intervalText ? Number(intervalText) : null;
  const timeColumn = $("draft-time-column").value;
  fields.time_column = timeColumn === "" ? null : timeColumn;
  fields.start_time = parseStartTime($("draft-start-time").value);
  fields.csv_header = $("draft-csv-header").value;
  fields.unit = $("draft-unit").value;
  fields.gain = numberFrom("draft-gain", "the gain");
  fields.offset = numberFrom("draft-offset", "the offset");
  fields.repairs = $("draft-repair").checked ? [{ kind: "interpolate_nonfinite" }] : [];
  await runtime.configureImport(fields);
  showDraft(runtime.state.draft);
}

function fillAnalysis(state) {
  /* Keep what is being typed when a calculation finishes. */
  if (ui.analysisTouched) return;
  const analysis = state.analysis || {};
  const settings = analysis.settings || {};
  $("start").value = analysis.start ?? "";
  $("stop").value = analysis.stop ?? "";
  $("uncertainty-kind").value = analysis.uncertainty?.kind || "analytic";
  $("uncertainty-sigma").value = String(analysis.uncertainty?.sigma || 1);
  $("Jdes").value = settings.Jdes ?? "";
  $("Kdes").value = settings.Kdes ?? "";
  $("win").value = settings.win ?? "";
  $("psll").value = settings.psll ?? "";
  $("olap").value = settings.olap ?? "";
  $("order").value = settings.order ?? "";
  $("scheduler").value = settings.scheduler ?? "";
}

function fillSignal(state) {
  const signal = state.signal;
  $("session-title").textContent = state.title || "No record open";
  if (!signal) {
    $("signal-name").textContent = "none";
    $("signal-channel").textContent = "none";
    $("signal-samples").textContent = "none";
    $("signal-rate").textContent = "none";
    $("signal-unit").textContent = "unit not given";
    $("signal-gain").textContent = "1";
    $("signal-offset").textContent = "0";
    $("signal-findings").textContent = "";
    return;
  }
  $("signal-name").textContent = signal.source_name;
  $("signal-channel").textContent = signal.channel || "1-D file";
  $("signal-samples").textContent = String(signal.n_samples);
  $("signal-rate").textContent = `${signal.sample_rate_hz} Hz (${signal.rate_origin})`;
  $("signal-unit").textContent = signal.unit ? signal.unit : "unit not given";
  $("signal-gain").textContent = String(signal.gain);
  $("signal-offset").textContent = String(signal.offset);
  $("signal-findings").textContent = (signal.findings || []).map(findingText).join(" ");
}

function resultCaption(state) {
  const result = state.result;
  if (!result) return "No spectrum yet.";
  const parts = [
    result.summary,
    result.asd_unit ? `ASD in ${result.asd_unit}` : "",
    result.band_label || "",
    ...(result.notes || []),
  ].filter(Boolean);
  return parts.join(". ");
}

function pngWidth(bytes) {
  if (bytes.byteLength < 24) return 0;
  return (bytes[16] << 24) | (bytes[17] << 16) | (bytes[18] << 8) | bytes[19];
}

async function pageScale() {
  const plot = $("plot");
  const figure = $("plot-figure");
  const cssWidth = Math.max(plot.clientWidth || figure.clientWidth || 246, 1);
  const dpr = window.devicePixelRatio || 1;
  if (!ui.pageWidthAt1) {
    const probe = await runtime.pagePng(1);
    ui.pageWidthAt1 = pngWidth(probe) || 246;
  }
  return (cssWidth * dpr) / ui.pageWidthAt1;
}

async function drawPage(state) {
  const plot = $("plot");
  if (!state.result) {
    plot.removeAttribute("src");
    plot.hidden = true;
    plot.alt = "No spectrum yet.";
    $("engine-label").textContent = "No result";
    $("result-status").textContent = "";
    return;
  }
  $("engine-label").textContent = state.result.engine_label || "No result";
  if (state.result.historical) {
    $("result-status").textContent = "Saved result, not recomputed";
  } else if (!state.result.current) {
    $("result-status").textContent = "This result belongs to the previous settings.";
  } else {
    $("result-status").textContent = "";
  }
  plot.alt = resultCaption(state);
  try {
    const scale = await pageScale();
    const png = await runtime.pagePng(scale);
    if (ui.figureUrl) URL.revokeObjectURL(ui.figureUrl);
    ui.figureUrl = URL.createObjectURL(new Blob([png], { type: "image/png" }));
    plot.src = ui.figureUrl;
    plot.hidden = false;
    plot.dataset.scale = String(scale);
    plot.dataset.pngWidth = String(pngWidth(png));
  } catch (err) {
    plot.removeAttribute("src");
    plot.hidden = true;
    setError(String(err.message || err));
  }
}

function scheduleDraw() {
  clearTimeout(ui.drawTimer);
  ui.drawTimer = setTimeout(() => {
    ui.pageWidthAt1 = 0;
    if (runtime.state?.result) drawPage(runtime.state);
  }, 150);
}

async function drawTable() {
  const head = $("table-head");
  const body = $("table-body");
  head.replaceChildren();
  body.replaceChildren();
  if (!runtime.state?.result) {
    $("table-caption").textContent = "No values yet";
    return;
  }
  try {
    const table = await runtime.table();
    $("table-caption").textContent = `${table.summary}. Engine: ${table.engine_label}.`;
    const headerRow = document.createElement("tr");
    for (const column of table.columns) {
      const th = document.createElement("th");
      th.scope = "col";
      th.textContent = column.unit ? `${column.name} (${column.unit})` : column.name;
      headerRow.appendChild(th);
    }
    head.appendChild(headerRow);
    const n = table.columns[0]?.values.length || 0;
    for (let i = 0; i < n; i += 1) {
      const tr = document.createElement("tr");
      for (const column of table.columns) {
        const td = document.createElement("td");
        const value = column.values[i];
        td.textContent = value == null ? "not available" : String(value);
        tr.appendChild(td);
      }
      body.appendChild(tr);
    }
  } catch (err) {
    $("table-caption").textContent = String(err.message || err);
  }
}

function replayProgress(state) {
  const replay = state.replay;
  if (!replay) {
    if (state.result?.current) return "The spectrum is ready.";
    return "";
  }
  if (replay.status === "verified") {
    const comparison = state.result?.comparison || [];
    if (comparison.length) {
      let worst = comparison[0];
      for (const row of comparison) {
        if ((row.absolute_error || 0) > (worst.absolute_error || 0)) worst = row;
      }
      return `The plan digest matched. Largest difference: ${worst.absolute_error} on ${worst.array} at bin ${worst.bin}.`;
    }
    return "The plan digest matched.";
  }
  if (replay.status === "mismatch") return "Replay stopped. The saved result is shown.";
  if (replay.status === "needs_source") return "This linked session needs the source file.";
  if (state.result?.historical) return "Saved result, not recomputed.";
  return "";
}

function showReplay(state) {
  const box = $("replay-box");
  const replay = state.replay;
  $("replay-reasons").replaceChildren();
  $("replay-compare").textContent = "";
  $("recompute-new-btn").hidden = true;
  $("provide-source-btn").hidden = true;
  if (!replay) {
    box.hidden = true;
    return;
  }
  box.hidden = false;
  if (replay.status === "verified") {
    $("replay-compare").textContent = replayProgress(state);
  }
  if (replay.backend_change) {
    const p = document.createElement("li");
    p.textContent = `The backend changed from ${replay.backend_change.saved} to ${replay.backend_change.current}.`;
    $("replay-reasons").appendChild(p);
  }
  for (const reason of replay.reasons || []) {
    const item = document.createElement("li");
    let text = reason.message;
    if (reason.saved != null || reason.current != null) {
      text += ` Saved: ${reason.saved}. Current: ${reason.current}.`;
    }
    item.textContent = text;
    $("replay-reasons").appendChild(item);
  }
  if (replay.status === "mismatch" && state.can?.recompute_as_new) {
    $("recompute-new-btn").hidden = false;
  }
  if (replay.status === "needs_source") {
    $("provide-source-btn").hidden = false;
    $("source-hint").textContent =
      `This session is linked to ${state.signal?.path_hint || "a file"}. Choose that file to replay.`;
    if (!$("source-dialog").open) $("source-dialog").showModal();
  }
}

async function render() {
  const state = runtime.state || {};
  fillSignal(state);
  fillAnalysis(state);
  $("python-line").value = state.python || "";
  $("save-btn").disabled = !state.can?.save;
  $("save-as-btn").disabled = !state.can?.save;
  $("export-png-btn").disabled = !state.can?.export;
  $("export-svg-btn").disabled = !state.can?.export;
  $("export-pdf-btn").disabled = !state.can?.export;
  $("export-script-btn").disabled = !state.can?.export_script;
  showReplay(state);
  await drawPage(state);
  await drawTable();
}

function startComputeClock() {
  stopComputeClock();
  const tick = () => {
    const started = runtime.computeStartedAt || Date.now();
    const seconds = Math.max(0, Math.round((Date.now() - started) / 1000));
    setProgress(`Computing the spectrum. ${seconds} s.`);
  };
  tick();
  ui.computeClock = setInterval(tick, 1000);
}

function stopComputeClock() {
  if (ui.computeClock) clearInterval(ui.computeClock);
  ui.computeClock = 0;
}

async function runCompute() {
  ui.computing = true;
  $("plot-figure").classList.add("dimmed");
  startComputeClock();
  try {
    if (runtime.replayNeedsCompute() || runtime.state?.can?.compute) {
      await runtime.compute();
    }
    setError("");
    setProgress(replayProgress(runtime.state || {}) || "The spectrum is ready.");
  } catch (err) {
    setError(String(err.message || err));
    $("recompute-btn").hidden = false;
  } finally {
    stopComputeClock();
    ui.computing = false;
    $("plot-figure").classList.remove("dimmed");
    await render();
  }
}

async function finishReplay() {
  await render();
  if (runtime.state?.replay?.status === "needs_source") {
    setProgress("Saved result, not recomputed.");
    return;
  }
  await runtime.ensureEngineForReplay();
  if (runtime.replayNeedsCompute()) {
    setProgress("Saved result, not recomputed.");
    await runCompute();
    return;
  }
  setProgress(replayProgress(runtime.state || {}));
}

async function openChosenFile(file) {
  if (!file || openDialog()) return;
  if (sessionDirty() && ui.dirtyPrompt) {
    const dialog = $("replace-dialog");
    const answer = await new Promise((resolve) => {
      const onClose = () => {
        dialog.removeEventListener("close", onClose);
        resolve(dialog.returnValue);
      };
      dialog.addEventListener("close", onClose);
      dialog.showModal();
    });
    if (answer !== "replace") return;
  }
  setError("");
  clearDialogErrors();
  if (file.name.toLowerCase().endsWith(".speckitsession")) {
    setProgress("Opening the session.");
    await runtime.openSession(file);
    ui.writeUnsaved = false;
    ui.analysisTouched = false;
    await finishReplay();
    return;
  }
  setProgress("Reading the record.");
  await runtime.importFile(file, file.name);
  showDraft(runtime.state.draft);
  $("import-dialog").showModal();
}

async function askStorage(forceAsk) {
  const existing = runtime.state?.storage;
  if (existing && !forceAsk) return existing;
  const dialog = $("storage-dialog");
  for (const input of dialog.querySelectorAll("input[name=storage]")) input.checked = false;
  const answer = await new Promise((resolve) => {
    const onClose = () => {
      dialog.removeEventListener("close", onClose);
      const chosen = dialog.querySelector("input[name=storage]:checked");
      resolve(dialog.returnValue === "save" && chosen ? chosen.value : null);
    };
    dialog.addEventListener("close", onClose);
    dialog.showModal();
  });
  return answer;
}

async function saveSession(forceAsk) {
  const name = `${(runtime.state.title || "session").replace(/\.[^.]+$/, "")}.speckitsession`;
  const dest = await pickDestination(name, "application/zip");
  if (!dest) return;
  const storage = await askStorage(forceAsk);
  if (!storage) return;
  const bytes = await runtime.save(storage, runtime.sourceHint());
  try {
    await writeDestination(dest, bytes, name, "application/zip");
    ui.writeUnsaved = false;
    setProgress("The session is saved.");
  } catch (err) {
    ui.writeUnsaved = true;
    throw err;
  }
  await runtime.refreshState();
  await render();
}

async function exportFormat(format) {
  const title = (runtime.state.title || "spectrum").replace(/\.[^.]+$/, "");
  const names = {
    png: [`${title}.png`, "image/png"],
    svg: [`${title}.svg`, "image/svg+xml"],
    pdf: [`${title}.pdf`, "application/pdf"],
    script: [`${title}.py`, "text/x-python"],
  };
  const dest = await pickDestination(names[format][0], names[format][1]);
  if (!dest) return;
  const bytes =
    format === "script" ? await runtime.exportScript() : await runtime.exportFigure(format, 4);
  await writeDestination(dest, bytes, names[format][0], names[format][1]);
}

function bind() {
  $("open-btn").addEventListener("click", () => $("file-input").click());
  $("file-input").addEventListener("change", async () => {
    const file = $("file-input").files[0];
    $("file-input").value = "";
    try {
      await openChosenFile(file);
    } catch (err) {
      setError(String(err.message || err));
    }
  });
  document.body.addEventListener("dragover", (event) => event.preventDefault());
  document.body.addEventListener("drop", async (event) => {
    event.preventDefault();
    const file = event.dataTransfer?.files?.[0];
    try {
      await openChosenFile(file);
    } catch (err) {
      setError(String(err.message || err));
    }
  });

  async function cancelImport() {
    await runtime.discardImport();
    $("import-dialog").close();
    setProgress(runtime.state?.result ? "The spectrum is ready." : "Ready.");
    await render();
  }
  $("import-cancel").addEventListener("click", () => {
    cancelImport().catch((err) => setError(String(err.message || err)));
  });
  $("import-dialog").addEventListener("cancel", (event) => {
    event.preventDefault();
    cancelImport().catch((err) => setError(String(err.message || err)));
  });
  $("import-form").addEventListener("submit", async (event) => {
    event.preventDefault();
    try {
      await applyDraftFromForm();
      if (!runtime.state.draft?.can_confirm) return;
      await runtime.confirmImport();
      ui.writeUnsaved = false;
      ui.analysisTouched = false;
      $("import-dialog").close();
      await render();
      await runCompute();
    } catch (err) {
      setError(String(err.message || err));
    }
  });
  for (const id of [
    "draft-channel",
    "draft-rate",
    "draft-interval",
    "draft-time-column",
    "draft-start-time",
    "draft-csv-header",
    "draft-unit",
    "draft-gain",
    "draft-offset",
    "draft-repair",
  ]) {
    $(id).addEventListener("change", async () => {
      try {
        await applyDraftFromForm();
        setError("");
      } catch (err) {
        setError(String(err.message || err));
        if (runtime.state?.draft) showDraft(runtime.state.draft);
      }
    });
  }

  $("analysis-form").addEventListener("input", () => {
    ui.analysisTouched = true;
  });
  $("analysis-form").addEventListener("submit", async (event) => {
    event.preventDefault();
    try {
      const olapText = $("olap").value.trim();
      const settings = {
        Jdes: numberFrom("Jdes", "Jdes"),
        Kdes: numberFrom("Kdes", "Kdes"),
        win: $("win").value,
        psll: numberFrom("psll", "psll"),
        olap: olapText === "default" ? "default" : numberFrom("olap", "olap, or the word default"),
        order: numberFrom("order", "order"),
        scheduler: $("scheduler").value,
      };
      await runtime.setAnalysis({
        start: numberFrom("start", "the start sample"),
        stop: numberFrom("stop", "the stop sample"),
        settings,
        uncertainty: {
          kind: $("uncertainty-kind").value,
          sigma: Number($("uncertainty-sigma").value),
        },
      });
      ui.analysisTouched = false;
      await render();
      await runCompute();
    } catch (err) {
      setError(String(err.message || err));
    }
  });

  $("save-btn").addEventListener("click", () => saveSession(false).catch((err) => setError(String(err.message || err))));
  $("save-as-btn").addEventListener("click", () => saveSession(true).catch((err) => setError(String(err.message || err))));
  $("export-png-btn").addEventListener("click", () => exportFormat("png").catch((err) => setError(String(err.message || err))));
  $("export-svg-btn").addEventListener("click", () => exportFormat("svg").catch((err) => setError(String(err.message || err))));
  $("export-pdf-btn").addEventListener("click", () => exportFormat("pdf").catch((err) => setError(String(err.message || err))));
  $("export-script-btn").addEventListener("click", () => exportFormat("script").catch((err) => setError(String(err.message || err))));
  $("copy-python-btn").addEventListener("click", async () => {
    await navigator.clipboard.writeText($("python-line").value);
    setProgress("The Python line is copied.");
  });
  $("copy-error-btn").addEventListener("click", async () => {
    await navigator.clipboard.writeText($("error").textContent);
  });
  $("recompute-btn").addEventListener("click", () => runCompute());
  $("recompute-new-btn").addEventListener("click", async () => {
    try {
      await runtime.recomputeAsNew();
      await finishReplay();
    } catch (err) {
      setError(String(err.message || err));
    }
  });
  $("provide-source-btn").addEventListener("click", () => $("source-dialog").showModal());
  $("source-cancel").addEventListener("click", () => $("source-dialog").close());
  $("source-input").addEventListener("change", async () => {
    const file = $("source-input").files[0];
    $("source-dialog").close();
    if (!file) return;
    try {
      await runtime.provideSource(file);
      await finishReplay();
    } catch (err) {
      setError(String(err.message || err));
    }
  });
  $("storage-cancel").addEventListener("click", () => $("storage-dialog").close("cancel"));
  $("replace-cancel").addEventListener("click", () => $("replace-dialog").close("cancel"));
  $("signals-btn").addEventListener("click", () => $("signal-panel").classList.add("open"));
  $("inspector-btn").addEventListener("click", () => $("inspector-panel").classList.add("open"));
  for (const button of document.querySelectorAll("[data-dismiss]")) {
    button.addEventListener("click", () => $(button.dataset.dismiss).classList.remove("open"));
  }

  window.addEventListener("keydown", (event) => {
    const key = event.key.toLowerCase();
    const meta = event.metaKey || event.ctrlKey;
    if (meta && key === "o") {
      event.preventDefault();
      $("file-input").click();
    } else if (meta && key === "s") {
      event.preventDefault();
      saveSession(event.shiftKey).catch((err) => setError(String(err.message || err)));
    } else if (meta && key === "e") {
      event.preventDefault();
      exportFormat("png").catch((err) => setError(String(err.message || err)));
    } else if ((event.metaKey && event.altKey && key === "c") || (event.ctrlKey && event.shiftKey && key === "c")) {
      event.preventDefault();
      $("copy-python-btn").click();
    }
  });

  window.addEventListener("beforeunload", (event) => {
    if (sessionDirty()) {
      event.preventDefault();
      event.returnValue = "";
    }
  });
  window.addEventListener("resize", scheduleDraw);
  if (window.matchMedia) {
    const media = window.matchMedia(`(resolution: ${window.devicePixelRatio || 1}dppx)`);
    media.addEventListener?.("change", scheduleDraw);
  }
}

async function registerWorker() {
  if (!("serviceWorker" in navigator)) return;
  try {
    await navigator.serviceWorker.register("./sw.js");
  } catch (_err) {
    /* offline reopening stays unavailable */
  }
}

async function boot() {
  bind();
  const t0 = performance.now();
  try {
    await runtime.boot();
    runtime.coldStartMs = performance.now() - t0;
    bootEl.hidden = true;
    appEl.hidden = false;
    await render();
    setProgress("Ready.");
    await registerWorker();
  } catch (err) {
    bootStep.textContent = "The app could not start.";
    bootBytes.textContent = String(err.message || err);
  }
}

window.__SPECKIT_WEB__ = {
  runtime,
  openChosenFile,
  render,
  runCompute,
  saveSession,
  exportFormat,
  sessionDirty,
};

boot();
