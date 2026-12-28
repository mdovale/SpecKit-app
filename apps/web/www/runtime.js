/* Drive the host Worker and the Python Worker. The page and the check page share this module. */

export const CAP = 8388608;
export const SCHEMA = "speckit-request/1";
export const WHEEL_SHA =
  "c01b6d41f127c5d953419dd6075bcd0a79fa6789168c26df1db0cf7f1dc0d42a";

const SILENT_REASONS = new Set(["stale", "superseded", "cancelled", "unknown"]);

export function memorySentence(where) {
  return (
    `This browser ran out of memory while ${where}. ` +
    "The session is unchanged. Choose fewer channels, a shorter range, or the desktop app."
  );
}

export function isEngineMemoryError(text) {
  const value = String(text || "");
  return (
    value.startsWith("MemoryError") ||
    value.startsWith("numpy._core._exceptions._ArrayMemoryError") ||
    /(^|[^A-Za-z0-9_])MemoryError\b/.test(value) ||
    value.includes("numpy._core._exceptions._ArrayMemoryError")
  );
}

/* A WebAssembly trap has no reason. Memory is one possible cause. */
function isTrap(text) {
  return String(text || "").toLowerCase().includes("unreachable");
}

function looksLikeMemory(text) {
  const value = String(text || "").toLowerCase();
  return (
    value.includes("out of memory") ||
    value.includes("memoryerror") ||
    value.includes("cannot enlarge memory") ||
    value.includes("allocation failed") ||
    value.includes("array buffer allocation")
  );
}

class SerialQueue {
  constructor() {
    this.tail = Promise.resolve();
  }

  run(fn) {
    const next = this.tail.then(fn, fn);
    this.tail = next.then(
      () => undefined,
      () => undefined
    );
    return next;
  }
}

async function bytesFromStored(stored) {
  if (!stored) return new Uint8Array();
  if (stored instanceof Uint8Array) return stored;
  if (stored instanceof ArrayBuffer) return new Uint8Array(stored);
  if (typeof Blob !== "undefined" && stored instanceof Blob) {
    return new Uint8Array(await stored.arrayBuffer());
  }
  return new Uint8Array(stored);
}

export class Runtime {
  constructor(onProgress) {
    this.onProgress = onProgress || (() => {});
    this.hostWorker = null;
    this.engineWorker = null;
    this.hostQueue = new SerialQueue();
    this.engineQueue = new SerialQueue();
    this.hostReady = false;
    this.engineReady = false;
    this.engine = null;
    this.state = null;
    this.heapPeakHost = 0;
    this.heapPeakEngine = 0;
    this.nextId = 1;
    this.pending = new Map();
    this.journal = [];
    this.draftJournal = [];
    this.computing = false;
    this.computeWanted = false;
    this.computeWait = null;
    this.replaying = false;
    this.recoveringHost = false;
    this.recoveringEngine = false;
    this.hostRecoverWait = null;
    this.engineRecoverWait = null;
    this.figureUrl = null;
    this.computeStartedAt = 0;
  }

  noteHost(bytes) {
    if (bytes && bytes > this.heapPeakHost) this.heapPeakHost = bytes;
  }

  noteEngine(bytes) {
    if (bytes && bytes > this.heapPeakEngine) this.heapPeakEngine = bytes;
  }

  progress(step, received, total) {
    this.onProgress({ step, received: received ?? null, total: total ?? null });
  }

  waitMessage(worker, id) {
    return new Promise((resolve, reject) => {
      this.pending.set(id, { resolve, reject, worker });
    });
  }

  rejectWorker(worker, err) {
    for (const [id, waiter] of [...this.pending.entries()]) {
      if (waiter.worker === worker) {
        this.pending.delete(id);
        waiter.reject(err);
      }
    }
  }

  attach(worker, kind) {
    worker.addEventListener("message", (event) => {
      const data = event.data || {};
      if (data.type === "progress") {
        this.progress(data.step, data.received, data.total);
        return;
      }
      if (kind === "host") this.noteHost(data.heap_bytes);
      if (kind === "engine") this.noteEngine(data.heap_bytes);
      if (data.id != null && this.pending.has(data.id)) {
        const waiter = this.pending.get(data.id);
        this.pending.delete(data.id);
        if (data.type === "error") {
          waiter.reject(new Error(data.error || "worker error"));
        } else {
          waiter.resolve(data);
        }
      } else if (data.type === "ready" || data.type === "reset") {
        const waiter = this.pending.get(kind);
        if (waiter) {
          this.pending.delete(kind);
          waiter.resolve(data);
        }
      } else if (data.type === "error" && data.id == null) {
        const waiter = this.pending.get(kind);
        if (waiter) {
          this.pending.delete(kind);
          waiter.reject(new Error(data.error || "worker error"));
        }
      }
    });
    worker.addEventListener("error", (event) => {
      const err = new Error(event.message || `${kind} worker failed`);
      this.rejectWorker(worker, err);
      if (kind === "host") {
        this.hostReady = false;
        if (!this.recoveringHost) {
          this.recoverHost().catch(() => {});
        }
      }
      if (kind === "engine") {
        this.engineReady = false;
        if (!this.recoveringEngine) {
          this.recoverEngine(err.message).catch(() => {});
        }
      }
    });
  }

  startHostWorker() {
    if (this.hostWorker) this.hostWorker.terminate();
    this.hostWorker = new Worker(new URL("./host.worker.mjs", import.meta.url), {
      type: "module",
    });
    this.attach(this.hostWorker, "host");
  }

  startEngineWorker() {
    if (this.engineWorker) this.engineWorker.terminate();
    this.engineWorker = new Worker(new URL("./worker.mjs", import.meta.url), {
      type: "module",
    });
    this.attach(this.engineWorker, "engine");
  }

  async bootHost() {
    this.progress("Starting the host");
    this.startHostWorker();
    const ready = this.waitMessage(this.hostWorker, "host");
    this.hostWorker.postMessage({ cmd: "boot" });
    const data = await ready;
    this.noteHost(data.heap_bytes);
    this.hostReady = true;
  }

  async bootEngine() {
    this.progress("Starting Python");
    this.startEngineWorker();
    const ready = this.waitMessage(this.engineWorker, "engine");
    this.engineWorker.postMessage({ cmd: "boot" });
    const data = await ready;
    this.noteEngine(data.heap_bytes);
    this.engine = data.engine;
    this.engineReady = true;
    return data;
  }

  async boot() {
    await this.bootHost();
    await this.bootEngine();
    this.progress("Describing the engine");
    await this.describeAndSetEngine();
    this.progress("Ready");
    return this.state;
  }

  remember(command, stored) {
    if (this.replaying) return;
    const op = command.op;
    if (op === "import") {
      this.draftJournal = [{ command: { ...command }, stored }];
      return;
    }
    if (op === "configure_import") {
      if (this.draftJournal.length) this.draftJournal.push({ command: { ...command }, stored: null });
      return;
    }
    if (op === "discard_import") {
      this.draftJournal = [];
      return;
    }
    if (op === "confirm_import") {
      this.journal = this.draftJournal.concat([{ command: { ...command }, stored: null }]);
      this.draftJournal = [];
      return;
    }
    if (op === "open") {
      this.journal = [{ command: { ...command }, stored }];
      this.draftJournal = [];
      return;
    }
    if (!this.journal.length) return;
    if (
      op === "set_analysis" ||
      op === "save" ||
      op === "provide_source" ||
      op === "recompute_as_new" ||
      op === "compute_request" ||
      op === "accept_reply" ||
      op === "cancel" ||
      op === "engine_restarted"
    ) {
      this.journal.push({ command: { ...command }, stored });
    }
  }

  hostCall(command, payload, stored) {
    return this.hostQueue.run(async () => this.hostCallNow(command, payload, stored));
  }

  async hostCallNow(command, payload, stored, retried) {
    if (!this.hostWorker || !this.hostReady) {
      if (!this.recoveringHost) await this.recoverHost();
      else throw new Error("the host is not running");
    }
    const id = this.nextId++;
    const bytes = await bytesFromStored(payload);
    const copy = new Uint8Array(bytes.byteLength);
    copy.set(bytes);
    const wait = this.waitMessage(this.hostWorker, id);
    try {
      this.hostWorker.postMessage(
        { cmd: "call", id, json: JSON.stringify(command), payload: copy },
        [copy.buffer]
      );
      const data = await wait;
      this.noteHost(data.heap_bytes);
      const reply = JSON.parse(data.json);
      if (reply.state) this.state = reply.state;
      if (reply.ok && !(command.op === "accept_reply" && reply.accepted === false)) {
        this.remember(command, stored ?? payload ?? null);
      }
      return { reply, payload: data.payload || new Uint8Array() };
    } catch (err) {
      if (!this.recoveringHost && !retried) {
        await this.recoverHost();
        try {
          return await this.hostCallNow(command, payload, stored, true);
        } catch (retryErr) {
          err = retryErr;
        }
      }
      if (looksLikeMemory(err.message)) {
        throw new Error(memorySentence("reading or drawing the record"));
      }
      if (isTrap(err.message)) {
        throw new Error(
          "The page stopped while reading or drawing the record. The browser may be out of memory. " +
            "The session is unchanged. Choose fewer channels, a shorter range, or the desktop app."
        );
      }
      throw err;
    }
  }

  async hostOk(command, payload, stored) {
    const result = await this.hostCall(command, payload, stored);
    if (!result.reply.ok) {
      const message = result.reply.error?.message || "the host refused the command";
      const err = new Error(message);
      err.reply = result.reply;
      throw err;
    }
    return result;
  }

  engineHandle(request, samples) {
    return this.engineQueue.run(async () => {
      if (!this.engineWorker || !this.engineReady) {
        await this.recoverEngine("the Python worker stopped");
      }
      const id = this.nextId++;
      let transfer = [];
      let payload = samples;
      if (samples instanceof Float64Array) {
        payload = samples;
        transfer = [samples.buffer];
      } else if (samples instanceof Uint8Array) {
        payload = samples;
        transfer = [samples.buffer];
      }
      const wait = this.waitMessage(this.engineWorker, id);
      try {
        this.engineWorker.postMessage(
          { cmd: "handle", id, request, samples: payload },
          transfer
        );
        const data = await wait;
        this.noteEngine(data.heap_bytes);
        if (data.header && data.header.ok === false && isEngineMemoryError(data.header.error)) {
          await this.recoverEngine(memorySentence("computing the spectrum"));
          throw new Error(memorySentence("computing the spectrum"));
        }
        return data;
      } catch (err) {
        if (isEngineMemoryError(err.message) || looksLikeMemory(err.message)) {
          await this.recoverEngine(memorySentence("computing the spectrum"));
          throw new Error(memorySentence("computing the spectrum"));
        }
        await this.recoverEngine(String(err.message || err));
        throw err;
      }
    });
  }

  async describeAndSetEngine() {
    const data = await this.engineHandle(
      { schema: SCHEMA, id: 0, op: "describe" },
      null
    );
    if (!data.header.ok) {
      throw new Error(data.header.error || "describe failed");
    }
    this.engine = data.header.engine;
    await this.hostOk({ op: "set_engine", engine: this.engine });
    return this.engine;
  }

  async refreshState() {
    await this.hostOk({ op: "state" });
    return this.state;
  }

  async recoverEngine(message) {
    if (this.engineRecoverWait) return this.engineRecoverWait;
    this.recoveringEngine = true;
    this.engineRecoverWait = (async () => {
      const kept = this.state;
      if (this.engineWorker) {
        const stopped = this.engineWorker;
        this.engineWorker = null;
        stopped.terminate();
        this.rejectWorker(stopped, new Error(message || "the Python worker stopped"));
      }
      this.engineReady = false;
      await this.bootEngine();
      try {
        await this.hostOk({
          op: "engine_restarted",
          message: message || "the Python worker stopped",
        });
      } catch (_err) {
        /* host may already have closed the request */
      }
      /* bootEngine already described the engine. Asking again would wait in
         the engine queue behind the call that started this recovery. */
      await this.hostOk({ op: "set_engine", engine: this.engine });
      if (kept && !this.state) this.state = kept;
      return this.state;
    })();
    try {
      return await this.engineRecoverWait;
    } finally {
      this.engineRecoverWait = null;
      this.recoveringEngine = false;
    }
  }

  replayCommand(entry) {
    const command = { ...entry.command };
    if (command.op === "accept_reply" && command.reply) {
      const liveId = this.state?.pending?.id;
      command.reply = { ...command.reply };
      if (liveId != null) command.reply.id = liveId;
    }
    return command;
  }

  async recoverHost() {
    if (this.hostRecoverWait) return this.hostRecoverWait;
    this.recoveringHost = true;
    this.replaying = true;
    this.hostRecoverWait = (async () => {
      this.startHostWorker();
      const ready = this.waitMessage(this.hostWorker, "host");
      this.hostWorker.postMessage({ cmd: "boot" });
      await ready;
      this.hostReady = true;
      if (this.engine) {
        await this.hostCallNow({ op: "set_engine", engine: this.engine });
      }
      for (const entry of this.journal) {
        const command = this.replayCommand(entry);
        const payload = await bytesFromStored(entry.stored);
        const result = await this.hostCallNow(command, payload, entry.stored);
        if (!result.reply.ok) {
          throw new Error(result.reply.error?.message || "the host refused a journal command");
        }
        if (command.op === "accept_reply" && result.reply.accepted === false) {
          throw new Error(`the host refused a journal reply: ${result.reply.reason}`);
        }
      }
      if (this.state?.pending) {
        try {
          await this.hostCallNow({ op: "cancel" });
        } catch (_err) {
          /* the replayed request may already be closed */
        }
      }
    })();
    try {
      return await this.hostRecoverWait;
    } finally {
      this.hostRecoverWait = null;
      this.replaying = false;
      this.recoveringHost = false;
    }
  }

  async failHost() {
    if (this.hostWorker) {
      this.hostWorker.terminate();
      this.hostWorker = null;
    }
    this.hostReady = false;
  }

  async terminateEngineDuringCompute() {
    await this.recoverEngine("the Python worker was stopped during a calculation");
  }

  async importFile(file, pathHint) {
    const bytes = new Uint8Array(await file.arrayBuffer());
    const sessionId = crypto.randomUUID();
    await this.hostOk(
      {
        op: "import",
        session_id: sessionId,
        name: file.name,
        path: pathHint || file.name,
      },
      bytes,
      file
    );
    return this.state;
  }

  async configureImport(fields) {
    await this.hostOk({ op: "configure_import", ...fields });
    return this.state;
  }

  async confirmImport() {
    await this.hostOk({ op: "confirm_import" });
    return this.state;
  }

  async discardImport() {
    await this.hostOk({ op: "discard_import" });
    return this.state;
  }

  async setAnalysis(fields) {
    await this.hostOk({ op: "set_analysis", ...fields });
    if (this.computing) this.computeWanted = true;
    return this.state;
  }

  async computeOnce() {
    const requested = await this.hostOk({ op: "compute_request" });
    const request = requested.reply.request;
    const samples = requested.payload;
    let engine;
    try {
      engine = await this.engineHandle(request, samples);
    } catch (err) {
      try {
        await this.hostOk({ op: "cancel" });
      } catch (_cancel) {
        /* the request may already be closed */
      }
      throw err;
    }
    if (engine.header && engine.header.ok === false && isEngineMemoryError(engine.header.error)) {
      throw new Error(memorySentence("computing the spectrum"));
    }
    const accepted = await this.hostCall(
      { op: "accept_reply", reply: engine.header },
      engine.payload,
      new Blob([engine.payload])
    );
    if (!accepted.reply.ok) {
      throw new Error(accepted.reply.error?.message || "the host refused the reply");
    }
    if (accepted.reply.accepted === false) {
      const reason = accepted.reply.reason;
      if (SILENT_REASONS.has(reason)) {
        this.computeWanted = this.replayNeedsCompute();
        return this.state;
      }
      if (reason !== "digest_mismatch") {
        throw new Error(`the host refused the reply: ${reason}`);
      }
    }
    return this.state;
  }

  async compute() {
    this.computeWanted = true;
    if (this.computeWait) return this.computeWait;
    this.computing = true;
    this.computeStartedAt = Date.now();
    this.computeWait = (async () => {
      try {
        while (this.computeWanted) {
          this.computeWanted = false;
          await this.computeOnce();
          if (this.state?.can?.compute && this.state?.result && !this.state.result.current) {
            this.computeWanted = true;
          }
        }
        return this.state;
      } finally {
        this.computing = false;
        this.computeWait = null;
        this.computeStartedAt = 0;
      }
    })();
    return this.computeWait;
  }

  async ensureEngineForReplay() {
    if (this.state?.replay?.status === "needs_engine") {
      await this.describeAndSetEngine();
    }
  }

  replayNeedsCompute() {
    const replay = this.state?.replay;
    if (!replay) return Boolean(this.state?.can?.compute);
    if (replay.status === "ready") return true;
    return false;
  }

  async pagePng(scale) {
    const result = await this.hostOk({ op: "page", format: "png", scale });
    return result.payload;
  }

  async table() {
    const result = await this.hostCall({ op: "table" });
    if (!result.reply.ok) {
      throw new Error(result.reply.error?.message || "there is no spectrum table");
    }
    return result.reply;
  }

  sourceHint() {
    return this.state?.signal?.path_hint || this.state?.signal?.source_name || this.state?.title || "record";
  }

  async save(storage, pathHint) {
    const command = { op: "save", storage };
    if (storage === "linked") {
      command.path = pathHint || this.sourceHint();
    }
    const result = await this.hostOk(command);
    return result.payload;
  }

  async openSession(file) {
    const bytes = new Uint8Array(await file.arrayBuffer());
    await this.hostOk({ op: "open", name: file.name }, bytes, file);
    await this.ensureEngineForReplay();
    return this.state;
  }

  async provideSource(file) {
    const bytes = new Uint8Array(await file.arrayBuffer());
    await this.hostOk(
      { op: "provide_source", name: file.name, path: file.name },
      bytes,
      file
    );
    await this.ensureEngineForReplay();
    return this.state;
  }

  async recomputeAsNew() {
    await this.hostOk({ op: "recompute_as_new" });
    return this.state;
  }

  async exportFigure(format, scale) {
    const command = { op: "export", format };
    if (format === "png") command.scale = scale ?? 4;
    const result = await this.hostOk(command);
    return result.payload;
  }

  async exportScript() {
    const result = await this.hostOk({ op: "export_script" });
    return result.payload;
  }

  async create(options) {
    const file = options.file;
    await this.importFile(file, options.path || file.name);
    const draft = {};
    for (const key of [
      "channel",
      "sample_rate_hz",
      "sample_interval_s",
      "time_column",
      "start_time",
      "csv_header",
      "unit",
      "gain",
      "offset",
      "repairs",
    ]) {
      if (options[key] !== undefined) draft[key] = options[key];
    }
    if (Object.keys(draft).length) await this.configureImport(draft);
    if (!this.state?.draft?.can_confirm) {
      const needs = this.state?.draft?.needs || [];
      throw new Error(
        needs.length
          ? `the import still needs ${needs.join(" and ")}`
          : "the import cannot be confirmed"
      );
    }
    await this.confirmImport();
    const analysis = {};
    if (options.start != null) analysis.start = options.start;
    if (options.stop != null) analysis.stop = options.stop;
    if (options.settings) analysis.settings = options.settings;
    if (options.uncertainty) analysis.uncertainty = options.uncertainty;
    if (Object.keys(analysis).length) await this.setAnalysis(analysis);
    await this.compute();
    const storage = options.storage || "embedded";
    const archive = await this.save(storage, options.path || file.name);
    return { state: this.state, archive };
  }

  async replay(sessionFile, sourceFile) {
    await this.openSession(sessionFile);
    if (this.state?.replay?.status === "needs_source") {
      if (!sourceFile) {
        return this.replayReport();
      }
      await this.provideSource(sourceFile);
    }
    await this.ensureEngineForReplay();
    if (this.replayNeedsCompute()) await this.compute();
    return this.replayReport();
  }

  replayReport() {
    const result = this.state?.result || {};
    const replay = this.state?.replay || {};
    return {
      status: replay.status || null,
      reasons: replay.reasons || [],
      backend_change: replay.backend_change || null,
      engine_label: result.engine_label || null,
      plan_digest: result.plan_digest || null,
      comparison: result.comparison || null,
    };
  }

  async exportSession(sessionFile, format, sourceFile) {
    await this.openSession(sessionFile);
    if (this.state?.replay?.status === "needs_source") {
      if (!sourceFile) throw new Error("this linked session needs the source file");
      await this.provideSource(sourceFile);
    }
    if (this.replayNeedsCompute()) await this.compute();
    if (format === "script") return this.exportScript();
    return this.exportFigure(format, 4);
  }
}
