//! WebAssembly binding for one host document.
//!
//! Commands travel as JSON text. Payloads travel as ``Uint8Array``. SpecKit
//! still computes every spectrum, the uncertainty and the plan digest.

#![forbid(unsafe_code)]

use js_sys::{Object, Reflect, Uint8Array};
use speckit_host::document::Document;
use wasm_bindgen::prelude::*;

fn js_err(message: impl ToString) -> JsError {
    JsError::new(&message.to_string())
}

/// One open session. Commands follow `docs/reference/host-contract.md`.
#[wasm_bindgen]
pub struct HostDocument {
    inner: Document,
}

#[wasm_bindgen]
impl HostDocument {
    /// Create a document. ``undefined`` or ``null`` means no decoded-value cap.
    #[wasm_bindgen(constructor)]
    pub fn new(max_decoded_values: Option<u64>) -> HostDocument {
        HostDocument {
            inner: Document::new(max_decoded_values),
        }
    }

    /// Run one JSON command with its ``Uint8Array`` payload.
    ///
    /// The returned object has ``json`` and ``payload``. The payload is copied
    /// once into a new ``Uint8Array``.
    pub fn call(&mut self, json: &str, payload: &[u8]) -> Result<JsValue, JsError> {
        let result = self.inner.call(json, payload);
        let object = Object::new();
        Reflect::set(
            &object,
            &JsValue::from_str("json"),
            &JsValue::from_str(&result.json),
        )
        .map_err(|_| js_err("could not set reply json"))?;
        let bytes = Uint8Array::new_with_length(result.payload.len() as u32);
        bytes.copy_from(&result.payload);
        Reflect::set(&object, &JsValue::from_str("payload"), &bytes.into())
            .map_err(|_| js_err("could not set reply payload"))?;
        Ok(object.into())
    }

    /// Host WebAssembly heap size in bytes. Linear memory does not shrink.
    pub fn heap_bytes(&self) -> u64 {
        #[cfg(target_arch = "wasm32")]
        {
            (core::arch::wasm32::memory_size(0) as u64).saturating_mul(65536)
        }
        #[cfg(not(target_arch = "wasm32"))]
        {
            0
        }
    }
}
