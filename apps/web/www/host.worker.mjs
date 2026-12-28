/* Host Worker: one HostDocument. Decoding and drawing stay off the page. */

import init, { HostDocument } from "./pkg/speckit_web.js";

const CAP = 8388608;

let documentHandle = null;

function heapBytes() {
  try {
    return documentHandle ? Number(documentHandle.heap_bytes()) : 0;
  } catch (_err) {
    return 0;
  }
}

function post(message, transfer) {
  self.postMessage(message, transfer || []);
}

async function boot() {
  await init();
  documentHandle = new HostDocument(BigInt(CAP));
  post({ type: "ready", heap_bytes: heapBytes() });
}

self.onmessage = async (event) => {
  const msg = event.data || {};
  try {
    if (msg.cmd === "boot") {
      await boot();
      return;
    }
    if (!documentHandle) {
      throw new Error("the host is not ready");
    }
    if (msg.cmd === "heap") {
      post({ type: "heap", id: msg.id, heap_bytes: heapBytes() });
      return;
    }
    if (msg.cmd === "reset") {
      documentHandle.free();
      documentHandle = new HostDocument(BigInt(CAP));
      post({ type: "reset", id: msg.id, heap_bytes: heapBytes() });
      return;
    }
    if (msg.cmd === "call") {
      const payload = msg.payload instanceof Uint8Array ? msg.payload : new Uint8Array();
      let result;
      try {
        result = documentHandle.call(msg.json, payload);
      } catch (err) {
        documentHandle = null;
        throw err;
      }
      const out = result.payload instanceof Uint8Array ? result.payload : new Uint8Array(result.payload);
      const copy = new Uint8Array(out.byteLength);
      copy.set(out);
      post(
        {
          type: "reply",
          id: msg.id,
          json: result.json,
          payload: copy,
          heap_bytes: heapBytes(),
        },
        [copy.buffer]
      );
      return;
    }
    throw new Error(`unknown host command ${msg.cmd}`);
  } catch (err) {
    post({
      type: "error",
      id: msg.id,
      error: String(err && err.message ? err.message : err),
      heap_bytes: heapBytes(),
    });
  }
};
