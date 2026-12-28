//! Document commands driven through JSON.
//!
//! A fake engine returns fixed arrays. SpecKit is not called.

use std::collections::BTreeMap;

use serde_json::{Value, json};

use super::import::{f8_payload, npy_v1, zip_members};
use crate::document::{CallResult, Document};
use crate::wav::write_pcm16_mono;
use zip::CompressionMethod;

const SESSION: &str = "11111111-1111-4111-8111-111111111111";
const DIGEST: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
const WHEEL: &str = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";

fn sine(n: usize) -> Vec<f64> {
    (0..n)
        .map(|i| (i as f64 * 0.17).sin() + 0.3 * (i as f64 * 0.041).cos())
        .collect()
}

fn npy_bytes(values: &[f64]) -> Vec<u8> {
    npy_v1(
        "<f8",
        false,
        &format!("({},)", values.len()),
        &f8_payload(values),
    )
}

fn engine_record() -> Value {
    json!({
        "backend": "numpy_fallback",
        "fallback_reason": "Numba was not loaded",
        "platform": "test",
        "versions": {
            "python": "3.14.2",
            "numpy": "2.4.6",
            "scipy": "1.18.0",
            "speckit": "1.1.0"
        },
        "speckit_wheel_sha256": WHEEL
    })
}

fn fake_arrays(n: usize) -> BTreeMap<String, Vec<f64>> {
    let mut arrays = BTreeMap::new();
    let f: Vec<f64> = (0..n).map(|i| 0.01 * (i as f64 + 1.0)).collect();
    let asd: Vec<f64> = (0..n)
        .map(|i| 0.3 + 0.05 * (i as f64 * 0.4).sin())
        .collect();
    arrays.insert("f".into(), f);
    arrays.insert("asd".into(), asd.clone());
    arrays.insert("asd_dev".into(), vec![0.02; n]);
    arrays.insert(
        "asd_emp_dev".into(),
        (0..n)
            .map(|i| if i == 0 { f64::NAN } else { 0.03 })
            .collect(),
    );
    arrays.insert("nu".into(), vec![8.0; n]);
    arrays.insert(
        "K".into(),
        (0..n).map(|i| if i == 0 { 1.0 } else { 4.0 }).collect(),
    );
    arrays.insert("band_lower".into(), asd.iter().map(|v| v - 0.02).collect());
    arrays.insert("band_upper".into(), asd.iter().map(|v| v + 0.02).collect());
    arrays.insert(
        "one_average".into(),
        (0..n).map(|i| if i == 0 { 1.0 } else { 0.0 }).collect(),
    );
    arrays
}

fn arrays_payload(arrays: &BTreeMap<String, Vec<f64>>) -> (Value, Vec<u8>) {
    let names = [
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
    let mut spec = Vec::new();
    let mut payload = Vec::new();
    for name in names {
        let values = &arrays[name];
        spec.push(json!([name, values.len()]));
        for value in values {
            payload.extend_from_slice(&value.to_le_bytes());
        }
    }
    (json!(spec), payload)
}

fn parse(result: &CallResult) -> Value {
    serde_json::from_str(&result.json).expect("reply JSON")
}

fn call(doc: &mut Document, command: Value, payload: &[u8]) -> (Value, Vec<u8>) {
    let result = doc.call(&command.to_string(), payload);
    (parse(&result), result.payload)
}

fn expect_ok(doc: &mut Document, command: Value, payload: &[u8]) -> Value {
    let (reply, _) = call(doc, command, payload);
    assert_eq!(reply["ok"], true, "{reply}");
    reply
}

fn import_confirm(doc: &mut Document, name: &str, bytes: &[u8], extra: Value) -> Value {
    let reply = expect_ok(
        doc,
        json!({"op": "import", "session_id": SESSION, "name": name, "path": null}),
        bytes,
    );
    if reply["state"]["draft"]["needs"]
        .as_array()
        .is_some_and(|needs| needs.iter().any(|item| item == "rate"))
    {
        let mut configure = json!({"op": "configure_import", "sample_rate_hz": 20.0, "unit": "V"});
        if let Some(map) = extra.as_object() {
            for (key, value) in map {
                configure[key] = value.clone();
            }
        }
        expect_ok(doc, configure, &[]);
    } else if extra.as_object().is_some_and(|map| !map.is_empty()) {
        let mut configure = json!({"op": "configure_import"});
        if let Some(map) = extra.as_object() {
            for (key, value) in map {
                configure[key] = value.clone();
            }
        }
        expect_ok(doc, configure, &[]);
    } else {
        expect_ok(doc, json!({"op": "configure_import", "unit": "V"}), &[]);
    }
    expect_ok(doc, json!({"op": "confirm_import"}), &[])
}

fn compute_accept(doc: &mut Document) -> Value {
    expect_ok(
        doc,
        json!({"op": "set_engine", "engine": engine_record()}),
        &[],
    );
    let (reply, _) = call(doc, json!({"op": "compute_request"}), &[]);
    assert_eq!(reply["ok"], true, "{reply}");
    let request = reply["request"].clone();
    let arrays = fake_arrays(8);
    let (spec, payload) = arrays_payload(&arrays);
    let header = json!({
        "schema": "speckit-request/1",
        "id": request["id"],
        "op": "compute",
        "revision": request["revision"],
        "destination": "spectrum",
        "kind": "full",
        "ok": true,
        "engine": engine_record(),
        "plan_digest": DIGEST,
        "arrays": spec,
    });
    expect_ok(
        doc,
        json!({"op": "accept_reply", "reply": header}),
        &payload,
    )
}

#[test]
fn five_formats_import_to_accepted_reply() {
    let values = sine(32);
    let npy = npy_bytes(&values);
    let npz_member = npy_bytes(&values);
    let npz = zip_members(&[("x.npy", &npz_member, CompressionMethod::Stored)]);
    let mut csv = String::from("x\n");
    let mut tsv = String::from("x\n");
    for value in &values {
        csv.push_str(&format!("{value}\n"));
        tsv.push_str(&format!("{value}\n"));
    }
    let wav_samples: Vec<i16> = values.iter().map(|v| (v * 1000.0) as i16).collect();
    let wav = write_pcm16_mono(20, &wav_samples);
    let cases: [(&str, &[u8], Value); 5] = [
        ("record.npy", &npy, json!({})),
        ("record.npz", &npz, json!({"channel": "x"})),
        (
            "record.csv",
            csv.as_bytes(),
            json!({"csv_header": "present"}),
        ),
        (
            "record.tsv",
            tsv.as_bytes(),
            json!({"csv_header": "present"}),
        ),
        ("record.wav", &wav, json!({})),
    ];
    for (name, bytes, extra) in cases {
        let mut doc = Document::new(None);
        let state = import_confirm(&mut doc, name, bytes, extra);
        assert_eq!(state["state"]["session_id"], SESSION, "{name}");
        assert!(state["state"]["signal"]["n_samples"].as_u64().unwrap() > 0);
        let accepted = compute_accept(&mut doc);
        assert_eq!(accepted["accepted"], true, "{name}: {accepted}");
        assert_eq!(accepted["state"]["result"]["current"], true, "{name}");
        assert_eq!(
            accepted["state"]["result"]["engine_label"], "NumPy fallback",
            "{name}"
        );
    }
}

#[test]
fn missing_rate_lists_channels_and_refuses_confirm() {
    let mut doc = Document::new(None);
    let bytes = npy_bytes(&sine(16));
    let reply = expect_ok(
        &mut doc,
        json!({"op": "import", "session_id": SESSION, "name": "record.npy", "path": null}),
        &bytes,
    );
    assert!(
        reply["state"]["draft"]["channels"]
            .as_array()
            .is_some_and(|channels| !channels.is_empty())
    );
    assert!(
        reply["state"]["draft"]["needs"]
            .as_array()
            .unwrap()
            .iter()
            .any(|item| item == "rate")
    );
    let refused = parse(&doc.call(r#"{"op":"confirm_import"}"#, &[]));
    assert_eq!(refused["ok"], false);
}

#[test]
fn interval_and_time_column_store_the_rate() {
    let mut doc = Document::new(None);
    let bytes = npy_bytes(&sine(16));
    expect_ok(
        &mut doc,
        json!({"op": "import", "session_id": SESSION, "name": "record.npy", "path": null}),
        &bytes,
    );
    expect_ok(
        &mut doc,
        json!({"op": "configure_import", "sample_interval_s": 0.05, "unit": "V"}),
        &[],
    );
    let confirmed = expect_ok(&mut doc, json!({"op": "confirm_import"}), &[]);
    assert_eq!(confirmed["state"]["signal"]["rate_origin"], "interval");
    assert_eq!(
        confirmed["state"]["signal"]["sample_rate_hz"]
            .as_f64()
            .unwrap(),
        1.0 / 0.05
    );

    let mut csv = String::from("t,x\n");
    for i in 0..8000 {
        csv.push_str(&format!("{},1.0\n", i as f64 * 0.05));
    }
    let mut doc = Document::new(None);
    expect_ok(
        &mut doc,
        json!({"op": "import", "session_id": SESSION, "name": "times.csv", "path": null}),
        csv.as_bytes(),
    );
    expect_ok(
        &mut doc,
        json!({"op": "configure_import", "channel": "x", "time_column": "t", "csv_header": "present", "unit": "V"}),
        &[],
    );
    let confirmed = expect_ok(&mut doc, json!({"op": "confirm_import"}), &[]);
    assert_eq!(confirmed["state"]["signal"]["rate_origin"], "timestamps");
    assert_eq!(
        confirmed["state"]["signal"]["sample_rate_hz"]
            .as_f64()
            .unwrap(),
        19.999999999999996
    );
}

#[test]
fn start_time_with_time_column_is_refused() {
    let mut doc = Document::new(None);
    let csv = "t,x\n0.0,1\n0.05,2\n0.10,3\n";
    expect_ok(
        &mut doc,
        json!({"op": "import", "session_id": SESSION, "name": "times.csv", "path": null}),
        csv.as_bytes(),
    );
    let refused = parse(
        &doc.call(
            &json!({
                "op": "configure_import",
                "channel": "x",
                "time_column": "t",
                "start_time": {"kind": "seconds", "value": 0.0},
                "csv_header": "present"
            })
            .to_string(),
            &[],
        ),
    );
    assert_eq!(refused["ok"], false);
}

#[test]
fn findings_and_nonfinite_range() {
    let mut values = sine(32);
    values[2] = f64::NAN;
    values[20] = f64::INFINITY;
    values[4] = 100.0;
    values[5] = 100.0;
    let bytes = npy_bytes(&values);
    let mut doc = Document::new(None);
    let imported = expect_ok(
        &mut doc,
        json!({"op": "import", "session_id": SESSION, "name": "record.npy", "path": null}),
        &bytes,
    );
    let findings = imported["state"]["draft"]["findings"].as_array().unwrap();
    assert!(findings.iter().any(|item| item["kind"] == "nan"));
    assert!(findings.iter().any(|item| item["kind"] == "infinity"));
    expect_ok(
        &mut doc,
        json!({"op": "configure_import", "sample_rate_hz": 20.0, "unit": "V"}),
        &[],
    );
    expect_ok(&mut doc, json!({"op": "confirm_import"}), &[]);
    expect_ok(
        &mut doc,
        json!({"op": "set_analysis", "start": 8, "stop": 16}),
        &[],
    );
    let ok = parse(&doc.call(r#"{"op":"compute_request"}"#, &[]));
    assert_eq!(
        ok["ok"], true,
        "NaN outside the range must be allowed: {ok}"
    );
    expect_ok(&mut doc, json!({"op": "cancel"}), &[]);
    expect_ok(
        &mut doc,
        json!({"op": "set_analysis", "start": 0, "stop": 8}),
        &[],
    );
    let refused = parse(&doc.call(r#"{"op":"compute_request"}"#, &[]));
    assert_eq!(refused["error"]["code"], "nonfinite_samples");
}

#[test]
fn gaps_refuse_confirm() {
    let csv = "t,x\n0.0,1\n1.0,2\n2.0,3\n5.0,4\n";
    let mut doc = Document::new(None);
    expect_ok(
        &mut doc,
        json!({"op": "import", "session_id": SESSION, "name": "gaps.csv", "path": null}),
        csv.as_bytes(),
    );
    expect_ok(
        &mut doc,
        json!({"op": "configure_import", "channel": "x", "time_column": "t", "sample_rate_hz": 1.0, "csv_header": "present"}),
        &[],
    );
    let refused = parse(&doc.call(r#"{"op":"confirm_import"}"#, &[]));
    assert_eq!(refused["error"]["code"], "time_not_uniform");
}

#[test]
fn calibration_and_subrange_reach_the_request() {
    let mut doc = Document::new(None);
    import_confirm(
        &mut doc,
        "record.npy",
        &npy_bytes(&sine(32)),
        json!({"gain": 2.5, "offset": -1.0}),
    );
    expect_ok(
        &mut doc,
        json!({"op": "set_analysis", "start": 4, "stop": 20}),
        &[],
    );
    let (reply, payload) = call(&mut doc, json!({"op": "compute_request"}), &[]);
    assert_eq!(reply["ok"], true, "{reply}");
    assert_eq!(reply["request"]["gain"], 2.5);
    assert_eq!(reply["request"]["offset"], -1.0);
    assert_eq!(reply["request"]["start"], 4);
    assert_eq!(reply["request"]["stop"], 20);
    assert_eq!(payload.len(), 32 * 8);
}

#[test]
fn cap_counts_the_time_column() {
    let csv = "t,x\n0.0,1\n0.05,2\n0.10,3\n0.15,4\n";
    // 4 rows, 2 columns: 8 decoded values.
    let mut below = Document::new(Some(9));
    let ok = parse(&below.call(
        &json!({"op": "import", "session_id": SESSION, "name": "t.csv", "path": null}).to_string(),
        csv.as_bytes(),
    ));
    assert_eq!(ok["ok"], true, "{ok}");

    let mut at = Document::new(Some(8));
    let ok = parse(&at.call(
        &json!({"op": "import", "session_id": SESSION, "name": "t.csv", "path": null}).to_string(),
        csv.as_bytes(),
    ));
    assert_eq!(ok["ok"], true, "{ok}");

    let mut above = Document::new(Some(7));
    let refused = parse(&above.call(
        &json!({"op": "import", "session_id": SESSION, "name": "t.csv", "path": null}).to_string(),
        csv.as_bytes(),
    ));
    assert_eq!(refused["error"]["code"], "over_limit");
    assert_eq!(refused["error"]["requested_values"], 8);
    assert_eq!(refused["error"]["allowed_values"], 7);
    assert!(
        refused["error"]["message"]
            .as_str()
            .unwrap()
            .contains("desktop")
    );
}

#[test]
fn refused_import_leaves_the_session() {
    let mut doc = Document::new(None);
    import_confirm(&mut doc, "record.npy", &npy_bytes(&sine(16)), json!({}));
    let before = expect_ok(&mut doc, json!({"op": "state"}), &[]);
    let refused = parse(&doc.call(
        &json!({"op": "import", "session_id": SESSION, "name": "bad.h5", "path": null}).to_string(),
        b"hdf5",
    ));
    assert_eq!(refused["ok"], false);
    let after = expect_ok(&mut doc, json!({"op": "state"}), &[]);
    assert_eq!(before["state"]["signal"], after["state"]["signal"]);
}

#[test]
fn stale_cancelled_superseded_and_restarted_replies() {
    let mut doc = Document::new(None);
    import_confirm(&mut doc, "record.npy", &npy_bytes(&sine(16)), json!({}));
    let (first, _) = call(&mut doc, json!({"op": "compute_request"}), &[]);
    let (second, _) = call(&mut doc, json!({"op": "compute_request"}), &[]);
    let arrays = fake_arrays(4);
    let (spec, payload) = arrays_payload(&arrays);
    let stale_header = json!({
        "schema": "speckit-request/1",
        "id": first["request"]["id"],
        "op": "compute",
        "revision": first["request"]["revision"],
        "destination": "spectrum",
        "kind": "full",
        "ok": true,
        "engine": engine_record(),
        "plan_digest": DIGEST,
        "arrays": spec,
    });
    let superseded = expect_ok(
        &mut doc,
        json!({"op": "accept_reply", "reply": stale_header}),
        &payload,
    );
    assert_eq!(superseded["accepted"], false);
    assert_eq!(superseded["reason"], "superseded");

    expect_ok(&mut doc, json!({"op": "cancel"}), &[]);
    let cancelled_header = json!({
        "schema": "speckit-request/1",
        "id": second["request"]["id"],
        "op": "compute",
        "revision": second["request"]["revision"],
        "destination": "spectrum",
        "kind": "full",
        "ok": true,
        "engine": engine_record(),
        "plan_digest": DIGEST,
        "arrays": spec,
    });
    let cancelled = expect_ok(
        &mut doc,
        json!({"op": "accept_reply", "reply": cancelled_header}),
        &payload,
    );
    assert_eq!(cancelled["reason"], "cancelled");

    let (third, _) = call(&mut doc, json!({"op": "compute_request"}), &[]);
    expect_ok(
        &mut doc,
        json!({"op": "set_analysis", "start": 0, "stop": 12}),
        &[],
    );
    let stale = expect_ok(
        &mut doc,
        json!({"op": "accept_reply", "reply": {
            "schema": "speckit-request/1",
            "id": third["request"]["id"],
            "op": "compute",
            "revision": third["request"]["revision"],
            "destination": "spectrum",
            "kind": "full",
            "ok": true,
            "engine": engine_record(),
            "plan_digest": DIGEST,
            "arrays": spec,
        }}),
        &payload,
    );
    assert_eq!(stale["reason"], "stale");

    let (fourth, _) = call(&mut doc, json!({"op": "compute_request"}), &[]);
    expect_ok(
        &mut doc,
        json!({"op": "engine_restarted", "message": "stopped"}),
        &[],
    );
    let restarted = expect_ok(
        &mut doc,
        json!({"op": "accept_reply", "reply": {
            "schema": "speckit-request/1",
            "id": fourth["request"]["id"],
            "op": "compute",
            "revision": fourth["request"]["revision"],
            "destination": "spectrum",
            "kind": "full",
            "ok": true,
            "engine": engine_record(),
            "plan_digest": DIGEST,
            "arrays": spec,
        }}),
        &payload,
    );
    assert_eq!(restarted["reason"], "restarted");
}

#[test]
fn edit_refuses_export_and_keeps_the_engine_label() {
    let mut doc = Document::new(None);
    import_confirm(&mut doc, "record.npy", &npy_bytes(&sine(16)), json!({}));
    compute_accept(&mut doc);
    expect_ok(
        &mut doc,
        json!({"op": "set_analysis", "settings": {"Jdes": 40}}),
        &[],
    );
    let state = expect_ok(&mut doc, json!({"op": "state"}), &[]);
    assert_eq!(state["state"]["result"]["current"], false);
    assert_eq!(state["state"]["result"]["engine_label"], "NumPy fallback");
    let refused = parse(&doc.call(r#"{"op":"export","format":"png","scale":1.0}"#, &[]));
    assert_eq!(refused["error"]["code"], "not_exportable");
    let page = parse(&doc.call(r#"{"op":"page","format":"svg"}"#, &[]));
    assert_eq!(page["ok"], true, "{page}");
}

#[test]
fn save_open_round_trips_and_replay_failures() {
    let bytes = npy_bytes(&sine(16));
    let mut doc = Document::new(None);
    import_confirm(&mut doc, "record.npy", &bytes, json!({}));
    compute_accept(&mut doc);
    let (saved, archive) = call(&mut doc, json!({"op": "save", "storage": "embedded"}), &[]);
    assert_eq!(saved["ok"], true, "{saved}");
    let (saved_again, archive_again) =
        call(&mut doc, json!({"op": "save", "storage": "embedded"}), &[]);
    assert_eq!(saved_again["ok"], true);
    assert_eq!(archive, archive_again);

    let mut opened = Document::new(None);
    let open = expect_ok(
        &mut opened,
        json!({"op": "open", "name": "session.speckitsession"}),
        &archive,
    );
    assert_eq!(open["state"]["replay"]["status"], "needs_engine");
    assert_eq!(open["state"]["result"]["historical"], true);
    expect_ok(
        &mut opened,
        json!({"op": "set_engine", "engine": engine_record()}),
        &[],
    );
    let ready = expect_ok(&mut opened, json!({"op": "state"}), &[]);
    assert_eq!(ready["state"]["replay"]["status"], "ready");
    let (request, _) = call(&mut opened, json!({"op": "compute_request"}), &[]);
    assert_eq!(request["request"]["expected_plan_digest"], DIGEST);
    let arrays = fake_arrays(8);
    let (spec, payload) = arrays_payload(&arrays);
    let verified = expect_ok(
        &mut opened,
        json!({"op": "accept_reply", "reply": {
            "schema": "speckit-request/1",
            "id": request["request"]["id"],
            "op": "compute",
            "revision": request["request"]["revision"],
            "destination": "spectrum",
            "kind": "full",
            "ok": true,
            "engine": engine_record(),
            "plan_digest": DIGEST,
            "arrays": spec,
        }}),
        &payload,
    );
    assert_eq!(verified["state"]["replay"]["status"], "verified");

    let mut linked_doc = Document::new(None);
    import_confirm(&mut linked_doc, "record.npy", &bytes, json!({}));
    compute_accept(&mut linked_doc);
    let (_, linked) = call(
        &mut linked_doc,
        json!({"op": "save", "storage": "linked", "path": "record.npy"}),
        &[],
    );
    let mut missing = Document::new(None);
    let opened_linked = expect_ok(
        &mut missing,
        json!({"op": "open", "name": "linked.speckitsession"}),
        &linked,
    );
    assert_eq!(opened_linked["state"]["replay"]["status"], "needs_source");
    assert_eq!(opened_linked["state"]["signal"]["path_hint"], "record.npy");
    let saved = expect_ok(&mut linked_doc, json!({"op": "state"}), &[]);
    assert_eq!(saved["state"]["signal"]["path_hint"], "record.npy");
    let mut changed = bytes.clone();
    let last = changed.len() - 1;
    changed[last] ^= 0x01;
    let checksum = parse(&missing.call(
        &json!({"op": "provide_source", "name": "record.npy", "path": null}).to_string(),
        &changed,
    ));
    assert_eq!(checksum["ok"], false);

    let mut mismatch_engine = engine_record();
    mismatch_engine["versions"]["numpy"] = json!("0.0.0");
    let mut pin_doc = Document::new(None);
    expect_ok(
        &mut pin_doc,
        json!({"op": "open", "name": "session.speckitsession"}),
        &archive,
    );
    expect_ok(
        &mut pin_doc,
        json!({"op": "set_engine", "engine": mismatch_engine}),
        &[],
    );
    let pin_state = expect_ok(&mut pin_doc, json!({"op": "state"}), &[]);
    assert_eq!(pin_state["state"]["replay"]["status"], "mismatch");

    let mut backend = engine_record();
    backend["backend"] = json!("serial_numba");
    backend["fallback_reason"] = Value::Null;
    backend["versions"]["numba"] = json!("0.68.1");
    let mut backend_doc = Document::new(None);
    expect_ok(
        &mut backend_doc,
        json!({"op": "open", "name": "session.speckitsession"}),
        &archive,
    );
    expect_ok(
        &mut backend_doc,
        json!({"op": "set_engine", "engine": backend}),
        &[],
    );
    let backend_state = expect_ok(&mut backend_doc, json!({"op": "state"}), &[]);
    assert_eq!(backend_state["state"]["replay"]["status"], "ready");
    assert_eq!(
        backend_state["state"]["replay"]["backend_change"]["saved"],
        "numpy_fallback"
    );
    assert_eq!(
        backend_state["state"]["replay"]["backend_change"]["current"],
        "serial_numba"
    );

    let mut digest_doc = Document::new(None);
    expect_ok(
        &mut digest_doc,
        json!({"op": "open", "name": "session.speckitsession"}),
        &archive,
    );
    expect_ok(
        &mut digest_doc,
        json!({"op": "set_engine", "engine": engine_record()}),
        &[],
    );
    let (request, _) = call(&mut digest_doc, json!({"op": "compute_request"}), &[]);
    let mismatch = expect_ok(
        &mut digest_doc,
        json!({"op": "accept_reply", "reply": {
            "schema": "speckit-request/1",
            "id": request["request"]["id"],
            "op": "compute",
            "revision": request["request"]["revision"],
            "destination": "spectrum",
            "kind": "full",
            "ok": true,
            "digest_mismatch": true,
            "engine": engine_record(),
            "plan_digest": "cccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccc",
            "arrays": [],
        }}),
        &[],
    );
    assert_eq!(mismatch["reason"], "digest_mismatch");

    let mut settings_doc = Document::new(None);
    expect_ok(
        &mut settings_doc,
        json!({"op": "open", "name": "session.speckitsession"}),
        &archive,
    );
    expect_ok(
        &mut settings_doc,
        json!({"op": "set_analysis", "settings": {"Jdes": 12}}),
        &[],
    );
    let edited = expect_ok(&mut settings_doc, json!({"op": "state"}), &[]);
    assert_eq!(edited["state"]["result"]["historical"], true);

    let proto = parse(&Document::new(None).call(
        r#"{"op":"open","name":"old.speckitsession"}"#,
        b"not-a-session",
    ));
    assert_eq!(proto["ok"], false);
}

#[test]
fn saved_arrays_survive_edit_replay_and_recompute() {
    let mut doc = Document::new(None);
    import_confirm(&mut doc, "record.npy", &npy_bytes(&sine(16)), json!({}));
    compute_accept(&mut doc);
    let (_, archive) = call(&mut doc, json!({"op": "save", "storage": "embedded"}), &[]);
    expect_ok(
        &mut doc,
        json!({"op": "set_analysis", "settings": {"Kdes": 8}}),
        &[],
    );
    compute_accept(&mut doc);
    let (_, archive2) = call(&mut doc, json!({"op": "save", "storage": "embedded"}), &[]);
    let loaded = crate::session::read_session(
        &archive2,
        &crate::session::SessionLimits::new(16 * 1024 * 1024, 32 * 1024 * 1024),
    )
    .unwrap();
    assert!(loaded.arrays.contains_key("an-1"));
    assert!(loaded.manifest.analyses.len() >= 2);

    let mut opened = Document::new(None);
    expect_ok(
        &mut opened,
        json!({"op": "open", "name": "s.speckitsession"}),
        &archive,
    );
    expect_ok(&mut opened, json!({"op": "recompute_as_new"}), &[]);
    compute_accept(&mut opened);
    let (_, archive3) = call(
        &mut opened,
        json!({"op": "save", "storage": "embedded"}),
        &[],
    );
    let loaded = crate::session::read_session(
        &archive3,
        &crate::session::SessionLimits::new(16 * 1024 * 1024, 32 * 1024 * 1024),
    )
    .unwrap();
    assert!(loaded.arrays.contains_key("an-1"));
}

#[test]
fn page_export_metadata_script_and_save_without_result() {
    let mut doc = Document::new(None);
    import_confirm(&mut doc, "record.npy", &npy_bytes(&sine(16)), json!({}));
    let (saved, archive) = call(&mut doc, json!({"op": "save", "storage": "embedded"}), &[]);
    assert_eq!(saved["ok"], true, "save without a result: {saved}");
    let loaded = crate::session::read_session(
        &archive,
        &crate::session::SessionLimits::new(16 * 1024 * 1024, 32 * 1024 * 1024),
    )
    .unwrap();
    assert!(loaded.manifest.analyses[0].plan_digest.is_none());

    compute_accept(&mut doc);
    for format in ["png", "svg", "pdf"] {
        let (reply, payload) = call(
            &mut doc,
            json!({"op": "export", "format": format, "scale": 1.0}),
            &[],
        );
        assert_eq!(reply["ok"], true, "{format}: {reply}");
        assert!(!payload.is_empty(), "{format}");
    }
    let table = parse(&doc.call(r#"{"op":"table"}"#, &[]));
    assert_eq!(table["ok"], true, "{table}");
    assert_eq!(table["engine_label"], "NumPy fallback");
    let state = expect_ok(&mut doc, json!({"op": "state"}), &[]);
    let python = state["state"]["python"].as_str().unwrap();
    assert!(python.contains("compute_spectrum("), "{python}");
    assert!(!python.contains('\n'));
    let (script_reply, script) = call(&mut doc, json!({"op": "export_script"}), &[]);
    assert_eq!(script_reply["ok"], true, "{script_reply}");
    let text = String::from_utf8(script).unwrap();
    assert!(text.contains("SOURCE_SHA256"));
    assert!(text.contains("speckit_host.render"));
    assert!(text.contains("interpolate_nonfinite") || text.contains("REPAIRS"));
}

#[test]
fn hostile_file_name_is_escaped_in_the_script() {
    let mut doc = Document::new(None);
    let name = "rec\"ord.npy";
    // Import refuses a quote? The name is still a single file name.
    let imported = parse(&doc.call(
        &json!({"op": "import", "session_id": SESSION, "name": name, "path": null}).to_string(),
        &npy_bytes(&sine(16)),
    ));
    if imported["ok"] == true {
        expect_ok(
            &mut doc,
            json!({"op": "configure_import", "sample_rate_hz": 20.0, "unit": "V"}),
            &[],
        );
        expect_ok(&mut doc, json!({"op": "confirm_import"}), &[]);
        compute_accept(&mut doc);
        let (_, script) = call(&mut doc, json!({"op": "export_script"}), &[]);
        let text = String::from_utf8(script).unwrap();
        assert!(text.contains("rec\\\"ord.npy") || text.contains("SOURCE_NAME"));
        assert!(!text.contains("SOURCE_NAME = \"rec\"ord.npy\""));
    }
}

#[test]
fn malformed_commands_never_panic() {
    let mut doc = Document::new(Some(100));
    let commands = [
        "",
        "{",
        "[]",
        r#"{"op":1}"#,
        r#"{"op":"nope"}"#,
        r#"{"op":"import"}"#,
        r#"{"op":"accept_reply"}"#,
        r#"{"op":"page"}"#,
        r#"{"op":"save"}"#,
        r#"{"op":"open","name":"x"}"#,
        r#"{"op":"configure_import","gain":"x"}"#,
        r#"{"op":"set_analysis","start":-1}"#,
    ];
    for command in commands {
        let _ = doc.call(command, b"\xff\x00");
    }
}

#[test]
fn constant_record_does_not_panic() {
    let mut doc = Document::new(None);
    import_confirm(&mut doc, "zeros.npy", &npy_bytes(&[0.0; 16]), json!({}));
    expect_ok(
        &mut doc,
        json!({"op": "set_engine", "engine": engine_record()}),
        &[],
    );
    let (request, _) = call(&mut doc, json!({"op": "compute_request"}), &[]);
    let mut arrays = fake_arrays(4);
    arrays.insert("asd".into(), vec![0.0; 4]);
    arrays.insert("band_lower".into(), vec![0.0; 4]);
    arrays.insert("band_upper".into(), vec![0.0; 4]);
    let (spec, payload) = arrays_payload(&arrays);
    let accepted = parse(
        &doc.call(
            &json!({"op": "accept_reply", "reply": {
                "schema": "speckit-request/1",
                "id": request["request"]["id"],
                "op": "compute",
                "revision": request["request"]["revision"],
                "destination": "spectrum",
                "kind": "full",
                "ok": true,
                "engine": engine_record(),
                "plan_digest": DIGEST,
                "arrays": spec,
            }})
            .to_string(),
            &payload,
        ),
    );
    assert_eq!(accepted["ok"], true, "{accepted}");
    let page = parse(&doc.call(r#"{"op":"page","format":"png","scale":1.0}"#, &[]));
    assert_eq!(page["ok"], false, "{page}");
    let table = parse(&doc.call(r#"{"op":"table"}"#, &[]));
    assert_eq!(table["ok"], true, "{table}");
}

#[test]
fn unsupported_and_prototype_schema_are_refused() {
    let mut doc = Document::new(None);
    import_confirm(&mut doc, "record.npy", &npy_bytes(&sine(8)), json!({}));
    compute_accept(&mut doc);
    let (_, archive) = call(&mut doc, json!({"op": "save", "storage": "embedded"}), &[]);
    for schema in ["speckit-session/2", "speckit-session-spike/1"] {
        let swapped = rewrite_schema(&archive, schema);
        let refused = parse(
            &Document::new(None).call(r#"{"op":"open","name":"x.speckitsession"}"#, &swapped),
        );
        assert_eq!(
            refused["error"]["code"], "unsupported_schema",
            "{schema}: {refused}"
        );
    }
}

#[test]
fn clipping_repair_pins_metadata_and_linked_source() {
    let mut values = sine(32);
    values[4] = 50.0;
    values[5] = 50.0;
    values[6] = f64::NAN;
    let bytes = npy_bytes(&values);
    let mut doc = Document::new(None);
    let imported = expect_ok(
        &mut doc,
        json!({"op": "import", "session_id": SESSION, "name": "clip.npy", "path": null}),
        &bytes,
    );
    let findings = imported["state"]["draft"]["findings"].as_array().unwrap();
    assert!(findings.iter().any(|item| item["kind"] == "clipping"));
    expect_ok(
        &mut doc,
        json!({
            "op": "configure_import",
            "sample_rate_hz": 20.0,
            "unit": "V",
            "repairs": [{"kind": "interpolate_nonfinite"}]
        }),
        &[],
    );
    expect_ok(&mut doc, json!({"op": "confirm_import"}), &[]);
    let request = parse(&doc.call(r#"{"op":"compute_request"}"#, &[]));
    assert_eq!(
        request["ok"], true,
        "a recorded repair allows compute: {request}"
    );
    expect_ok(&mut doc, json!({"op": "cancel"}), &[]);
    compute_accept(&mut doc);
    let exported = parse(&doc.call(r#"{"op":"export","format":"svg"}"#, &[]));
    assert_eq!(exported["ok"], true, "{exported}");
    let (_, svg) = call(&mut doc, json!({"op": "page", "format": "svg"}), &[]);
    let svg = String::from_utf8(svg).unwrap();
    for key in [
        "engine_label",
        "backend",
        "fallback_reason",
        "speckit",
        "numpy",
        "python",
        "plan_digest",
        "schema",
        "renderer_version",
    ] {
        assert!(svg.contains(key), "missing metadata {key}");
    }

    let (_, archive) = call(&mut doc, json!({"op": "save", "storage": "embedded"}), &[]);
    for field in ["python", "numpy", "scipy", "speckit"] {
        let mut opened = Document::new(None);
        expect_ok(
            &mut opened,
            json!({"op": "open", "name": "s.speckitsession"}),
            &archive,
        );
        let mut engine = engine_record();
        engine["versions"][field] = json!("0.0.1");
        expect_ok(
            &mut opened,
            json!({"op": "set_engine", "engine": engine}),
            &[],
        );
        let state = expect_ok(&mut opened, json!({"op": "state"}), &[]);
        assert_eq!(state["state"]["replay"]["status"], "mismatch", "{field}");
    }
    let mut opened = Document::new(None);
    expect_ok(
        &mut opened,
        json!({"op": "open", "name": "s.speckitsession"}),
        &archive,
    );
    let mut engine = engine_record();
    engine["speckit_wheel_sha256"] =
        json!("cccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccc");
    expect_ok(
        &mut opened,
        json!({"op": "set_engine", "engine": engine}),
        &[],
    );
    let state = expect_ok(&mut opened, json!({"op": "state"}), &[]);
    assert_eq!(state["state"]["replay"]["status"], "mismatch");

    let mut linked_doc = Document::new(None);
    import_confirm(
        &mut linked_doc,
        "record.npy",
        &npy_bytes(&sine(16)),
        json!({}),
    );
    compute_accept(&mut linked_doc);
    let (_, linked) = call(
        &mut linked_doc,
        json!({"op": "save", "storage": "linked", "path": "record.npy"}),
        &[],
    );
    let mut opened = Document::new(None);
    expect_ok(
        &mut opened,
        json!({"op": "open", "name": "linked.speckitsession"}),
        &linked,
    );
    expect_ok(
        &mut opened,
        json!({"op": "provide_source", "name": "record.npy", "path": null}),
        &npy_bytes(&sine(16)),
    );
    expect_ok(
        &mut opened,
        json!({"op": "set_engine", "engine": engine_record()}),
        &[],
    );
    let ready = expect_ok(&mut opened, json!({"op": "state"}), &[]);
    assert_eq!(ready["state"]["replay"]["status"], "ready");
}

fn rewrite_schema(archive: &[u8], schema: &str) -> Vec<u8> {
    let loaded = crate::session::read_session(
        archive,
        &crate::session::SessionLimits::new(16 * 1024 * 1024, 32 * 1024 * 1024),
    )
    .unwrap();
    let mut value = serde_json::to_value(&loaded.manifest).unwrap();
    value["schema"] = json!(schema);
    let json = serde_json::to_vec(&value).unwrap();
    let mut members: Vec<(String, Vec<u8>)> = vec![("session.json".into(), json)];
    for (id, bytes) in &loaded.embedded_sources {
        let name = &loaded.manifest.sources[0].original_name;
        members.push((format!("sources/{id}/{name}"), bytes.clone()));
    }
    for (analysis_id, arrays) in &loaded.arrays {
        for (name, values) in arrays {
            members.push((
                format!("results/{analysis_id}/{name}.npy"),
                crate::npy::write_f64_le(values),
            ));
        }
    }
    let packed: Vec<(&str, &[u8], zip::CompressionMethod)> = members
        .iter()
        .map(|(name, data)| {
            (
                name.as_str(),
                data.as_slice(),
                zip::CompressionMethod::Stored,
            )
        })
        .collect();
    zip_members(&packed)
}

fn read_saved(archive: &[u8]) -> crate::session::Session {
    crate::session::read_session(
        archive,
        &crate::session::SessionLimits::new(16 * 1024 * 1024, 32 * 1024 * 1024),
    )
    .unwrap()
}

fn wav_with_junk(samples: &[i16], junk: usize) -> Vec<u8> {
    let mut wav = write_pcm16_mono(20, samples);
    wav.extend_from_slice(b"JUNK");
    wav.extend_from_slice(&(junk as u32).to_le_bytes());
    wav.extend(std::iter::repeat_n(0, junk));
    if junk % 2 == 1 {
        wav.push(0);
    }
    let riff_size = (wav.len() - 8) as u32;
    wav[4..8].copy_from_slice(&riff_size.to_le_bytes());
    wav
}

#[test]
fn save_after_edit_does_not_attach_old_result() {
    let mut doc = Document::new(None);
    import_confirm(&mut doc, "record.npy", &npy_bytes(&sine(16)), json!({}));
    compute_accept(&mut doc);
    expect_ok(
        &mut doc,
        json!({"op": "set_analysis", "settings": {"Jdes": 40}}),
        &[],
    );
    let (_, archive) = call(&mut doc, json!({"op": "save", "storage": "embedded"}), &[]);
    let loaded = read_saved(&archive);
    assert_eq!(loaded.manifest.analyses[0].settings["Jdes"], 40);
    assert!(loaded.manifest.analyses[0].plan_digest.is_none());
    assert!(loaded.manifest.analyses[0].engine.is_none());
    assert!(loaded.arrays.is_empty());
}

#[test]
fn older_selections_are_kept_and_open_uses_analysis_ids() {
    let mut doc = Document::new(None);
    import_confirm(&mut doc, "record.npy", &npy_bytes(&sine(16)), json!({}));
    expect_ok(
        &mut doc,
        json!({"op": "set_analysis", "start": 2, "stop": 10}),
        &[],
    );
    compute_accept(&mut doc);
    call(&mut doc, json!({"op": "save", "storage": "embedded"}), &[]);
    expect_ok(
        &mut doc,
        json!({"op": "set_analysis", "start": 0, "stop": 16}),
        &[],
    );
    compute_accept(&mut doc);
    let (_, archive) = call(&mut doc, json!({"op": "save", "storage": "embedded"}), &[]);
    let loaded = read_saved(&archive);
    let first = loaded
        .manifest
        .selections
        .iter()
        .find(|item| item.id == "sel-1")
        .unwrap();
    assert_eq!((first.start, first.stop), (2, 10));
    let mut opened = Document::new(None);
    let state = expect_ok(
        &mut opened,
        json!({"op": "open", "name": "s.speckitsession"}),
        &archive,
    );
    assert_eq!(state["state"]["analysis"]["start"], 0);
    assert_eq!(state["state"]["analysis"]["stop"], 16);
}

#[test]
fn stale_result_keeps_its_labels_and_script() {
    let mut doc = Document::new(None);
    import_confirm(&mut doc, "record.npy", &npy_bytes(&sine(16)), json!({}));
    compute_accept(&mut doc);
    let before = expect_ok(&mut doc, json!({"op": "state"}), &[]);
    let band = before["state"]["result"]["band_label"].clone();
    expect_ok(
        &mut doc,
        json!({"op": "set_analysis", "uncertainty": {"kind": "analytic", "sigma": 3}}),
        &[],
    );
    let after = expect_ok(&mut doc, json!({"op": "state"}), &[]);
    assert_eq!(after["state"]["result"]["band_label"], band);
    assert_eq!(after["state"]["can"]["export_script"], false);
    let refused = parse(&doc.call(r#"{"op":"export_script"}"#, &[]));
    assert_eq!(refused["ok"], false);

    let mut saved = Document::new(None);
    import_confirm(&mut saved, "record.npy", &npy_bytes(&sine(16)), json!({}));
    compute_accept(&mut saved);
    let (_, archive) = call(
        &mut saved,
        json!({"op": "save", "storage": "embedded"}),
        &[],
    );
    let mut opened = Document::new(None);
    let open = expect_ok(
        &mut opened,
        json!({"op": "open", "name": "s.speckitsession"}),
        &archive,
    );
    assert_eq!(open["state"]["can"]["export_script"], true);
}

#[test]
fn csv_header_is_stored_and_reused() {
    let csv = "1,2\n3,4\n";
    let mut doc = Document::new(None);
    expect_ok(
        &mut doc,
        json!({"op": "import", "session_id": SESSION, "name": "pair.csv", "path": null}),
        csv.as_bytes(),
    );
    expect_ok(
        &mut doc,
        json!({
            "op": "configure_import",
            "channel": "1",
            "sample_rate_hz": 20.0,
            "csv_header": "present",
            "unit": "V"
        }),
        &[],
    );
    let confirmed = expect_ok(&mut doc, json!({"op": "confirm_import"}), &[]);
    assert_eq!(confirmed["state"]["signal"]["n_samples"], 1);
    assert_eq!(confirmed["state"]["signal"]["csv_header"], "present");
    compute_accept(&mut doc);
    let (_, script) = call(&mut doc, json!({"op": "export_script"}), &[]);
    let text = String::from_utf8(script).unwrap();
    assert!(text.contains("CSV_HEADER"));
    assert!(text.contains("present"));
    let (_, archive) = call(&mut doc, json!({"op": "save", "storage": "embedded"}), &[]);
    let loaded = read_saved(&archive);
    assert_eq!(
        loaded.manifest.signals[0].csv_header.as_deref(),
        Some("present")
    );
    let mut opened = Document::new(None);
    expect_ok(
        &mut opened,
        json!({"op": "open", "name": "s.speckitsession"}),
        &archive,
    );
    expect_ok(
        &mut opened,
        json!({"op": "set_engine", "engine": engine_record()}),
        &[],
    );
    let (_, payload) = call(&mut opened, json!({"op": "compute_request"}), &[]);
    assert_eq!(payload.len(), 8);
}

#[test]
fn accept_reply_refuses_a_success_without_engine_or_arrays() {
    let mut doc = Document::new(None);
    import_confirm(&mut doc, "record.npy", &npy_bytes(&sine(16)), json!({}));
    expect_ok(
        &mut doc,
        json!({"op": "set_engine", "engine": engine_record()}),
        &[],
    );
    let (request, _) = call(&mut doc, json!({"op": "compute_request"}), &[]);
    let arrays = fake_arrays(8);
    let (spec, payload) = arrays_payload(&arrays);
    let refused = parse(
        &doc.call(
            &json!({"op": "accept_reply", "reply": {
                "schema": "speckit-request/1",
                "id": request["request"]["id"],
                "op": "compute",
                "revision": request["request"]["revision"],
                "destination": "spectrum",
                "kind": "full",
                "ok": true,
                "plan_digest": DIGEST,
                "arrays": spec,
            }})
            .to_string(),
            &payload,
        ),
    );
    assert_eq!(refused["ok"], false);
    assert_eq!(refused["error"]["code"], "bad_reply");
    let accepted = expect_ok(
        &mut doc,
        json!({"op": "accept_reply", "reply": {
            "schema": "speckit-request/1",
            "id": request["request"]["id"],
            "op": "compute",
            "revision": request["request"]["revision"],
            "destination": "spectrum",
            "kind": "full",
            "ok": true,
            "engine": engine_record(),
            "plan_digest": DIGEST,
            "arrays": spec,
        }}),
        &payload,
    );
    assert_eq!(accepted["accepted"], true);
}

#[test]
fn save_refuses_an_archive_open_would_refuse() {
    let wav = wav_with_junk(&[1, 2, 3, 4], 100_000);
    let mut doc = Document::new(Some(8));
    import_confirm(&mut doc, "clip.wav", &wav, json!({}));
    let refused = parse(&doc.call(r#"{"op":"save","storage":"embedded"}"#, &[]));
    assert_eq!(refused["ok"], false, "{refused}");
    let mut open = Document::new(None);
    import_confirm(&mut open, "clip.wav", &wav, json!({}));
    let saved = parse(&open.call(r#"{"op":"save","storage":"embedded"}"#, &[]));
    assert_eq!(saved["ok"], true, "{saved}");
}

#[test]
fn sample_rate_difference_is_a_mismatch() {
    let wav = write_pcm16_mono(20, &[1, 2, 3, 4, 5, 6, 7, 8]);
    let mut doc = Document::new(None);
    import_confirm(&mut doc, "clip.wav", &wav, json!({}));
    compute_accept(&mut doc);
    let (_, archive) = call(&mut doc, json!({"op": "save", "storage": "embedded"}), &[]);
    let mut loaded = read_saved(&archive);
    loaded.manifest.signals[0].sample_rate_hz = 99.0;
    let rewritten = crate::session::write_session(&loaded).unwrap();
    let mut opened = Document::new(None);
    expect_ok(
        &mut opened,
        json!({"op": "open", "name": "s.speckitsession"}),
        &rewritten,
    );
    expect_ok(
        &mut opened,
        json!({"op": "set_engine", "engine": engine_record()}),
        &[],
    );
    let state = expect_ok(&mut opened, json!({"op": "state"}), &[]);
    assert_eq!(state["state"]["replay"]["status"], "mismatch");
    assert!(
        state["state"]["replay"]["reasons"]
            .as_array()
            .unwrap()
            .iter()
            .any(|reason| reason["code"] == "sample_rate")
    );
}

#[test]
fn saved_analysis_without_a_result_has_no_replay() {
    let mut doc = Document::new(None);
    import_confirm(&mut doc, "record.npy", &npy_bytes(&sine(16)), json!({}));
    let (_, archive) = call(&mut doc, json!({"op": "save", "storage": "embedded"}), &[]);
    let mut opened = Document::new(None);
    let state = expect_ok(
        &mut opened,
        json!({"op": "open", "name": "s.speckitsession"}),
        &archive,
    );
    assert!(state["state"]["replay"].is_null());
    expect_ok(
        &mut opened,
        json!({"op": "set_engine", "engine": engine_record()}),
        &[],
    );
    let request = parse(&opened.call(r#"{"op":"compute_request"}"#, &[]));
    assert_eq!(request["ok"], true, "{request}");
    assert!(request["request"]["expected_plan_digest"].is_null());
}

#[test]
fn edit_clears_replay_and_skips_comparison() {
    let mut doc = Document::new(None);
    import_confirm(&mut doc, "record.npy", &npy_bytes(&sine(16)), json!({}));
    compute_accept(&mut doc);
    let (_, archive) = call(&mut doc, json!({"op": "save", "storage": "embedded"}), &[]);
    let mut opened = Document::new(None);
    expect_ok(
        &mut opened,
        json!({"op": "open", "name": "s.speckitsession"}),
        &archive,
    );
    expect_ok(
        &mut opened,
        json!({"op": "set_engine", "engine": engine_record()}),
        &[],
    );
    expect_ok(
        &mut opened,
        json!({"op": "set_analysis", "settings": {"Jdes": 12}}),
        &[],
    );
    let edited = expect_ok(&mut opened, json!({"op": "state"}), &[]);
    assert!(edited["state"]["replay"].is_null());
    let accepted = compute_accept(&mut opened);
    assert_eq!(accepted["state"]["result"]["current"], true);
    assert!(accepted["state"]["result"].get("comparison").is_none());
    assert!(accepted["state"]["replay"].is_null());
}

#[test]
fn replay_reports_backend_change() {
    let mut doc = Document::new(None);
    import_confirm(&mut doc, "record.npy", &npy_bytes(&sine(16)), json!({}));
    compute_accept(&mut doc);
    let (_, archive) = call(&mut doc, json!({"op": "save", "storage": "embedded"}), &[]);
    let mut opened = Document::new(None);
    expect_ok(
        &mut opened,
        json!({"op": "open", "name": "s.speckitsession"}),
        &archive,
    );
    let mut backend = engine_record();
    backend["backend"] = json!("serial_numba");
    backend["fallback_reason"] = Value::Null;
    backend["versions"]["numba"] = json!("0.68.1");
    expect_ok(
        &mut opened,
        json!({"op": "set_engine", "engine": backend}),
        &[],
    );
    let state = expect_ok(&mut opened, json!({"op": "state"}), &[]);
    assert_eq!(
        state["state"]["replay"]["backend_change"],
        json!({"saved": "numpy_fallback", "current": "serial_numba"})
    );
}

#[test]
fn unreadable_embedded_source_is_not_a_missing_link() {
    let mut doc = Document::new(None);
    import_confirm(&mut doc, "record.npy", &npy_bytes(&sine(16)), json!({}));
    compute_accept(&mut doc);
    let (_, archive) = call(&mut doc, json!({"op": "save", "storage": "embedded"}), &[]);
    let mut loaded = read_saved(&archive);
    let garbage = b"not-a-numpy-file".to_vec();
    loaded.manifest.sources[0].sha256 = crate::hash::sha256_hex(&garbage);
    loaded.manifest.sources[0].byte_len = garbage.len() as u64;
    let id = loaded.manifest.sources[0].id.clone();
    loaded.embedded_sources.insert(id, garbage);
    let rewritten = crate::session::write_session(&loaded).unwrap();
    let mut opened = Document::new(None);
    let state = expect_ok(
        &mut opened,
        json!({"op": "open", "name": "s.speckitsession"}),
        &rewritten,
    );
    assert_eq!(state["state"]["replay"]["status"], "mismatch");
    assert!(
        state["state"]["replay"]["reasons"]
            .as_array()
            .unwrap()
            .iter()
            .any(|reason| reason["code"] == "source_unreadable")
    );
    assert_eq!(state["state"]["result"]["historical"], true);
    assert_eq!(state["state"]["can"]["recompute_as_new"], false);

    let mut capped = Document::new(Some(4));
    let over = expect_ok(
        &mut capped,
        json!({"op": "open", "name": "s.speckitsession"}),
        &archive,
    );
    assert_eq!(over["state"]["replay"]["status"], "mismatch");
    assert!(
        over["state"]["replay"]["reasons"]
            .as_array()
            .unwrap()
            .iter()
            .any(|reason| reason["code"] == "over_limit")
    );
}

#[test]
fn provide_source_accepts_a_different_name() {
    let bytes = npy_bytes(&sine(16));
    let mut doc = Document::new(None);
    import_confirm(&mut doc, "record.npy", &bytes, json!({}));
    compute_accept(&mut doc);
    let (_, archive) = call(
        &mut doc,
        json!({"op": "save", "storage": "linked", "path": "record.npy"}),
        &[],
    );
    let mut opened = Document::new(None);
    expect_ok(
        &mut opened,
        json!({"op": "open", "name": "linked.speckitsession"}),
        &archive,
    );
    expect_ok(
        &mut opened,
        json!({"op": "provide_source", "name": "copy.npy", "path": "found/copy.npy"}),
        &bytes,
    );
    expect_ok(
        &mut opened,
        json!({"op": "set_engine", "engine": engine_record()}),
        &[],
    );
    let ready = expect_ok(&mut opened, json!({"op": "state"}), &[]);
    assert_eq!(ready["state"]["replay"]["status"], "ready");
}

#[test]
fn comparison_is_one_entry_per_array() {
    let mut doc = Document::new(None);
    import_confirm(&mut doc, "record.npy", &npy_bytes(&sine(16)), json!({}));
    compute_accept(&mut doc);
    let (_, archive) = call(&mut doc, json!({"op": "save", "storage": "embedded"}), &[]);
    let mut opened = Document::new(None);
    expect_ok(
        &mut opened,
        json!({"op": "open", "name": "s.speckitsession"}),
        &archive,
    );
    expect_ok(
        &mut opened,
        json!({"op": "set_engine", "engine": engine_record()}),
        &[],
    );
    let (request, _) = call(&mut opened, json!({"op": "compute_request"}), &[]);
    let mut arrays = fake_arrays(8);
    arrays.get_mut("asd").unwrap()[1] += 0.5;
    arrays.get_mut("nu").unwrap()[0] = 99.0;
    let (spec, payload) = arrays_payload(&arrays);
    let verified = expect_ok(
        &mut opened,
        json!({"op": "accept_reply", "reply": {
            "schema": "speckit-request/1",
            "id": request["request"]["id"],
            "op": "compute",
            "revision": request["request"]["revision"],
            "destination": "spectrum",
            "kind": "full",
            "ok": true,
            "engine": engine_record(),
            "plan_digest": DIGEST,
            "arrays": spec,
        }}),
        &payload,
    );
    let comparison = verified["state"]["result"]["comparison"]
        .as_array()
        .unwrap();
    assert_eq!(comparison.len(), 9);
    let asd = comparison.iter().find(|row| row["array"] == "asd").unwrap();
    assert_eq!(asd["bin"], 1);
    assert!((asd["absolute_error"].as_f64().unwrap() - 0.5).abs() < 1e-12);
    assert_eq!(asd["lengths_match"], true);
    assert_eq!(asd["nan_positions_match"], true);
}

#[test]
fn refused_set_analysis_changes_nothing() {
    let mut doc = Document::new(None);
    import_confirm(&mut doc, "record.npy", &npy_bytes(&sine(16)), json!({}));
    let before = expect_ok(&mut doc, json!({"op": "state"}), &[]);
    let refused = parse(&doc.call(
        &json!({"op": "set_analysis", "start": 4, "stop": 2}).to_string(),
        &[],
    ));
    assert_eq!(refused["ok"], false);
    let after = expect_ok(&mut doc, json!({"op": "state"}), &[]);
    assert_eq!(
        after["state"]["analysis"]["start"],
        before["state"]["analysis"]["start"]
    );
    assert_eq!(after["state"]["revision"], before["state"]["revision"]);
}

#[test]
fn all_zero_asd_keeps_the_table_and_saves_no_figure() {
    let mut doc = Document::new(None);
    import_confirm(&mut doc, "zeros.npy", &npy_bytes(&[0.0; 16]), json!({}));
    expect_ok(
        &mut doc,
        json!({"op": "set_engine", "engine": engine_record()}),
        &[],
    );
    let (request, _) = call(&mut doc, json!({"op": "compute_request"}), &[]);
    let mut arrays = fake_arrays(4);
    arrays.insert("asd".into(), vec![0.0; 4]);
    arrays.insert("band_lower".into(), vec![0.0; 4]);
    arrays.insert("band_upper".into(), vec![0.0; 4]);
    let (spec, payload) = arrays_payload(&arrays);
    let accepted = expect_ok(
        &mut doc,
        json!({"op": "accept_reply", "reply": {
            "schema": "speckit-request/1",
            "id": request["request"]["id"],
            "op": "compute",
            "revision": request["request"]["revision"],
            "destination": "spectrum",
            "kind": "full",
            "ok": true,
            "engine": engine_record(),
            "plan_digest": DIGEST,
            "arrays": spec,
        }}),
        &payload,
    );
    assert!(
        accepted["state"]["result"]["notes"]
            .as_array()
            .unwrap()
            .iter()
            .any(|note| note.as_str().unwrap().contains("log axis"))
    );
    let page = parse(&doc.call(r#"{"op":"page","format":"png","scale":1.0}"#, &[]));
    assert_eq!(page["ok"], false);
    let table = parse(&doc.call(r#"{"op":"table"}"#, &[]));
    assert_eq!(table["ok"], true, "{table}");
    let (_, archive) = call(&mut doc, json!({"op": "save", "storage": "embedded"}), &[]);
    let loaded = read_saved(&archive);
    assert!(loaded.manifest.figures.is_empty());
    assert!(!loaded.arrays.is_empty());
}

#[test]
fn file_name_with_double_dot_is_allowed() {
    let mut doc = Document::new(None);
    let imported = parse(
        &doc.call(
            &json!({"op": "import", "session_id": SESSION, "name": "run..1.csv", "path": null})
                .to_string(),
            b"x\n1.0\n2.0\n",
        ),
    );
    assert_eq!(imported["ok"], true, "{imported}");
}

#[test]
fn configure_unit_does_not_reparse() {
    let mut doc = Document::new(None);
    expect_ok(
        &mut doc,
        json!({"op": "import", "session_id": SESSION, "name": "record.npy", "path": null}),
        &npy_bytes(&sine(16)),
    );
    let before = doc.parse_count();
    expect_ok(
        &mut doc,
        json!({
            "op": "configure_import",
            "sample_rate_hz": 20.0,
            "unit": "V",
            "gain": 2.0,
            "offset": 0.1,
            "start_time": {"kind": "seconds", "value": 0.0},
            "repairs": [{"kind": "interpolate_nonfinite"}]
        }),
        &[],
    );
    // Rate changed, so this configure may parse. A later unit-only change must not.
    let after_rate = doc.parse_count();
    assert!(after_rate >= before);
    expect_ok(
        &mut doc,
        json!({"op": "configure_import", "unit": "mV", "gain": 3.0, "offset": 0.0}),
        &[],
    );
    assert_eq!(doc.parse_count(), after_rate);
}

#[test]
fn exported_script_uses_product_loaders_and_png_scale_four() {
    let values = sine(32);
    let npy = npy_bytes(&values);
    let npz_member = npy_bytes(&values);
    let npz = zip_members(&[("x.npy", &npz_member, CompressionMethod::Stored)]);
    let mut csv = String::from("x\n");
    let mut tsv = String::from("x\n");
    for value in &values {
        csv.push_str(&format!("{value}\n"));
        tsv.push_str(&format!("{value}\n"));
    }
    let wav_samples: Vec<i16> = values.iter().map(|v| (v * 1000.0) as i16).collect();
    let wav = write_pcm16_mono(20, &wav_samples);
    let cases: [(&str, &[u8], Value, &[&str]); 5] = [
        (
            "record.npy",
            &npy,
            json!({}),
            &["def load_npy", "def _column"],
        ),
        (
            "record.npz",
            &npz,
            json!({"channel": "x"}),
            &["def load_npz", "def _npz_key", "def _column"],
        ),
        (
            "record.csv",
            csv.as_bytes(),
            json!({"csv_header": "present"}),
            &["def load_csv", "def _table", "def _is_number"],
        ),
        (
            "record.tsv",
            tsv.as_bytes(),
            json!({"csv_header": "present"}),
            &["def load_tsv", "def _table", "def _is_number"],
        ),
        (
            "record.wav",
            &wav,
            json!({}),
            &["def load_wav", "def _wav_chunks", "def _wav_frames"],
        ),
    ];
    for (name, bytes, extra, needles) in cases {
        let mut doc = Document::new(None);
        import_confirm(&mut doc, name, bytes, extra);
        compute_accept(&mut doc);
        let (reply, script) = call(&mut doc, json!({"op": "export_script"}), &[]);
        assert_eq!(reply["ok"], true, "{name}: {reply}");
        let text = String::from_utf8(script).unwrap();
        assert!(text.contains("class LoadError"), "{name}");
        assert!(text.contains("PNG_SCALE = 4.0"), "{name}");
        assert!(text.contains("np.flatnonzero"), "{name}");
        assert!(!text.contains("for i, ok in enumerate(finite)"), "{name}");
        assert!(text.contains("engine_label"), "{name}");
        for needle in needles {
            assert!(text.contains(needle), "{name} missing {needle}");
        }
    }
}

#[test]
fn late_reply_for_the_previous_record_is_refused() {
    let mut doc = Document::new(None);
    import_confirm(&mut doc, "a.npy", &npy_bytes(&sine(16)), json!({}));
    let (old, _) = call(&mut doc, json!({"op": "compute_request"}), &[]);
    import_confirm(&mut doc, "b.npy", &npy_bytes(&sine(32)), json!({}));
    let (new, _) = call(&mut doc, json!({"op": "compute_request"}), &[]);
    assert_eq!(old["request"]["revision"], new["request"]["revision"]);

    let (spec, payload) = arrays_payload(&fake_arrays(4));
    let mut header = json!({
        "schema": "speckit-request/1",
        "id": old["request"]["id"],
        "op": "compute",
        "revision": old["request"]["revision"],
        "destination": "spectrum",
        "kind": "full",
        "ok": true,
        "engine": engine_record(),
        "plan_digest": DIGEST,
        "arrays": spec,
    });
    let late = expect_ok(
        &mut doc,
        json!({"op": "accept_reply", "reply": header}),
        &payload,
    );
    assert_eq!(late["accepted"], false);
    assert_eq!(late["reason"], "unknown");
    header["id"] = new["request"]["id"].clone();
    let current = expect_ok(
        &mut doc,
        json!({"op": "accept_reply", "reply": header}),
        &payload,
    );
    assert_eq!(current["accepted"], true);
}

#[test]
fn an_unchanged_setting_is_not_an_edit() {
    let bytes = npy_bytes(&sine(16));
    let mut doc = Document::new(None);
    import_confirm(&mut doc, "record.npy", &bytes, json!({}));
    compute_accept(&mut doc);
    let before = expect_ok(&mut doc, json!({"op": "state"}), &[])["state"].clone();
    let same = expect_ok(
        &mut doc,
        json!({"op": "set_analysis", "start": before["analysis"]["start"],
            "stop": before["analysis"]["stop"], "settings": before["analysis"]["settings"],
            "uncertainty": before["analysis"]["uncertainty"]}),
        &[],
    );
    assert_eq!(same["state"], before);
    let edited = expect_ok(&mut doc, json!({"op": "set_analysis", "start": 1}), &[]);
    assert_eq!(edited["state"]["result"]["current"], false);
}
