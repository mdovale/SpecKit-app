//! One open session and the commands that change it.
//!
//! `docs/reference/host-contract.md` lists every command and reply.

use serde_json::{Value, json};

/// Outcome of one command. `json` always holds an object with `ok`.
#[derive(Clone, Debug, PartialEq)]
pub struct CallResult {
    pub ok: bool,
    pub json: String,
    pub payload: Vec<u8>,
}

impl CallResult {
    pub fn success(mut reply: Value, payload: Vec<u8>) -> Self {
        reply["ok"] = Value::Bool(true);
        Self {
            ok: true,
            json: reply.to_string(),
            payload,
        }
    }

    pub fn failure(code: &str, message: &str) -> Self {
        Self {
            ok: false,
            json: json!({"ok": false, "error": {"code": code, "message": message}}).to_string(),
            payload: Vec::new(),
        }
    }
}

/// The state behind one window or page.
#[derive(Debug)]
pub struct Document {
    #[allow(dead_code)]
    max_decoded_values: Option<u64>,
}

impl Document {
    pub fn new(max_decoded_values: Option<u64>) -> Self {
        Self { max_decoded_values }
    }

    /// Run one JSON command with its binary payload.
    pub fn call(&mut self, command: &str, _payload: &[u8]) -> CallResult {
        let Ok(command) = serde_json::from_str::<Value>(command) else {
            return CallResult::failure("bad_command", "the command is not valid JSON");
        };
        let op = command["op"].as_str().unwrap_or_default();
        CallResult::failure("bad_command", &format!("unknown command '{op}'"))
    }
}
