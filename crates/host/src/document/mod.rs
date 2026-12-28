//! One open session and the commands that change it.
//!
//! `docs/reference/host-contract.md` lists every command and reply.
//! SpecKit estimates every spectrum. This module stores, checks and draws.

mod page;
mod script;

use std::collections::BTreeMap;
use std::sync::Arc;

use serde_json::{Map, Value, json};
use speckit_format::Arrays;
use speckit_format::layout::FigureLayout;
use speckit_format::session::{
    Analysis, Backend, CachedArray, Engine, Figure, Manifest, RateOrigin, SCHEMA, Selection,
    Signal, Source, SourceFormat, StartTime, Storage, Uncertainty, UncertaintyKind, is_rfc3339,
};
use speckit_render::{DEFAULT_FONT, FontBytes, render, to_pdf, to_png, to_svg};

use crate::hash::{looks_like_sha256, sha256_hex};
use crate::import::{
    CsvHeader, DecodeOptions, Finding, ImportError, Limits, Probe, decode_channel, probe,
};
use crate::npy::write_f64_le;
use crate::request::{Ledger, REQUEST_SCHEMA, Rejection, Reply, RequestKind};
use crate::session::{
    LinkedStatus, Session, SessionError, SessionLimits, compare_pins, read_session, verify_linked,
    write_session,
};

use self::page::{asd_unit, band_label, default_layout};
use self::script::export_script;

const DEST: &str = "spectrum";
const ARRAY_NAMES: [&str; 9] = [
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
const SESSION_BYTES_PER_VALUE: u64 = 128;
const SESSION_HEADER_BYTES: u64 = 64 * 1024;
const SESSION_UNCAPPED_BYTES: u64 = 64 * 1024 * 1024 * 1024;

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

    fn failure_extra(code: &str, message: &str, extra: Value) -> Self {
        let mut error = json!({"code": code, "message": message});
        if let (Some(dst), Some(src)) = (error.as_object_mut(), extra.as_object()) {
            for (key, value) in src {
                dst.insert(key.clone(), value.clone());
            }
        }
        Self {
            ok: false,
            json: json!({"ok": false, "error": error}).to_string(),
            payload: Vec::new(),
        }
    }
}

#[derive(Clone, Debug)]
struct Draft {
    session_id: String,
    name: String,
    path: Option<String>,
    bytes: Arc<[u8]>,
    format: SourceFormat,
    sha256: String,
    probe: Probe,
    channel: Option<String>,
    sample_rate_hz: Option<f64>,
    sample_interval_s: Option<f64>,
    time_column: Option<String>,
    start_time: Option<StartTime>,
    csv_header: CsvHeader,
    unit: String,
    gain: f64,
    offset: f64,
    repairs: Vec<Value>,
}

#[derive(Clone, Debug)]
struct OpenSignal {
    source: Source,
    source_bytes: Option<Arc<[u8]>>,
    signal: Signal,
    samples: Option<Arc<[f64]>>,
    findings: Vec<Finding>,
}

#[derive(Clone, Debug)]
struct DrawnResult {
    revision: u64,
    current: bool,
    historical: bool,
    engine: Engine,
    plan_digest: String,
    arrays: Arrays,
    layout: Option<FigureLayout>,
    page_error: Option<String>,
    analysis_id: String,
    comparison: Option<Value>,
    settings: Map<String, Value>,
    uncertainty: Uncertainty,
    selection: Selection,
    signal: Signal,
    source: Source,
}

#[derive(Clone, Debug)]
struct ReplayState {
    status: String,
    reasons: Vec<Value>,
    saved_analysis_id: String,
    expected_digest: Option<String>,
    backend_change: Option<(String, String)>,
}

#[derive(Clone, Debug)]
struct SavedBundle {
    analyses: Vec<Analysis>,
    figures: Vec<Figure>,
    arrays: BTreeMap<String, BTreeMap<String, Vec<f64>>>,
    selections: Vec<Selection>,
}

/// The state behind one window or page.
#[derive(Debug)]
pub struct Document {
    max_decoded_values: Option<u64>,
    session_id: Option<String>,
    title: String,
    revision: u64,
    dirty: bool,
    storage: Option<String>,
    draft: Option<Draft>,
    open: Option<OpenSignal>,
    start: u64,
    stop: u64,
    settings: Map<String, Value>,
    uncertainty: Uncertainty,
    engine: Option<Engine>,
    ledger: Ledger,
    pending: Option<(u64, RequestKind)>,
    result: Option<DrawnResult>,
    replay: Option<ReplayState>,
    saved: SavedBundle,
    next_src: u64,
    next_sig: u64,
    next_sel: u64,
    next_an: u64,
    next_fig: u64,
    selection_id: String,
    analysis_id: String,
    figure_id: String,
    signal_id: String,
    source_id: String,
    opened: bool,
    consent_new: bool,
    parse_count: u64,
}

impl Document {
    pub fn new(max_decoded_values: Option<u64>) -> Self {
        Self {
            max_decoded_values,
            session_id: None,
            title: String::new(),
            revision: 0,
            dirty: false,
            storage: None,
            draft: None,
            open: None,
            start: 0,
            stop: 0,
            settings: default_settings(),
            uncertainty: Uncertainty {
                kind: UncertaintyKind::Analytic,
                sigma: 1,
            },
            engine: None,
            ledger: Ledger::new(0),
            pending: None,
            result: None,
            replay: None,
            saved: SavedBundle {
                analyses: Vec::new(),
                figures: Vec::new(),
                arrays: BTreeMap::new(),
                selections: Vec::new(),
            },
            next_src: 1,
            next_sig: 1,
            next_sel: 1,
            next_an: 1,
            next_fig: 1,
            selection_id: String::new(),
            analysis_id: String::new(),
            figure_id: String::new(),
            signal_id: String::new(),
            source_id: String::new(),
            opened: false,
            consent_new: false,
            parse_count: 0,
        }
    }

    #[cfg(test)]
    pub(crate) fn parse_count(&self) -> u64 {
        self.parse_count
    }

    /// Run one JSON command with its binary payload.
    pub fn call(&mut self, command: &str, payload: &[u8]) -> CallResult {
        let Ok(command) = serde_json::from_str::<Value>(command) else {
            return CallResult::failure("bad_command", "the command is not valid JSON");
        };
        let Some(op) = command.get("op").and_then(Value::as_str) else {
            return CallResult::failure("bad_command", "the command has no op");
        };
        match op {
            "state" => self.ok_state(json!({})),
            "import" => self.import(&command, payload),
            "configure_import" => self.configure_import(&command),
            "confirm_import" => self.confirm_import(),
            "discard_import" => self.discard_import(),
            "set_analysis" => self.set_analysis(&command),
            "set_engine" => self.set_engine(&command),
            "compute_request" => self.compute_request(),
            "accept_reply" => self.accept_reply(&command, payload),
            "cancel" => self.cancel(),
            "engine_restarted" => self.engine_restarted(&command),
            "page" => self.page(&command, false),
            "export" => self.page(&command, true),
            "table" => self.table(),
            "save" => self.save(&command),
            "open" => self.open_session(&command, payload),
            "provide_source" => self.provide_source(&command, payload),
            "recompute_as_new" => self.recompute_as_new(),
            "export_script" => self.export_script_cmd(),
            other => CallResult::failure("bad_command", &format!("unknown command '{other}'")),
        }
    }

    fn limits(&self) -> Limits {
        match self.max_decoded_values {
            Some(n) => Limits::new(n),
            None => Limits::new(u64::MAX / 16),
        }
    }

    fn session_limits(&self) -> SessionLimits {
        match self.max_decoded_values {
            Some(n) => {
                let member = n
                    .saturating_mul(SESSION_BYTES_PER_VALUE)
                    .saturating_add(SESSION_HEADER_BYTES);
                SessionLimits::new(member, member.saturating_mul(4))
            }
            None => SessionLimits::new(SESSION_UNCAPPED_BYTES, SESSION_UNCAPPED_BYTES),
        }
    }

    fn ok_state(&self, mut reply: Value) -> CallResult {
        reply["state"] = self.state_value();
        CallResult::success(reply, Vec::new())
    }

    fn import(&mut self, command: &Value, payload: &[u8]) -> CallResult {
        let Some(session_id) = command.get("session_id").and_then(Value::as_str) else {
            return CallResult::failure("bad_command", "import needs a session_id");
        };
        if session_id.is_empty() {
            return CallResult::failure("bad_command", "session_id must not be empty");
        }
        let Some(name) = command.get("name").and_then(Value::as_str) else {
            return CallResult::failure("bad_command", "import needs a file name");
        };
        if !safe_file_name(name) {
            return CallResult::failure("unsafe_path", "the file name must be a single file name");
        }
        let format = match format_from_name(name) {
            Ok(format) => format,
            Err(message) => return CallResult::failure("unsupported", &message),
        };
        if format == SourceFormat::Hdf5 {
            return CallResult::failure("unsupported", "HDF5 is out of scope");
        }
        let path = match command.get("path") {
            None | Some(Value::Null) => None,
            Some(Value::String(text)) => Some(text.clone()),
            _ => return CallResult::failure("bad_command", "path must be a string or null"),
        };
        let options = DecodeOptions::default();
        self.parse_count = self.parse_count.saturating_add(1);
        let probed = match probe(payload, format, &self.limits(), &options) {
            Ok(probed) => probed,
            Err(err) => return import_failure(err),
        };
        self.draft = Some(Draft {
            session_id: session_id.to_string(),
            name: name.to_string(),
            path,
            bytes: Arc::from(payload),
            format,
            sha256: probed.sha256.clone(),
            channel: default_channel(&probed),
            sample_rate_hz: probed.sample_rate_hz,
            sample_interval_s: None,
            time_column: None,
            start_time: None,
            csv_header: CsvHeader::Detect,
            unit: String::new(),
            gain: 1.0,
            offset: 0.0,
            repairs: Vec::new(),
            probe: probed,
        });
        self.ok_state(json!({}))
    }

    fn configure_import(&mut self, command: &Value) -> CallResult {
        let Some(draft) = self.draft.as_ref() else {
            return CallResult::failure("no_draft", "there is no import draft to configure");
        };
        let previous_rate = draft.sample_rate_hz;
        let previous_interval = draft.sample_interval_s;
        let previous_time = draft.time_column.clone();
        let previous_header = draft.csv_header;
        let mut next = draft.clone();
        if let Err(err) = apply_draft_fields(&mut next, command) {
            return err;
        }
        if next.time_column.is_some() && next.start_time.is_some() {
            return CallResult::failure(
                "bad_command",
                "a time column already gives the start time",
            );
        }
        if next.sample_rate_hz.is_some() && next.sample_interval_s.is_some() {
            return CallResult::failure(
                "bad_command",
                "supply a sample rate or a sample interval, not both",
            );
        }
        if let Err(err) = check_repairs(&next.repairs) {
            return err;
        }
        let reparse = next.sample_rate_hz != previous_rate
            || next.sample_interval_s != previous_interval
            || next.time_column != previous_time
            || next.csv_header != previous_header;
        if reparse {
            let options = draft_options(&next);
            self.parse_count = self.parse_count.saturating_add(1);
            match probe(&next.bytes, next.format, &self.limits(), &options) {
                Ok(probed) => next.probe = probed,
                Err(err) => return import_failure(err),
            }
        }
        if let Some(channel) = &next.channel
            && !channel_known(&next.probe, Some(channel))
        {
            return CallResult::failure("unknown_channel", &format!("unknown channel '{channel}'"));
        }
        if next.format == SourceFormat::Wav
            || next.sample_interval_s.is_some()
            || next.time_column.is_some()
        {
            next.sample_rate_hz = next.probe.sample_rate_hz;
        }
        self.draft = Some(next);
        self.ok_state(json!({}))
    }

    fn confirm_import(&mut self) -> CallResult {
        let Some(draft) = self.draft.clone() else {
            return CallResult::failure("no_draft", "there is no import draft to confirm");
        };
        let needs = draft_needs(&draft);
        if !needs.is_empty() {
            return CallResult::failure(
                "incomplete_import",
                &format!("the import still needs {}", needs.join(" and ")),
            );
        }
        if has_time_refusal(&draft.probe.findings) {
            return CallResult::failure(
                "time_not_uniform",
                "gaps or non-uniform timestamps prevent one sample rate from describing this record",
            );
        }
        let Some(rate) = draft.probe.sample_rate_hz.or(draft.sample_rate_hz) else {
            return CallResult::failure("missing_rate", "the host never fills in a sample rate");
        };
        let origin = draft.probe.rate_origin.unwrap_or(RateOrigin::User);
        let options = draft_options(&draft);
        self.parse_count = self.parse_count.saturating_add(1);
        let samples = match decode_channel(
            &draft.bytes,
            draft.format,
            draft.channel.as_deref(),
            &self.limits(),
            &options,
        ) {
            Ok(samples) => samples,
            Err(err) => return import_failure(err),
        };
        let n_samples = samples.len() as u64;
        self.session_id = Some(draft.session_id.clone());
        self.title = draft.name.clone();
        self.revision = 1;
        self.dirty = true;
        self.storage = None;
        self.opened = false;
        self.consent_new = false;
        self.replay = None;
        self.result = None;
        self.pending = None;
        self.ledger.restart_session(1);
        self.saved = SavedBundle {
            analyses: Vec::new(),
            figures: Vec::new(),
            arrays: BTreeMap::new(),
            selections: Vec::new(),
        };
        self.next_src = 1;
        self.next_sig = 1;
        self.next_sel = 1;
        self.next_an = 1;
        self.next_fig = 1;
        self.source_id = self.alloc_src();
        self.signal_id = self.alloc_sig();
        self.selection_id = self.alloc_sel();
        self.analysis_id = self.alloc_an();
        self.figure_id = self.alloc_fig();
        self.start = 0;
        self.stop = n_samples;
        self.settings = default_settings();
        self.uncertainty = Uncertainty {
            kind: UncertaintyKind::Analytic,
            sigma: 1,
        };
        let storage = Storage::Embedded {
            member: format!("sources/{}/{}", self.source_id, draft.name),
        };
        self.open = Some(OpenSignal {
            source: Source {
                id: self.source_id.clone(),
                original_name: draft.name,
                format: draft.format,
                sha256: draft.sha256,
                byte_len: draft.bytes.len() as u64,
                storage,
            },
            source_bytes: Some(draft.bytes),
            signal: Signal {
                id: self.signal_id.clone(),
                source_id: self.source_id.clone(),
                channel: draft.channel,
                n_samples,
                sample_rate_hz: rate,
                rate_origin: origin,
                time_column: draft.time_column,
                sample_interval_s: draft.sample_interval_s,
                start_time: draft.start_time,
                unit: draft.unit,
                gain: draft.gain,
                offset: draft.offset,
                repairs: draft.repairs,
                csv_header: csv_header_for_format(draft.format, draft.csv_header),
            },
            samples: Some(Arc::from(samples)),
            findings: draft.probe.findings,
        });
        self.draft = None;
        self.ok_state(json!({}))
    }

    fn discard_import(&mut self) -> CallResult {
        self.draft = None;
        self.ok_state(json!({}))
    }

    fn set_analysis(&mut self, command: &Value) -> CallResult {
        if self.open.is_none() {
            return CallResult::failure("no_session", "open or confirm a record before editing");
        }
        let n_samples = self.open.as_ref().unwrap().signal.n_samples;
        let mut start = self.start;
        let mut stop = self.stop;
        let mut settings = self.settings.clone();
        let mut uncertainty = self.uncertainty.clone();
        if let Some(value) = command.get("start") {
            let Some(parsed) = value.as_u64() else {
                return CallResult::failure("bad_command", "start must be a sample index");
            };
            start = parsed;
        }
        if let Some(value) = command.get("stop") {
            let Some(parsed) = value.as_u64() else {
                return CallResult::failure("bad_command", "stop must be a sample index");
            };
            stop = parsed;
        }
        if !(start < stop && stop <= n_samples) {
            return CallResult::failure(
                "bad_range",
                "the sample range must satisfy start < stop and stop at most the record length",
            );
        }
        if let Some(value) = command.get("settings") {
            let Some(map) = value.as_object() else {
                return CallResult::failure("bad_command", "settings must be an object");
            };
            for (key, item) in map {
                if !known_setting(key) {
                    return CallResult::failure(
                        "bad_command",
                        &format!("unknown SpectrumAnalyzer setting '{key}'"),
                    );
                }
                settings.insert(key.clone(), item.clone());
            }
        }
        if let Some(value) = command.get("uncertainty") {
            match parse_uncertainty(value) {
                Ok(parsed) => uncertainty = parsed,
                Err(err) => return err,
            }
        }
        if start == self.start
            && stop == self.stop
            && settings == self.settings
            && uncertainty == self.uncertainty
        {
            return self.ok_state(json!({}));
        }
        self.maybe_fork_saved();
        self.start = start;
        self.stop = stop;
        self.settings = settings;
        self.uncertainty = uncertainty;
        self.bump_revision();
        self.clear_replay_after_edit();
        if let Some(result) = &mut self.result {
            result.current = false;
        }
        self.ok_state(json!({}))
    }

    fn set_engine(&mut self, command: &Value) -> CallResult {
        let Some(engine_value) = command.get("engine") else {
            return CallResult::failure("bad_command", "set_engine needs an engine object");
        };
        let engine: Engine = match serde_json::from_value(engine_value.clone()) {
            Ok(engine) => engine,
            Err(_) => {
                return CallResult::failure("bad_command", "the engine record is not valid");
            }
        };
        self.engine = Some(engine);
        self.refresh_replay();
        self.ok_state(json!({}))
    }

    fn compute_request(&mut self) -> CallResult {
        let Some(open) = &self.open else {
            return CallResult::failure("no_session", "there is no open record to compute");
        };
        if let Some(replay) = &self.replay
            && replay.status == "mismatch"
            && !self.consent_new
        {
            return CallResult::failure(
                "replay_mismatch",
                "a pin or the plan digest differs; start a new analysis to recompute",
            );
        }
        if let Some(replay) = &self.replay
            && (replay.status == "needs_source" || replay.status == "needs_engine")
        {
            return CallResult::failure(
                "replay_not_ready",
                "replay still needs the source file or an engine description",
            );
        }
        let Some(samples) = open.samples.as_ref() else {
            return CallResult::failure("needs_source", "the source samples are not available");
        };
        if open.signal.repairs.is_empty()
            && range_has_nonfinite(
                samples,
                self.start,
                self.stop,
                open.signal.gain,
                open.signal.offset,
            )
        {
            return CallResult::failure(
                "nonfinite_samples",
                "the analyzed range contains NaN or infinity; record a repair or choose another range",
            );
        }
        let id = self.ledger.issue(DEST, RequestKind::Full);
        self.pending = Some((id.0, RequestKind::Full));
        let expected = self
            .replay
            .as_ref()
            .and_then(|replay| replay.expected_digest.clone());
        let request = json!({
            "schema": REQUEST_SCHEMA,
            "id": id.0,
            "op": "compute",
            "revision": self.revision,
            "destination": DEST,
            "kind": "full",
            "sample_rate_hz": open.signal.sample_rate_hz,
            "start": self.start,
            "stop": self.stop,
            "gain": open.signal.gain,
            "offset": open.signal.offset,
            "repairs": open.signal.repairs,
            "settings": self.settings,
            "uncertainty": self.uncertainty,
            "expected_plan_digest": expected,
        });
        let payload = f64_bytes(samples);
        let mut reply = json!({"request": request});
        reply["state"] = self.state_value();
        CallResult::success(reply, payload)
    }

    fn accept_reply(&mut self, command: &Value, payload: &[u8]) -> CallResult {
        let Some(header) = command.get("reply") else {
            return CallResult::failure("bad_command", "accept_reply needs the engine reply");
        };
        let parsed = match parse_engine_reply(header) {
            Ok(parsed) => parsed,
            Err(err) => return err,
        };
        let success_arrays = if parsed.ok && !parsed.digest_mismatch {
            match validate_success_reply(&parsed, payload) {
                Ok(arrays) => Some(arrays),
                Err(err) => return err,
            }
        } else if parsed.ok {
            if let Err(err) = validate_engine_and_digest(&parsed) {
                return err;
            }
            None
        } else {
            None
        };
        match self.ledger.accept(&parsed.ledger) {
            Ok(_) => {}
            Err(reason) => {
                let mut reply = json!({
                    "accepted": false,
                    "reason": rejection_reason(&reason),
                });
                reply["state"] = self.state_value();
                return CallResult::success(reply, Vec::new());
            }
        }
        self.pending = None;
        if parsed.digest_mismatch {
            if let Some(replay) = &mut self.replay {
                replay.status = "mismatch".into();
                replay.reasons.push(json!({
                    "code": "plan_digest",
                    "message": "the rebuilt plan digest does not match the saved digest",
                    "saved": replay.expected_digest,
                    "current": parsed.plan_digest,
                }));
            }
            let mut reply = json!({
                "accepted": false,
                "reason": "digest_mismatch",
            });
            reply["state"] = self.state_value();
            return CallResult::success(reply, Vec::new());
        }
        if !parsed.ok {
            return CallResult::failure(
                "engine_error",
                parsed
                    .error
                    .as_deref()
                    .unwrap_or("the engine could not compute the spectrum"),
            );
        }
        let arrays = success_arrays.expect("success arrays were validated");
        let engine = parsed
            .engine
            .clone()
            .expect("success reply engine was validated");
        let Some(open) = self.open.clone() else {
            return CallResult::failure("no_session", "there is no open record");
        };
        let n_samples = self.stop.saturating_sub(self.start);
        let clipped = clipped_lower(&arrays);
        let (layout, page_error) = match default_layout(
            &arrays,
            &open.signal.unit,
            &self.uncertainty,
            n_samples,
            clipped,
            &engine_label(engine.backend),
        ) {
            Ok(layout) => (Some(layout), None),
            Err(err) => (None, Some(err.message)),
        };
        let comparison = self.saved_comparison(&arrays);
        if let Some(replay) = &mut self.replay
            && replay.status == "ready"
            && !self.consent_new
        {
            replay.status = "verified".into();
            replay.expected_digest = None;
        }
        self.result = Some(DrawnResult {
            revision: self.revision,
            current: true,
            historical: false,
            engine,
            plan_digest: parsed.plan_digest,
            arrays,
            layout,
            page_error: page_error.clone(),
            analysis_id: self.analysis_id.clone(),
            comparison,
            settings: self.settings.clone(),
            uncertainty: self.uncertainty.clone(),
            selection: Selection {
                id: self.selection_id.clone(),
                name: "all".into(),
                start: self.start,
                stop: self.stop,
            },
            signal: open.signal,
            source: open.source,
        });
        let mut reply = json!({"accepted": true});
        if let Some(message) = page_error {
            reply["page_error"] = json!(message);
        }
        reply["state"] = self.state_value();
        CallResult::success(reply, Vec::new())
    }

    fn cancel(&mut self) -> CallResult {
        self.ledger.cancel();
        self.pending = None;
        self.ok_state(json!({}))
    }

    fn engine_restarted(&mut self, _command: &Value) -> CallResult {
        self.ledger.restart_engine();
        self.pending = None;
        self.ok_state(json!({}))
    }

    fn page(&self, command: &Value, export: bool) -> CallResult {
        if export && !self.can_export() {
            return CallResult::failure(
                "not_exportable",
                "export needs a full result that matches the current settings",
            );
        }
        let Some(result) = &self.result else {
            return CallResult::failure("no_result", "there is no spectrum to draw");
        };
        let Some(layout) = &result.layout else {
            return CallResult::failure(
                "no_page",
                result
                    .page_error
                    .as_deref()
                    .unwrap_or("this result has no page"),
            );
        };
        let Some(format) = command.get("format").and_then(Value::as_str) else {
            return CallResult::failure("bad_command", "page needs a format");
        };
        let scale = command.get("scale").and_then(Value::as_f64).unwrap_or(1.0);
        let metadata = self.export_metadata(result);
        let mut fonts = FontBytes::new();
        fonts.insert("body".into(), DEFAULT_FONT.to_vec());
        let page = match render(layout, &result.arrays, &fonts, &metadata) {
            Ok(page) => page,
            Err(err) => {
                return CallResult::failure("render_error", &err.to_string());
            }
        };
        if !page.report.text_overhang.is_empty() {
            return CallResult::failure("render_error", "text on the default page leaves the page");
        }
        let bytes = match format {
            "png" => match to_png(&page, scale) {
                Ok(bytes) => bytes,
                Err(err) => return CallResult::failure("render_error", &err.to_string()),
            },
            "svg" => match to_svg(&page) {
                Ok(text) => text.into_bytes(),
                Err(err) => return CallResult::failure("render_error", &err.to_string()),
            },
            "pdf" => match to_pdf(&page) {
                Ok(bytes) => bytes,
                Err(err) => return CallResult::failure("render_error", &err.to_string()),
            },
            other => {
                return CallResult::failure(
                    "bad_command",
                    &format!("format must be png, svg or pdf, not '{other}'"),
                );
            }
        };
        let mut reply = json!({});
        reply["state"] = self.state_value();
        CallResult::success(reply, bytes)
    }

    fn table(&self) -> CallResult {
        let Some(result) = &self.result else {
            return CallResult::failure("no_result", "there is no spectrum table");
        };
        let asd_u = asd_unit(&result.signal.unit);
        let mut columns = Vec::new();
        for name in ARRAY_NAMES {
            let values = result.arrays.get(name).cloned().unwrap_or_default();
            let json_values: Vec<Value> = values
                .iter()
                .map(|v| if v.is_finite() { json!(v) } else { Value::Null })
                .collect();
            let col_unit = match name {
                "f" => "Hz",
                "asd" | "asd_dev" | "asd_emp_dev" | "band_lower" | "band_upper" => asd_u.as_str(),
                _ => "",
            };
            columns.push(json!({"name": name, "unit": col_unit, "values": json_values}));
        }
        CallResult::success(
            json!({
                "columns": columns,
                "engine_label": engine_label(result.engine.backend),
                "summary": result_summary(result),
            }),
            Vec::new(),
        )
    }

    fn save(&mut self, command: &Value) -> CallResult {
        let Some(open) = &self.open else {
            return CallResult::failure("no_session", "there is no session to save");
        };
        let Some(storage_name) = command.get("storage").and_then(Value::as_str) else {
            return CallResult::failure("bad_command", "save needs storage embedded or linked");
        };
        let path = command
            .get("path")
            .and_then(Value::as_str)
            .map(str::to_string);
        let storage = match storage_name {
            "embedded" => Storage::Embedded {
                member: format!("sources/{}/{}", open.source.id, open.source.original_name),
            },
            "linked" => {
                let Some(path) = path.clone().or_else(|| {
                    if let Storage::Linked { path_hint } = &open.source.storage {
                        Some(path_hint.clone())
                    } else {
                        None
                    }
                }) else {
                    return CallResult::failure("bad_command", "linked save needs a path");
                };
                Storage::Linked { path_hint: path }
            }
            other => {
                return CallResult::failure(
                    "bad_command",
                    &format!("storage must be embedded or linked, not '{other}'"),
                );
            }
        };
        let session = match self.build_session(storage) {
            Ok(session) => session,
            Err(err) => return err,
        };
        if let Err(err) = self.refuse_unopenable(&session) {
            return err;
        }
        let bytes = match write_session(&session) {
            Ok(bytes) => bytes,
            Err(err) => return session_failure(err),
        };
        if bytes.len() as u64 > self.session_limits().max_total_inflated_bytes {
            return CallResult::failure(
                "over_limit",
                "this archive is larger than a session that open would accept",
            );
        }
        self.storage = Some(storage_name.to_string());
        if let Some(open) = &mut self.open {
            open.source.storage = session.manifest.sources[0].storage.clone();
        }
        self.capture_saved(&session);
        self.dirty = false;
        let mut reply = json!({});
        reply["state"] = self.state_value();
        CallResult::success(reply, bytes)
    }

    fn open_session(&mut self, command: &Value, payload: &[u8]) -> CallResult {
        let Some(name) = command.get("name").and_then(Value::as_str) else {
            return CallResult::failure("bad_command", "open needs a name");
        };
        let session = match read_session(payload, &self.session_limits()) {
            Ok(session) => session,
            Err(err) => return session_failure(err),
        };
        if let Err(err) = check_manifest_repairs(&session.manifest) {
            return err;
        }
        self.load_opened(name, session);
        self.ok_state(json!({}))
    }

    fn provide_source(&mut self, command: &Value, payload: &[u8]) -> CallResult {
        let Some(open) = self.open.clone() else {
            return CallResult::failure("no_session", "there is no open session");
        };
        if command.get("name").is_some()
            && !command["name"].is_string()
            && !command["name"].is_null()
        {
            return CallResult::failure("bad_command", "provide_source name must be a string");
        }
        let path = match command.get("path") {
            None | Some(Value::Null) => None,
            Some(Value::String(text)) => Some(text.clone()),
            _ => return CallResult::failure("bad_command", "path must be a string or null"),
        };
        match verify_linked(&open.source, Some(payload)) {
            LinkedStatus::Match => {}
            LinkedStatus::Missing => {
                return CallResult::failure("missing_source", "the linked source file is missing");
            }
            LinkedStatus::WrongLength { expected, actual } => {
                return CallResult::failure_extra(
                    "source_length",
                    &format!("the source length is {actual} bytes, saved length is {expected}"),
                    json!({"saved": expected, "current": actual}),
                );
            }
            LinkedStatus::WrongChecksum { expected, actual } => {
                return CallResult::failure_extra(
                    "source_checksum",
                    "the source checksum does not match the saved checksum",
                    json!({"saved": expected, "current": actual}),
                );
            }
        }
        let options = signal_options(&open.signal);
        self.parse_count = self.parse_count.saturating_add(1);
        let samples = match decode_channel(
            payload,
            open.source.format,
            open.signal.channel.as_deref(),
            &self.limits(),
            &options,
        ) {
            Ok(samples) => samples,
            Err(err) => return import_failure(err),
        };
        if let Some(open) = &mut self.open {
            open.source_bytes = Some(Arc::from(payload));
            open.samples = Some(Arc::from(samples));
            if let Some(path) = path
                && let Storage::Linked { path_hint } = &mut open.source.storage
            {
                *path_hint = path;
            }
        }
        if self.consent_new || (self.opened && self.dirty) {
            if self
                .replay
                .as_ref()
                .is_some_and(|replay| replay.status == "needs_source")
            {
                self.replay = None;
            }
        } else {
            self.refresh_replay();
        }
        self.ok_state(json!({}))
    }

    fn recompute_as_new(&mut self) -> CallResult {
        if self.open.is_none() {
            return CallResult::failure("no_session", "there is no session to recompute");
        }
        if !self.opened && self.saved.analyses.is_empty() {
            return CallResult::failure("bad_command", "recompute_as_new needs a saved analysis");
        }
        if self.replay.as_ref().is_some_and(|replay| {
            replay.reasons.iter().any(|reason| {
                reason["code"] == "source_unreadable" || reason["code"] == "over_limit"
            })
        }) {
            return CallResult::failure(
                "source_unreadable",
                "the saved source cannot be decoded, so a new analysis cannot start",
            );
        }
        self.fork_analysis();
        self.consent_new = true;
        self.clear_replay_after_edit();
        self.bump_revision();
        if let Some(result) = &mut self.result {
            result.current = false;
            result.historical = true;
        }
        self.ok_state(json!({}))
    }

    fn export_script_cmd(&self) -> CallResult {
        if !self.can_export_script() {
            return CallResult::failure(
                "not_exportable",
                "a script needs a saved or current result with a plan digest",
            );
        }
        let Some(result) = &self.result else {
            return CallResult::failure("no_result", "there is no result to export");
        };
        let Some(layout) = &result.layout else {
            return CallResult::failure(
                "no_page",
                result
                    .page_error
                    .as_deref()
                    .unwrap_or("this result has no page"),
            );
        };
        let analysis = Analysis {
            id: result.analysis_id.clone(),
            signal_ids: vec![result.signal.id.clone()],
            selection_id: result.selection.id.clone(),
            settings: result.settings.clone(),
            uncertainty: result.uncertainty.clone(),
            plan_digest: Some(result.plan_digest.clone()),
            engine: Some(result.engine.clone()),
            arrays: BTreeMap::new(),
        };
        let layout_json = match serde_json::to_string(layout) {
            Ok(text) => text,
            Err(_) => return CallResult::failure("internal", "the layout cannot be written"),
        };
        let metadata = self.export_metadata(result);
        match export_script(
            &result.source,
            &result.signal,
            &result.selection,
            &analysis,
            &layout_json,
            &metadata,
        ) {
            Ok(text) => {
                let mut reply = json!({});
                reply["state"] = self.state_value();
                CallResult::success(reply, text.into_bytes())
            }
            Err(message) => CallResult::failure("unsupported", &message),
        }
    }

    fn bump_revision(&mut self) {
        self.revision = self.revision.saturating_add(1);
        let _ = self.ledger.edit(self.revision);
        self.pending = None;
        self.dirty = true;
    }

    fn maybe_fork_saved(&mut self) {
        if self
            .saved
            .arrays
            .get(&self.analysis_id)
            .is_some_and(|arrays| !arrays.is_empty())
        {
            self.fork_analysis();
            self.consent_new = true;
            if let Some(result) = &mut self.result {
                result.historical = true;
                result.current = false;
            }
        }
    }

    fn fork_analysis(&mut self) {
        self.selection_id = self.alloc_sel();
        self.analysis_id = self.alloc_an();
        self.figure_id = self.alloc_fig();
        if let Some(replay) = &mut self.replay {
            replay.expected_digest = None;
        }
    }

    fn clear_replay_after_edit(&mut self) {
        if self
            .replay
            .as_ref()
            .is_some_and(|replay| replay.status == "needs_source")
        {
            return;
        }
        self.replay = None;
    }

    fn refuse_unopenable(&self, session: &Session) -> Result<(), CallResult> {
        let limits = self.session_limits();
        let mut total = 0_u64;
        if let Ok(json) = serde_json::to_vec(&session.manifest) {
            let size = json.len() as u64;
            if size > limits.max_member_bytes {
                return Err(CallResult::failure(
                    "over_limit",
                    "this archive is larger than a session that open would accept",
                ));
            }
            total = total.saturating_add(size);
        }
        for bytes in session.embedded_sources.values() {
            let size = bytes.len() as u64;
            if size > limits.max_member_bytes {
                return Err(CallResult::failure(
                    "over_limit",
                    "this archive is larger than a session that open would accept",
                ));
            }
            total = total.saturating_add(size);
        }
        for arrays in session.arrays.values() {
            for values in arrays.values() {
                let size = (values.len() as u64).saturating_mul(8).saturating_add(128);
                if size > limits.max_member_bytes {
                    return Err(CallResult::failure(
                        "over_limit",
                        "this archive is larger than a session that open would accept",
                    ));
                }
                total = total.saturating_add(size);
            }
        }
        if total > limits.max_total_inflated_bytes {
            return Err(CallResult::failure(
                "over_limit",
                "this archive is larger than a session that open would accept",
            ));
        }
        Ok(())
    }

    fn alloc_src(&mut self) -> String {
        let id = format!("src-{}", self.next_src);
        self.next_src += 1;
        id
    }
    fn alloc_sig(&mut self) -> String {
        let id = format!("sig-{}", self.next_sig);
        self.next_sig += 1;
        id
    }
    fn alloc_sel(&mut self) -> String {
        let id = format!("sel-{}", self.next_sel);
        self.next_sel += 1;
        id
    }
    fn alloc_an(&mut self) -> String {
        let id = format!("an-{}", self.next_an);
        self.next_an += 1;
        id
    }
    fn alloc_fig(&mut self) -> String {
        let id = format!("fig-{}", self.next_fig);
        self.next_fig += 1;
        id
    }

    fn can_export(&self) -> bool {
        self.ledger.can_export(DEST)
            && self
                .result
                .as_ref()
                .is_some_and(|result| result.current && result.revision == self.revision)
            && self
                .replay
                .as_ref()
                .is_none_or(|replay| replay.status == "verified" || self.consent_new)
    }

    fn can_export_script(&self) -> bool {
        let Some(result) = &self.result else {
            return false;
        };
        if result.plan_digest.is_empty() || result.layout.is_none() {
            return false;
        }
        if result.current && result.revision == self.revision {
            return true;
        }
        self.opened && !self.dirty && result.historical
    }

    fn can_recompute_as_new(&self) -> bool {
        if self.replay.as_ref().is_some_and(|replay| {
            replay.reasons.iter().any(|reason| {
                reason["code"] == "source_unreadable" || reason["code"] == "over_limit"
            })
        }) {
            return false;
        }
        self.opened || !self.saved.analyses.is_empty()
    }

    fn can_compute(&self) -> bool {
        let Some(open) = &self.open else {
            return false;
        };
        if open.samples.is_none() {
            return false;
        }
        if let Some(replay) = &self.replay {
            if replay.status == "needs_engine" || replay.status == "needs_source" {
                return false;
            }
            if replay.status == "mismatch" && !self.consent_new {
                return false;
            }
        }
        true
    }

    fn refresh_replay(&mut self) {
        let Some(replay) = self.replay.clone() else {
            return;
        };
        if self.engine.is_none() {
            if let Some(current) = &mut self.replay {
                current.status = "needs_engine".into();
            }
            return;
        }
        let source_ready = self
            .open
            .as_ref()
            .is_some_and(|open| open.samples.is_some());
        if !source_ready {
            if let Some(current) = &mut self.replay {
                if current.reasons.iter().any(|reason| {
                    reason["code"] == "source_unreadable" || reason["code"] == "over_limit"
                }) {
                    current.status = "mismatch".into();
                    return;
                }
                current.status = "needs_source".into();
                if !current
                    .reasons
                    .iter()
                    .any(|reason| reason["code"] == "missing_source")
                {
                    current.reasons.push(json!({
                        "code": "missing_source",
                        "message": "the linked source file is missing",
                    }));
                }
            }
            return;
        }
        let mut reasons = Vec::new();
        if let (Some(saved), Some(current_engine)) = (
            self.saved_engine(&replay.saved_analysis_id),
            self.engine.as_ref(),
        ) {
            let comparison = compare_pins(&saved, current_engine);
            for item in comparison.mismatches {
                reasons.push(json!({
                    "code": "pin",
                    "message": format!("{} differs from the saved pin", item.field),
                    "field": item.field,
                    "saved": item.saved,
                    "current": item.current,
                }));
            }
            if let Some(current) = &mut self.replay {
                current.backend_change = comparison.backend_change.map(|(saved, now)| {
                    (
                        backend_name(saved).to_string(),
                        backend_name(now).to_string(),
                    )
                });
            }
        }
        if let Some(open) = &self.open
            && let Some(bytes) = &open.source_bytes
        {
            let options = signal_options(&open.signal);
            if let Ok(probed) = probe(bytes, open.source.format, &self.limits(), &options)
                && let Some(rate) = probed.sample_rate_hz
                && rate != open.signal.sample_rate_hz
            {
                reasons.push(json!({
                    "code": "sample_rate",
                    "message": "the inspected sample rate does not match the saved rate",
                    "saved": open.signal.sample_rate_hz,
                    "current": rate,
                }));
            }
        }
        if let Some(current) = &mut self.replay {
            current
                .reasons
                .retain(|reason| reason["code"] != "pin" && reason["code"] != "sample_rate");
            current.reasons.extend(reasons.clone());
            if current.status == "verified" {
                return;
            }
            if reasons
                .iter()
                .any(|reason| reason["code"] == "pin" || reason["code"] == "sample_rate")
            {
                current.status = "mismatch".into();
            } else {
                current.status = "ready".into();
                current.expected_digest = self
                    .saved
                    .analyses
                    .iter()
                    .find(|analysis| analysis.id == replay.saved_analysis_id)
                    .and_then(|analysis| analysis.plan_digest.clone());
            }
        }
    }

    fn saved_engine(&self, analysis_id: &str) -> Option<Engine> {
        self.saved
            .analyses
            .iter()
            .find(|analysis| analysis.id == analysis_id)
            .and_then(|analysis| analysis.engine.clone())
    }

    fn saved_comparison(&self, arrays: &Arrays) -> Option<Value> {
        let replay = self.replay.as_ref()?;
        if self.consent_new || replay.status != "ready" {
            return None;
        }
        let saved = self.saved.arrays.get(&replay.saved_analysis_id)?;
        Some(array_comparisons(saved, arrays))
    }

    fn load_opened(&mut self, name: &str, session: Session) {
        let manifest = session.manifest;
        self.session_id = Some(manifest.session_id.clone());
        self.title = name.to_string();
        self.revision = manifest.revision.max(1);
        self.dirty = false;
        self.opened = true;
        self.consent_new = false;
        self.draft = None;
        self.engine = None;
        self.pending = None;
        self.ledger.restart_session(self.revision);
        self.settings = default_settings();
        let analysis = manifest
            .analyses
            .last()
            .cloned()
            .unwrap_or_else(|| Analysis {
                id: "an-1".into(),
                signal_ids: manifest
                    .signals
                    .first()
                    .map(|signal| vec![signal.id.clone()])
                    .unwrap_or_default(),
                selection_id: manifest
                    .selections
                    .first()
                    .map(|selection| selection.id.clone())
                    .unwrap_or_else(|| "sel-1".into()),
                settings: default_settings(),
                uncertainty: Uncertainty {
                    kind: UncertaintyKind::Analytic,
                    sigma: 1,
                },
                plan_digest: None,
                engine: None,
                arrays: BTreeMap::new(),
            });
        let signal_id = analysis
            .signal_ids
            .first()
            .cloned()
            .or_else(|| manifest.signals.first().map(|signal| signal.id.clone()))
            .unwrap_or_else(|| "sig-1".into());
        let signal = manifest
            .signals
            .iter()
            .find(|item| item.id == signal_id)
            .cloned()
            .or_else(|| manifest.signals.first().cloned())
            .unwrap_or_else(|| Signal {
                id: signal_id.clone(),
                source_id: manifest
                    .sources
                    .first()
                    .map(|source| source.id.clone())
                    .unwrap_or_else(|| "src-1".into()),
                channel: None,
                n_samples: 0,
                sample_rate_hz: 1.0,
                rate_origin: RateOrigin::User,
                time_column: None,
                sample_interval_s: None,
                start_time: None,
                unit: String::new(),
                gain: 1.0,
                offset: 0.0,
                repairs: Vec::new(),
                csv_header: None,
            });
        let source = manifest
            .sources
            .iter()
            .find(|item| item.id == signal.source_id)
            .cloned()
            .or_else(|| manifest.sources.first().cloned())
            .expect("a session has a source");
        let selection = manifest
            .selections
            .iter()
            .find(|item| item.id == analysis.selection_id)
            .cloned()
            .or_else(|| manifest.selections.first().cloned())
            .unwrap_or(Selection {
                id: analysis.selection_id.clone(),
                name: "all".into(),
                start: 0,
                stop: signal.n_samples.max(1),
            });
        self.start = selection.start;
        self.stop = selection.stop;
        if !analysis.settings.is_empty() {
            self.settings = analysis.settings.clone();
        }
        self.uncertainty = analysis.uncertainty.clone();
        self.source_id = source.id.clone();
        self.signal_id = signal.id.clone();
        self.selection_id = selection.id.clone();
        self.analysis_id = analysis.id.clone();
        self.figure_id = manifest
            .figures
            .iter()
            .find(|figure| figure.analysis_id == analysis.id)
            .map(|figure| figure.id.clone())
            .or_else(|| manifest.figures.last().map(|figure| figure.id.clone()))
            .unwrap_or_else(|| "fig-1".into());
        self.next_src = next_counter(manifest.sources.iter().map(|s| s.id.as_str()), "src-");
        self.next_sig = next_counter(manifest.signals.iter().map(|s| s.id.as_str()), "sig-");
        self.next_sel = next_counter(manifest.selections.iter().map(|s| s.id.as_str()), "sel-");
        self.next_an = next_counter(manifest.analyses.iter().map(|s| s.id.as_str()), "an-");
        self.next_fig = next_counter(manifest.figures.iter().map(|s| s.id.as_str()), "fig-");
        self.storage = Some(match source.storage {
            Storage::Embedded { .. } => "embedded".into(),
            Storage::Linked { .. } => "linked".into(),
        });
        let source_bytes = session
            .embedded_sources
            .get(&source.id)
            .map(|bytes| Arc::<[u8]>::from(bytes.as_slice()));
        let mut samples = None;
        let mut findings = Vec::new();
        let mut source_error = None;
        if let Some(bytes) = &source_bytes {
            let options = signal_options(&signal);
            self.parse_count = self.parse_count.saturating_add(1);
            match probe(bytes, source.format, &self.limits(), &options) {
                Ok(probed) => findings = probed.findings,
                Err(err) => source_error = Some(err),
            }
            if source_error.is_none() {
                self.parse_count = self.parse_count.saturating_add(1);
                match decode_channel(
                    bytes,
                    source.format,
                    signal.channel.as_deref(),
                    &self.limits(),
                    &options,
                ) {
                    Ok(decoded) => samples = Some(Arc::from(decoded)),
                    Err(err) => source_error = Some(err),
                }
            }
        }
        let signal_for_result = signal.clone();
        let source_for_result = source.clone();
        self.open = Some(OpenSignal {
            source: source.clone(),
            source_bytes,
            signal,
            samples,
            findings,
        });
        self.saved = SavedBundle {
            analyses: manifest.analyses.clone(),
            figures: manifest.figures.clone(),
            arrays: session.arrays.clone(),
            selections: manifest.selections.clone(),
        };
        let saved_arrays = session.arrays.get(&analysis.id).cloned();
        let has_result = saved_arrays
            .as_ref()
            .is_some_and(|arrays| !arrays.is_empty())
            && analysis.engine.is_some()
            && analysis.plan_digest.is_some();
        if let (Some(arrays_map), Some(engine), Some(digest)) = (
            saved_arrays.filter(|arrays| !arrays.is_empty()),
            analysis.engine.clone(),
            analysis.plan_digest.clone(),
        ) {
            let arrays: Arrays = arrays_map.into_iter().collect();
            let (layout, page_error) = if let Some(figure) = manifest
                .figures
                .iter()
                .find(|figure| figure.analysis_id == analysis.id)
            {
                (Some(figure.layout.clone()), None)
            } else {
                match default_layout(
                    &arrays,
                    &signal_for_result.unit,
                    &analysis.uncertainty,
                    selection.stop - selection.start,
                    clipped_lower(&arrays),
                    &engine_label(engine.backend),
                ) {
                    Ok(layout) => (Some(layout), None),
                    Err(err) => (None, Some(err.message)),
                }
            };
            self.result = Some(DrawnResult {
                revision: self.revision,
                current: false,
                historical: true,
                engine,
                plan_digest: digest,
                arrays,
                layout,
                page_error,
                analysis_id: analysis.id.clone(),
                comparison: None,
                settings: analysis.settings.clone(),
                uncertainty: analysis.uncertainty.clone(),
                selection: selection.clone(),
                signal: signal_for_result,
                source: source_for_result,
            });
        } else {
            self.result = None;
        }
        if !has_result {
            self.replay = None;
            return;
        }
        let mut reasons = Vec::new();
        let status = if let Some(err) = source_error {
            match err {
                ImportError::OverLimit { requested, allowed } => {
                    reasons.push(json!({
                        "code": "over_limit",
                        "message": format!(
                            "this record has {requested} decoded values, which exceeds the limit of {allowed}"
                        ),
                        "requested_values": requested,
                        "allowed_values": allowed,
                    }));
                }
                other => {
                    reasons.push(json!({
                        "code": "source_unreadable",
                        "message": other.to_string(),
                    }));
                }
            }
            "mismatch"
        } else if matches!(source.storage, Storage::Linked { .. })
            && self
                .open
                .as_ref()
                .is_some_and(|open| open.samples.is_none())
        {
            reasons.push(json!({
                "code": "missing_source",
                "message": "the linked source file is missing",
            }));
            "needs_source"
        } else {
            "needs_engine"
        };
        self.replay = Some(ReplayState {
            status: status.into(),
            reasons,
            saved_analysis_id: analysis.id,
            expected_digest: analysis.plan_digest,
            backend_change: None,
        });
    }

    fn build_session(&self, storage: Storage) -> Result<Session, CallResult> {
        let Some(open) = &self.open else {
            return Err(CallResult::failure(
                "no_session",
                "there is no session to save",
            ));
        };
        let Some(session_id) = &self.session_id else {
            return Err(CallResult::failure(
                "no_session",
                "there is no session to save",
            ));
        };
        let mut source = open.source.clone();
        source.storage = storage;
        let mut analyses = self.saved.analyses.clone();
        let mut figures = self.saved.figures.clone();
        let mut arrays = self.saved.arrays.clone();
        let current = self.current_analysis(open);
        if let Some(existing) = analyses.iter_mut().find(|item| item.id == current.id) {
            if existing.arrays.is_empty() {
                *existing = current.clone();
            }
        } else {
            analyses.push(current.clone());
        }
        if let Some(result) = &self.result
            && self.result_is_current()
            && result.analysis_id == current.id
            && arrays.get(&current.id).is_none_or(|saved| saved.is_empty())
        {
            let mut named = BTreeMap::new();
            for name in ARRAY_NAMES {
                if let Some(values) = result.arrays.get(name) {
                    named.insert(name.to_string(), values.clone());
                }
            }
            arrays.insert(current.id.clone(), named);
            if let Some(analysis) = analyses.iter_mut().find(|item| item.id == current.id) {
                analysis.plan_digest = Some(result.plan_digest.clone());
                analysis.engine = Some(result.engine.clone());
            }
            if let Some(layout) = &result.layout
                && !figures.iter().any(|figure| figure.id == self.figure_id)
            {
                figures.push(Figure {
                    id: self.figure_id.clone(),
                    analysis_id: current.id.clone(),
                    layout: layout.clone(),
                });
            }
        }
        for analysis in &mut analyses {
            if !analysis.arrays.is_empty() {
                continue;
            }
            let Some(named) = arrays.get(&analysis.id) else {
                continue;
            };
            for (name, values) in named {
                let bytes = write_f64_le(values);
                analysis.arrays.insert(
                    name.clone(),
                    CachedArray {
                        member: format!("results/{}/{}.npy", analysis.id, name),
                        len: values.len() as u64,
                        sha256: sha256_hex(&bytes),
                    },
                );
            }
        }
        let mut embedded = BTreeMap::new();
        if matches!(source.storage, Storage::Embedded { .. }) {
            let Some(bytes) = &open.source_bytes else {
                return Err(CallResult::failure(
                    "needs_source",
                    "embedded save needs the source bytes",
                ));
            };
            embedded.insert(source.id.clone(), bytes.to_vec());
        }
        let selections = {
            let mut items = self.saved.selections.clone();
            let current_has_saved_arrays = self
                .saved
                .arrays
                .get(&self.analysis_id)
                .is_some_and(|saved| !saved.is_empty());
            if let Some(existing) = items.iter_mut().find(|item| item.id == self.selection_id) {
                if !current_has_saved_arrays {
                    existing.start = self.start;
                    existing.stop = self.stop;
                }
            } else {
                items.push(Selection {
                    id: self.selection_id.clone(),
                    name: "all".into(),
                    start: self.start,
                    stop: self.stop,
                });
            }
            for analysis in &analyses {
                if !items.iter().any(|item| item.id == analysis.selection_id)
                    && let Some(saved) = self
                        .saved
                        .selections
                        .iter()
                        .find(|item| item.id == analysis.selection_id)
                {
                    items.push(saved.clone());
                }
            }
            items
        };
        Ok(Session {
            manifest: Manifest {
                schema: SCHEMA.into(),
                session_id: session_id.clone(),
                revision: self.revision,
                sources: vec![source],
                signals: vec![open.signal.clone()],
                selections,
                analyses,
                figures,
            },
            embedded_sources: embedded,
            arrays,
        })
    }

    fn result_is_current(&self) -> bool {
        self.result.as_ref().is_some_and(|result| {
            result.analysis_id == self.analysis_id
                && result.revision == self.revision
                && result.current
        })
    }

    fn current_analysis(&self, open: &OpenSignal) -> Analysis {
        let (digest, engine) = if self.result_is_current() {
            let result = self.result.as_ref().expect("current result");
            (
                Some(result.plan_digest.clone()),
                Some(result.engine.clone()),
            )
        } else {
            (None, None)
        };
        Analysis {
            id: self.analysis_id.clone(),
            signal_ids: vec![open.signal.id.clone()],
            selection_id: self.selection_id.clone(),
            settings: self.settings.clone(),
            uncertainty: self.uncertainty.clone(),
            plan_digest: digest,
            engine,
            arrays: BTreeMap::new(),
        }
    }

    fn capture_saved(&mut self, session: &Session) {
        self.saved = SavedBundle {
            analyses: session.manifest.analyses.clone(),
            figures: session.manifest.figures.clone(),
            arrays: session.arrays.clone(),
            selections: session.manifest.selections.clone(),
        };
    }

    fn export_metadata(&self, result: &DrawnResult) -> Vec<(String, String)> {
        let mut metadata = vec![
            ("Title".into(), self.title.clone()),
            ("engine_label".into(), engine_label(result.engine.backend)),
            ("backend".into(), backend_name(result.engine.backend).into()),
        ];
        if let Some(reason) = &result.engine.fallback_reason {
            metadata.push(("fallback_reason".into(), reason.clone()));
        }
        for key in ["speckit", "numpy", "scipy", "python", "numba"] {
            if let Some(version) = result.engine.versions.get(key) {
                metadata.push((key.into(), version.clone()));
            }
        }
        metadata.push(("plan_digest".into(), result.plan_digest.clone()));
        metadata.push((
            "uncertainty".into(),
            format!(
                "{} ±{} sigma",
                match result.uncertainty.kind {
                    UncertaintyKind::Analytic => "analytic",
                    UncertaintyKind::Empirical => "empirical",
                },
                result.uncertainty.sigma
            ),
        ));
        metadata.push(("schema".into(), SCHEMA.into()));
        if let Some(layout) = &result.layout {
            metadata.push(("renderer_version".into(), layout.renderer_version.clone()));
        }
        metadata
    }

    fn state_value(&self) -> Value {
        json!({
            "revision": self.revision,
            "session_id": self.session_id,
            "title": self.title,
            "dirty": self.dirty,
            "storage": self.storage,
            "draft": self.draft.as_ref().map(draft_value),
            "signal": self.open.as_ref().map(signal_value),
            "analysis": {
                "start": self.start,
                "stop": self.stop,
                "settings": self.settings,
                "uncertainty": self.uncertainty,
            },
            "engine": self.engine,
            "pending": self.pending.map(|(id, _)| json!({"id": id, "kind": "full"})),
            "result": self.result.as_ref().map(|result| self.result_value(result)),
            "replay": self.replay.as_ref().map(|replay| json!({
                "status": replay.status,
                "reasons": replay.reasons,
                "backend_change": replay.backend_change.as_ref().map(|(saved, current)| json!({
                    "saved": saved,
                    "current": current,
                })),
            })),
            "can": {
                "compute": self.can_compute(),
                "export": self.can_export(),
                "save": self.open.is_some(),
                "export_script": self.can_export_script(),
                "recompute_as_new": self.can_recompute_as_new(),
            },
            "limits": {"max_decoded_values": self.max_decoded_values},
            "python": self.python_line(),
        })
    }

    fn result_value(&self, result: &DrawnResult) -> Value {
        let f = result.arrays.get("f");
        let notes = result_notes(result);
        let mut value = json!({
            "current": result.current && result.revision == self.revision,
            "historical": result.historical,
            "engine": result.engine,
            "engine_label": engine_label(result.engine.backend),
            "plan_digest": result.plan_digest,
            "bins": f.map(|v| v.len()).unwrap_or(0),
            "f_min": f.and_then(|v| v.first().copied()),
            "f_max": f.and_then(|v| v.last().copied()),
            "asd_unit": asd_unit(&result.signal.unit),
            "band_label": band_label(&result.uncertainty),
            "notes": notes,
            "summary": result_summary(result),
        });
        if let Some(comparison) = &result.comparison {
            value["comparison"] = comparison.clone();
        }
        value
    }

    fn python_line(&self) -> String {
        let Some(open) = &self.open else {
            return String::new();
        };
        let (gain, offset, start, stop, rate, settings) = if let Some(result) = &self.result
            && result.current
            && result.revision == self.revision
        {
            (
                result.signal.gain,
                result.signal.offset,
                result.selection.start,
                result.selection.stop,
                result.signal.sample_rate_hz,
                &result.settings,
            )
        } else {
            (
                open.signal.gain,
                open.signal.offset,
                self.start,
                self.stop,
                open.signal.sample_rate_hz,
                &self.settings,
            )
        };
        let mut kwargs = Vec::new();
        for key in ["Jdes", "Kdes", "win", "psll", "olap", "order", "scheduler"] {
            if let Some(value) = settings.get(key) {
                kwargs.push(format!("{key}={}", python_literal(value)));
            }
        }
        let calibrated = format!("{gain} * x + {offset}");
        // The exported script defines `apply_repairs`.
        let record = if open.signal.repairs.is_empty() {
            format!("({calibrated})[{start}:{stop}]")
        } else {
            format!("apply_repairs({calibrated})[{start}:{stop}]")
        };
        format!(
            "compute_spectrum({record}, fs={rate}, {})",
            kwargs.join(", ")
        )
    }
}

fn default_settings() -> Map<String, Value> {
    let mut settings = Map::new();
    settings.insert("Jdes".into(), json!(500));
    settings.insert("Kdes".into(), json!(100));
    settings.insert("win".into(), json!("kaiser"));
    settings.insert("psll".into(), json!(200));
    settings.insert("olap".into(), json!("default"));
    settings.insert("order".into(), json!(0));
    settings.insert("scheduler".into(), json!("vectorized_ltf"));
    settings
}

fn known_setting(key: &str) -> bool {
    matches!(
        key,
        "Jdes" | "Kdes" | "win" | "psll" | "olap" | "order" | "scheduler"
    )
}

fn format_from_name(name: &str) -> Result<SourceFormat, String> {
    let lower = name.to_ascii_lowercase();
    if lower.ends_with(".npy") {
        Ok(SourceFormat::Npy)
    } else if lower.ends_with(".npz") {
        Ok(SourceFormat::Npz)
    } else if lower.ends_with(".csv") {
        Ok(SourceFormat::Csv)
    } else if lower.ends_with(".tsv") {
        Ok(SourceFormat::Tsv)
    } else if lower.ends_with(".wav") {
        Ok(SourceFormat::Wav)
    } else if lower.ends_with(".h5") || lower.ends_with(".hdf5") || lower.ends_with(".hdf") {
        Ok(SourceFormat::Hdf5)
    } else {
        Err(format!("unsupported file name '{name}'"))
    }
}

fn safe_file_name(name: &str) -> bool {
    !name.is_empty() && !name.contains('/') && !name.contains('\\') && name != "." && name != ".."
}

fn csv_header_name(header: CsvHeader) -> &'static str {
    match header {
        CsvHeader::Detect => "detect",
        CsvHeader::Present => "present",
        CsvHeader::Absent => "absent",
    }
}

fn csv_header_for_format(format: SourceFormat, header: CsvHeader) -> Option<String> {
    match format {
        SourceFormat::Csv | SourceFormat::Tsv => Some(csv_header_name(header).into()),
        _ => None,
    }
}

fn csv_header_from_signal(signal: &Signal) -> CsvHeader {
    match signal.csv_header.as_deref() {
        Some("present") => CsvHeader::Present,
        Some("absent") => CsvHeader::Absent,
        _ => CsvHeader::Detect,
    }
}

fn default_channel(probe: &Probe) -> Option<String> {
    if probe.channels.len() == 1 {
        probe.channels[0].name.clone()
    } else {
        None
    }
}

fn channel_known(probe: &Probe, channel: Option<&str>) -> bool {
    match channel {
        None => probe.channels.len() == 1 && probe.channels[0].name.is_none(),
        Some(name) => probe
            .channels
            .iter()
            .any(|info| info.name.as_deref() == Some(name)),
    }
}

fn draft_needs(draft: &Draft) -> Vec<String> {
    let mut needs = Vec::new();
    if draft.channel.is_none()
        && !(draft.probe.channels.len() == 1 && draft.probe.channels[0].name.is_none())
    {
        needs.push("channel".into());
    }
    if draft.probe.sample_rate_hz.is_none() && draft.sample_rate_hz.is_none() {
        needs.push("rate".into());
    }
    needs
}

fn has_time_refusal(findings: &[Finding]) -> bool {
    findings.iter().any(|finding| {
        matches!(
            finding,
            Finding::Gaps { .. } | Finding::NonUniformTimestamps { .. }
        )
    })
}

fn draft_options(draft: &Draft) -> DecodeOptions {
    DecodeOptions {
        sample_rate_hz: if draft.format == SourceFormat::Wav {
            None
        } else {
            draft
                .sample_rate_hz
                .filter(|_| draft.sample_interval_s.is_none())
        },
        sample_interval_s: draft.sample_interval_s,
        time_column: draft.time_column.clone(),
        csv_header: draft.csv_header,
    }
}

fn signal_options(signal: &Signal) -> DecodeOptions {
    DecodeOptions {
        sample_rate_hz: match signal.rate_origin {
            RateOrigin::User => Some(signal.sample_rate_hz),
            _ => None,
        },
        sample_interval_s: signal.sample_interval_s,
        time_column: signal.time_column.clone(),
        csv_header: csv_header_from_signal(signal),
    }
}

fn apply_draft_fields(draft: &mut Draft, command: &Value) -> Result<(), CallResult> {
    if command.get("channel").is_some() {
        draft.channel = match &command["channel"] {
            Value::Null => None,
            Value::String(name) => Some(name.clone()),
            _ => {
                return Err(CallResult::failure(
                    "bad_command",
                    "channel must be a name or null",
                ));
            }
        };
    }
    if command.get("sample_rate_hz").is_some() {
        draft.sample_rate_hz = optional_f64(&command["sample_rate_hz"], "sample_rate_hz")?;
        if draft.sample_rate_hz.is_some() {
            draft.sample_interval_s = None;
        }
    }
    if command.get("sample_interval_s").is_some() {
        draft.sample_interval_s = optional_f64(&command["sample_interval_s"], "sample_interval_s")?;
        if draft.sample_interval_s.is_some() {
            draft.sample_rate_hz = None;
        }
    }
    if command.get("time_column").is_some() {
        draft.time_column = match &command["time_column"] {
            Value::Null => None,
            Value::String(name) => Some(name.clone()),
            _ => {
                return Err(CallResult::failure(
                    "bad_command",
                    "time_column must be a name or null",
                ));
            }
        };
    }
    if command.get("start_time").is_some() {
        draft.start_time = parse_start_time(&command["start_time"])?;
    }
    if let Some(header) = command.get("csv_header").and_then(Value::as_str) {
        draft.csv_header = match header {
            "detect" => CsvHeader::Detect,
            "present" => CsvHeader::Present,
            "absent" => CsvHeader::Absent,
            _ => {
                return Err(CallResult::failure(
                    "bad_command",
                    "csv_header must be detect, present or absent",
                ));
            }
        };
    }
    if command.get("unit").is_some() {
        draft.unit = match &command["unit"] {
            Value::Null => String::new(),
            Value::String(unit) => unit.clone(),
            _ => return Err(CallResult::failure("bad_command", "unit must be a string")),
        };
    }
    if command.get("gain").is_some() {
        draft.gain = required_f64(&command["gain"], "gain")?;
    }
    if command.get("offset").is_some() {
        draft.offset = required_f64(&command["offset"], "offset")?;
    }
    if command.get("repairs").is_some() {
        draft.repairs = match &command["repairs"] {
            Value::Null => Vec::new(),
            Value::Array(items) => items.clone(),
            _ => {
                return Err(CallResult::failure(
                    "bad_command",
                    "repairs must be a list or null",
                ));
            }
        };
    }
    Ok(())
}

fn parse_start_time(value: &Value) -> Result<Option<StartTime>, CallResult> {
    if value.is_null() {
        return Ok(None);
    }
    let parsed: StartTime = serde_json::from_value(value.clone()).map_err(|_| {
        CallResult::failure(
            "bad_command",
            "start_time must be seconds or an RFC 3339 timestamp",
        )
    })?;
    match &parsed {
        StartTime::Seconds { value } if !value.is_finite() => Err(CallResult::failure(
            "bad_command",
            "start_time seconds must be a finite number",
        )),
        StartTime::Timestamp { value } if !is_rfc3339(value) => Err(CallResult::failure(
            "bad_command",
            "start_time timestamp must be RFC 3339 with Z or a numeric offset",
        )),
        _ => Ok(Some(parsed)),
    }
}

fn parse_uncertainty(value: &Value) -> Result<Uncertainty, CallResult> {
    let parsed: Uncertainty = serde_json::from_value(value.clone()).map_err(|_| {
        CallResult::failure(
            "bad_command",
            "uncertainty must have kind analytic or empirical and sigma 1, 2 or 3",
        )
    })?;
    if !(1..=3).contains(&parsed.sigma) {
        return Err(CallResult::failure(
            "bad_command",
            "sigma must be 1, 2 or 3",
        ));
    }
    Ok(parsed)
}

fn check_repairs(repairs: &[Value]) -> Result<(), CallResult> {
    for repair in repairs {
        let kind = repair.get("kind").and_then(Value::as_str);
        if kind != Some("interpolate_nonfinite") {
            return Err(CallResult::failure(
                "unsupported_repair",
                "the only accepted repair is interpolate_nonfinite",
            ));
        }
    }
    Ok(())
}

fn check_manifest_repairs(manifest: &Manifest) -> Result<(), CallResult> {
    for signal in &manifest.signals {
        check_repairs(&signal.repairs)?;
    }
    Ok(())
}

fn optional_f64(value: &Value, name: &str) -> Result<Option<f64>, CallResult> {
    if value.is_null() {
        return Ok(None);
    }
    required_f64(value, name).map(Some)
}

fn required_f64(value: &Value, name: &str) -> Result<f64, CallResult> {
    value.as_f64().ok_or_else(|| {
        CallResult::failure("bad_command", &format!("{name} must be a finite number"))
    })
}

fn import_failure(err: ImportError) -> CallResult {
    match err {
        ImportError::OverLimit { requested, allowed } => CallResult::failure_extra(
            "over_limit",
            &format!(
                "this record has {requested} decoded values, which exceeds the limit of {allowed}. Choose fewer channels, a shorter record, or the desktop app."
            ),
            json!({"requested_values": requested, "allowed_values": allowed}),
        ),
        ImportError::Unsupported { reason } => CallResult::failure("unsupported", &reason),
        ImportError::MissingSampleRate { needed } => {
            CallResult::failure("missing_rate", &format!("sample rate is missing: {needed}"))
        }
        ImportError::UnknownChannel { channel } => {
            CallResult::failure("unknown_channel", &format!("unknown channel '{channel}'"))
        }
        other => CallResult::failure("import_error", &other.to_string()),
    }
}

fn session_failure(err: SessionError) -> CallResult {
    match err {
        SessionError::UnsupportedSchema { found } => CallResult::failure(
            "unsupported_schema",
            &format!("unsupported schema '{found}'"),
        ),
        other => CallResult::failure("session_error", &other.to_string()),
    }
}

fn draft_value(draft: &Draft) -> Value {
    let needs = draft_needs(draft);
    json!({
        "session_id": draft.session_id,
        "name": draft.name,
        "path": draft.path,
        "channel": draft.channel,
        "sample_rate_hz": draft.sample_rate_hz.or(draft.probe.sample_rate_hz),
        "sample_interval_s": draft.sample_interval_s,
        "time_column": draft.time_column,
        "start_time": draft.start_time,
        "csv_header": match draft.csv_header {
            CsvHeader::Detect => "detect",
            CsvHeader::Present => "present",
            CsvHeader::Absent => "absent",
        },
        "unit": draft.unit,
        "gain": draft.gain,
        "offset": draft.offset,
        "repairs": draft.repairs,
        "channels": draft.probe.channels.iter().map(|info| json!({
            "name": info.name,
            "dtype": info.dtype,
            "len": info.len,
        })).collect::<Vec<_>>(),
        "needs": needs,
        "findings": draft.probe.findings.iter().map(finding_value).collect::<Vec<_>>(),
        "decoded_values": draft.probe.decoded_value_count,
        "can_confirm": needs.is_empty() && !has_time_refusal(&draft.probe.findings),
        "rate_origin": draft.probe.rate_origin,
        "format": format_name(draft.format),
        "sha256": draft.sha256,
    })
}

fn signal_value(open: &OpenSignal) -> Value {
    json!({
        "source_name": open.source.original_name,
        "path_hint": match &open.source.storage {
            Storage::Linked { path_hint } => Some(path_hint),
            Storage::Embedded { .. } => None,
        },
        "format": format_name(open.source.format),
        "sha256": open.source.sha256,
        "channel": open.signal.channel,
        "n_samples": open.signal.n_samples,
        "sample_rate_hz": open.signal.sample_rate_hz,
        "rate_origin": open.signal.rate_origin,
        "time_column": open.signal.time_column,
        "sample_interval_s": open.signal.sample_interval_s,
        "start_time": open.signal.start_time,
        "csv_header": open.signal.csv_header,
        "unit": open.signal.unit,
        "gain": open.signal.gain,
        "offset": open.signal.offset,
        "repairs": open.signal.repairs,
        "findings": open.findings.iter().map(finding_value).collect::<Vec<_>>(),
    })
}

fn finding_value(finding: &Finding) -> Value {
    match finding {
        Finding::NaN {
            count,
            first_index,
            channel,
        } => json!({"kind": "nan", "count": count, "first_index": first_index, "channel": channel}),
        Finding::Infinity {
            count,
            first_index,
            channel,
        } => {
            json!({"kind": "infinity", "count": count, "first_index": first_index, "channel": channel})
        }
        Finding::Gaps {
            count,
            first_index,
            channel,
        } => {
            json!({"kind": "gaps", "count": count, "first_index": first_index, "channel": channel})
        }
        Finding::NonUniformTimestamps {
            count,
            first_index,
            channel,
            abs_tolerance,
            rel_tolerance,
        } => json!({
            "kind": "non_uniform_timestamps",
            "count": count,
            "first_index": first_index,
            "channel": channel,
            "abs_tolerance": abs_tolerance,
            "rel_tolerance": rel_tolerance,
        }),
        Finding::Clipping {
            channel,
            extreme,
            first_index,
            run_count,
            longest_run,
        } => json!({
            "kind": "clipping",
            "count": run_count,
            "first_index": first_index,
            "channel": channel,
            "extreme": extreme,
            "longest_run": longest_run,
        }),
    }
}

fn format_name(format: SourceFormat) -> &'static str {
    match format {
        SourceFormat::Npy => "npy",
        SourceFormat::Npz => "npz",
        SourceFormat::Csv => "csv",
        SourceFormat::Tsv => "tsv",
        SourceFormat::Wav => "wav",
        SourceFormat::Hdf5 => "hdf5",
    }
}

fn engine_label(backend: Backend) -> String {
    match backend {
        Backend::Numba => "Numba".into(),
        Backend::SerialNumba => "Serial Numba".into(),
        Backend::NumpyFallback => "NumPy fallback".into(),
    }
}

fn backend_name(backend: Backend) -> &'static str {
    match backend {
        Backend::Numba => "numba",
        Backend::SerialNumba => "serial_numba",
        Backend::NumpyFallback => "numpy_fallback",
    }
}

fn f64_bytes(values: &[f64]) -> Vec<u8> {
    let mut out = Vec::with_capacity(values.len() * 8);
    for value in values {
        out.extend_from_slice(&value.to_le_bytes());
    }
    out
}

fn range_has_nonfinite(samples: &[f64], start: u64, stop: u64, gain: f64, offset: f64) -> bool {
    let start = start as usize;
    let stop = (stop as usize).min(samples.len());
    if start >= stop {
        return false;
    }
    samples[start..stop]
        .iter()
        .any(|value| !(gain * value + offset).is_finite())
}

struct ParsedReply {
    ledger: Reply,
    ok: bool,
    digest_mismatch: bool,
    plan_digest: String,
    arrays: Vec<(String, usize)>,
    engine: Option<Engine>,
    error: Option<String>,
}

fn parse_engine_reply(header: &Value) -> Result<ParsedReply, CallResult> {
    let id = header
        .get("id")
        .and_then(Value::as_u64)
        .ok_or_else(|| CallResult::failure("bad_reply", "the engine reply has no id"))?;
    let schema = header
        .get("schema")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let revision = header.get("revision").and_then(Value::as_u64).unwrap_or(0);
    let destination = header
        .get("destination")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let kind = match header.get("kind").and_then(Value::as_str) {
        Some("full") => RequestKind::Full,
        Some("preview") => RequestKind::Preview,
        _ => {
            return Err(CallResult::failure(
                "bad_reply",
                "the engine reply kind must be full",
            ));
        }
    };
    let engine = header
        .get("engine")
        .cloned()
        .and_then(|value| serde_json::from_value(value).ok());
    let backend = engine
        .as_ref()
        .map(|record: &Engine| record.backend)
        .or_else(|| {
            header
                .get("engine")
                .and_then(|engine| engine.get("backend"))
                .and_then(Value::as_str)
                .and_then(parse_backend)
        })
        .unwrap_or(Backend::NumpyFallback);
    let mut arrays = Vec::new();
    if let Some(list) = header.get("arrays").and_then(Value::as_array) {
        for item in list {
            let name = item
                .get(0)
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
            let len = item.get(1).and_then(Value::as_u64).unwrap_or(0) as usize;
            arrays.push((name, len));
        }
    }
    let error = header.get("error").map(|value| match value {
        Value::String(text) => text.clone(),
        other => other.to_string(),
    });
    Ok(ParsedReply {
        ledger: Reply {
            id,
            schema,
            revision,
            destination,
            kind,
            backend,
        },
        ok: header.get("ok").and_then(Value::as_bool).unwrap_or(false),
        digest_mismatch: header
            .get("digest_mismatch")
            .and_then(Value::as_bool)
            .unwrap_or(false),
        plan_digest: header
            .get("plan_digest")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string(),
        arrays,
        engine,
        error,
    })
}

fn parse_backend(name: &str) -> Option<Backend> {
    match name {
        "numba" => Some(Backend::Numba),
        "serial_numba" => Some(Backend::SerialNumba),
        "numpy_fallback" => Some(Backend::NumpyFallback),
        _ => None,
    }
}

fn validate_engine_and_digest(parsed: &ParsedReply) -> Result<(), CallResult> {
    let Some(engine) = &parsed.engine else {
        return Err(CallResult::failure(
            "bad_reply",
            "a success reply needs a valid engine record",
        ));
    };
    if !looks_like_sha256(&engine.speckit_wheel_sha256) {
        return Err(CallResult::failure(
            "bad_reply",
            "the engine record has no valid SpecKit wheel hash",
        ));
    }
    match engine.backend {
        Backend::NumpyFallback if engine.fallback_reason.is_none() => {
            return Err(CallResult::failure(
                "bad_reply",
                "a NumPy fallback engine record needs a fallback reason",
            ));
        }
        Backend::Numba | Backend::SerialNumba if engine.fallback_reason.is_some() => {
            return Err(CallResult::failure(
                "bad_reply",
                "a Numba engine record must not carry a fallback reason",
            ));
        }
        _ => {}
    }
    if !looks_like_sha256(&parsed.plan_digest) {
        return Err(CallResult::failure(
            "bad_reply",
            "a success reply needs a 64-character plan digest",
        ));
    }
    Ok(())
}

fn validate_success_reply(parsed: &ParsedReply, payload: &[u8]) -> Result<Arrays, CallResult> {
    validate_engine_and_digest(parsed)?;
    if parsed.arrays.len() != ARRAY_NAMES.len() {
        return Err(CallResult::failure(
            "bad_reply",
            "a success reply needs the nine result arrays",
        ));
    }
    let mut expected = 0_usize;
    let mut length = None;
    for (index, name) in ARRAY_NAMES.iter().enumerate() {
        let Some((got, len)) = parsed.arrays.get(index) else {
            return Err(CallResult::failure(
                "bad_reply",
                "a success reply needs the nine result arrays",
            ));
        };
        if got != name {
            return Err(CallResult::failure(
                "bad_reply",
                &format!("the engine reply array {index} must be '{name}'"),
            ));
        }
        if let Some(previous) = length {
            if previous != *len {
                return Err(CallResult::failure(
                    "bad_reply",
                    "the result arrays must have equal length",
                ));
            }
        } else {
            length = Some(*len);
        }
        expected = expected.saturating_add(len.saturating_mul(8));
    }
    if payload.len() != expected {
        return Err(CallResult::failure(
            "bad_reply",
            "the result payload size does not match the array list",
        ));
    }
    decode_arrays(&parsed.arrays, payload)
}

fn decode_arrays(spec: &[(String, usize)], payload: &[u8]) -> Result<Arrays, CallResult> {
    let mut arrays = Arrays::new();
    let mut offset = 0_usize;
    for (name, len) in spec {
        let bytes = len.saturating_mul(8);
        if offset + bytes > payload.len() {
            return Err(CallResult::failure(
                "bad_reply",
                "the result payload is shorter than the array list",
            ));
        }
        let mut values = Vec::with_capacity(*len);
        for index in 0..*len {
            let start = offset + index * 8;
            let mut raw = [0_u8; 8];
            raw.copy_from_slice(&payload[start..start + 8]);
            values.push(f64::from_le_bytes(raw));
        }
        arrays.insert(name.clone(), values);
        offset += bytes;
    }
    for name in ARRAY_NAMES {
        if !arrays.contains_key(name) {
            return Err(CallResult::failure(
                "bad_reply",
                &format!("the engine reply is missing array '{name}'"),
            ));
        }
    }
    Ok(arrays)
}

fn rejection_reason(reason: &Rejection) -> &'static str {
    match reason {
        Rejection::StaleRevision => "stale",
        Rejection::Cancelled => "cancelled",
        Rejection::Superseded => "superseded",
        Rejection::EngineRestarted => "restarted",
        Rejection::Unknown => "unknown",
        Rejection::WrongDestination => "wrong_destination",
        Rejection::SchemaVersionMismatch => "schema",
        Rejection::RevisionNotIncreased => "stale",
    }
}

fn clipped_lower(arrays: &Arrays) -> bool {
    arrays.get("band_lower").is_some_and(|values| {
        values
            .iter()
            .any(|value| value.is_finite() && *value <= 0.0)
    })
}

fn result_notes(result: &DrawnResult) -> Vec<String> {
    let mut notes = Vec::new();
    if result.engine.backend == Backend::NumpyFallback
        && let Some(reason) = &result.engine.fallback_reason
    {
        notes.push(reason.clone());
    }
    if clipped_lower(&result.arrays) {
        notes.push("a nonpositive lower band edge was drawn at the axis edge".into());
    }
    if result
        .arrays
        .get("one_average")
        .is_some_and(|values| values.contains(&1.0))
    {
        notes.push("circles mark bins with one average".into());
    }
    if result
        .arrays
        .get("asd_emp_dev")
        .is_some_and(|values| values.iter().any(|value| !value.is_finite()))
    {
        notes.push("the empirical width is unavailable at some bins".into());
    }
    if let Some(message) = &result.page_error {
        notes.push(message.clone());
    }
    notes
}

fn result_summary(result: &DrawnResult) -> String {
    format!(
        "{} bins, {}",
        result.arrays.get("f").map(Vec::len).unwrap_or(0),
        engine_label(result.engine.backend)
    )
}

fn array_comparisons(saved: &BTreeMap<String, Vec<f64>>, current: &Arrays) -> Value {
    let mut rows = Vec::new();
    for name in ARRAY_NAMES {
        let left = saved.get(name).map(Vec::as_slice).unwrap_or(&[]);
        let right = current.get(name).map(Vec::as_slice).unwrap_or(&[]);
        let lengths_match = left.len() == right.len();
        let n = left.len().min(right.len());
        let mut nan_positions_match = lengths_match;
        let mut best_bin = 0_usize;
        let mut best_abs = 0.0_f64;
        let mut best_rel = Value::Null;
        let mut found = false;
        for index in 0..n {
            let left_nan = left[index].is_nan();
            let right_nan = right[index].is_nan();
            if left_nan != right_nan {
                nan_positions_match = false;
            }
            if left_nan || right_nan {
                continue;
            }
            let abs = (left[index] - right[index]).abs();
            if !abs.is_finite() {
                continue;
            }
            if !found || abs > best_abs {
                found = true;
                best_bin = index;
                best_abs = abs;
                best_rel = if left[index] == 0.0 {
                    Value::Null
                } else {
                    json!(abs / left[index].abs())
                };
            }
        }
        if left.len() != right.len() {
            nan_positions_match = false;
        }
        rows.push(json!({
            "array": name,
            "bin": best_bin,
            "absolute_error": best_abs,
            "relative_error": best_rel,
            "nan_positions_match": nan_positions_match,
            "lengths_match": lengths_match,
        }));
    }
    Value::Array(rows)
}

fn next_counter<'a>(ids: impl Iterator<Item = &'a str>, prefix: &str) -> u64 {
    let mut max = 0_u64;
    for id in ids {
        if let Some(rest) = id.strip_prefix(prefix)
            && let Ok(value) = rest.parse::<u64>()
        {
            max = max.max(value);
        }
    }
    max + 1
}

fn python_literal(value: &Value) -> String {
    match value {
        Value::String(text) => script::python_repr(text),
        Value::Number(number) => number.to_string(),
        other => other.to_string(),
    }
}
