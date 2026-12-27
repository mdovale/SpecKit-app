//! Session archives, replay pins and corrupted files.

use std::collections::BTreeMap;

use spike_format::layout::*;
use spike_format::session::*;
use zip::CompressionMethod;

use super::import::{f8_payload, npy_v1, zip_members};
use crate::hash::sha256_hex;
use crate::import::*;
use crate::npy::{self, write_f64_le};
use crate::session::*;
use crate::wav::write_pcm16_mono;

fn session_limits() -> SessionLimits {
    SessionLimits::new(16 * 1024 * 1024, 32 * 1024 * 1024)
}

fn layout() -> FigureLayout {
    let style = TextStyle {
        font_id: "body".into(),
        size_pt: 10.0,
        color: [0, 0, 0, 255],
    };
    FigureLayout {
        renderer_version: "spike-0".into(),
        width_pt: 400.0,
        height_pt: 300.0,
        background: [255, 255, 255, 255],
        fonts: vec![],
        plot: Rect {
            x: 40.0,
            y: 20.0,
            width: 340.0,
            height: 240.0,
        },
        x: Axis {
            scale: Scale::Linear,
            min: 0.0,
            max: 1.0,
            title: "f".into(),
            title_style: style.clone(),
            tick_style: style.clone(),
        },
        y: Axis {
            scale: Scale::Linear,
            min: 0.0,
            max: 1.0,
            title: "y".into(),
            title_style: style.clone(),
            tick_style: style,
        },
        frame_width_pt: 1.0,
        grid: None,
        series: vec![Series {
            label: "y".into(),
            x: "f".into(),
            y: "asd".into(),
            line: Stroke {
                color: [0, 0, 0, 255],
                width_pt: 1.0,
                dash_pt: vec![],
            },
            band: None,
            mark: None,
        }],
        legend: None,
        texts: vec![],
    }
}

fn engine() -> Engine {
    let mut versions = BTreeMap::new();
    versions.insert("python".into(), "3.12.0".into());
    versions.insert("numpy".into(), "2.5.5".into());
    versions.insert("speckit".into(), "1.1.0".into());
    Engine {
        backend: Backend::NumpyFallback,
        fallback_reason: Some("Numba was not loaded".into()),
        platform: "test".into(),
        versions,
        speckit_wheel_sha256: "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef"
            .into(),
    }
}

fn sample_session() -> Session {
    let source_bytes = b"abc".to_vec();
    let values = vec![1.0, 2.0, 3.0];
    let npy = write_f64_le(&values);
    let mut arrays_meta = BTreeMap::new();
    arrays_meta.insert(
        "asd".into(),
        CachedArray {
            member: "results/an-1/asd.npy".into(),
            len: 3,
            sha256: sha256_hex(&npy),
        },
    );
    let manifest = Manifest {
        schema: SCHEMA.into(),
        session_id: "sess-1".into(),
        revision: 1,
        sources: vec![Source {
            id: "src-1".into(),
            original_name: "record.bin".into(),
            format: SourceFormat::Npy,
            sha256: sha256_hex(&source_bytes),
            byte_len: source_bytes.len() as u64,
            storage: Storage::Embedded {
                member: "sources/src-1/record.bin".into(),
            },
        }],
        signals: vec![Signal {
            id: "sig-1".into(),
            source_id: "src-1".into(),
            channel: None,
            n_samples: 3,
            sample_rate_hz: 20.0,
            rate_origin: RateOrigin::User,
            unit: "V".into(),
            gain: 1.0,
            offset: 0.0,
            repairs: vec![],
        }],
        selections: vec![Selection {
            id: "sel-1".into(),
            name: "all".into(),
            start: 0,
            stop: 3,
        }],
        analyses: vec![Analysis {
            id: "an-1".into(),
            signal_ids: vec!["sig-1".into()],
            selection_id: "sel-1".into(),
            settings: serde_json::Map::new(),
            uncertainty: Uncertainty {
                kind: UncertaintyKind::Analytic,
                sigma: 2,
            },
            plan_digest: "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef".into(),
            engine: engine(),
            arrays: arrays_meta,
        }],
        figures: vec![Figure {
            id: "fig-1".into(),
            analysis_id: "an-1".into(),
            layout: layout(),
        }],
    };
    let mut embedded = BTreeMap::new();
    embedded.insert("src-1".into(), source_bytes);
    let mut arrays = BTreeMap::new();
    let mut named = BTreeMap::new();
    named.insert("asd".into(), values);
    arrays.insert("an-1".into(), named);
    Session {
        manifest,
        embedded_sources: embedded,
        arrays,
    }
}

#[test]
fn session_write_is_deterministic_and_roundtrips() {
    let session = sample_session();
    let a = write_session(&session).unwrap();
    let b = write_session(&session).unwrap();
    assert_eq!(a, b);
    let loaded = read_session(&a, &session_limits()).unwrap();
    assert_eq!(loaded.manifest.schema, SCHEMA);
    assert_eq!(loaded.arrays["an-1"]["asd"], vec![1.0, 2.0, 3.0]);
    assert_eq!(loaded.embedded_sources["src-1"], b"abc");
    let header = npy::parse_header(&write_f64_le(&loaded.arrays["an-1"]["asd"])).unwrap();
    assert_eq!(header.dtype.descr, "<f8");
}

#[test]
fn session_rejects_unknown_schema_and_unknown_fields() {
    let mut session = sample_session();
    session.manifest.schema = "speckit-session/1".into();
    let err = write_session(&session).unwrap_err();
    assert!(matches!(err, SessionError::UnsupportedSchema { .. }));

    let bytes = write_session(&sample_session()).unwrap();
    let loaded = read_session(&bytes, &session_limits()).unwrap();
    let mut value = serde_json::to_value(&loaded.manifest).unwrap();
    value["extra"] = true.into();
    // Rebuild a ZIP with the bad JSON.
    let json = serde_json::to_vec(&value).unwrap();
    let npy = write_f64_le(&[1.0, 2.0, 3.0]);
    let archive = zip_members(&[
        ("session.json", &json, CompressionMethod::Deflated),
        (
            "sources/src-1/record.bin",
            b"abc",
            CompressionMethod::Deflated,
        ),
        ("results/an-1/asd.npy", &npy, CompressionMethod::Deflated),
    ]);
    let err = read_session(&archive, &session_limits()).unwrap_err();
    assert!(
        matches!(
            err,
            SessionError::UnknownField { .. } | SessionError::Malformed { .. }
        ),
        "{err:?}"
    );
}

#[test]
fn session_rejects_unsafe_paths_and_truncated_zip() {
    let err = read_session(b"PK\x03\x04truncated", &session_limits()).unwrap_err();
    assert!(matches!(
        err,
        SessionError::Truncated { .. } | SessionError::Malformed { .. } | SessionError::Import(_)
    ));

    let json = serde_json::to_vec(&sample_session().manifest).unwrap();
    let archive = zip_members(&[
        ("session.json", &json, CompressionMethod::Stored),
        ("../escape", b"x", CompressionMethod::Stored),
    ]);
    let err = read_session(&archive, &session_limits()).unwrap_err();
    assert!(matches!(err, SessionError::UnsafePath { .. }), "{err:?}");
}

#[test]
fn session_checks_ids_selection_and_sigma() {
    let mut session = sample_session();
    session.manifest.signals[0].source_id = "missing".into();
    let err = write_session(&session).unwrap_err();
    assert!(matches!(err, SessionError::MissingId { .. }));

    let mut session = sample_session();
    session.manifest.selections[0].stop = 4;
    let err = write_session(&session).unwrap_err();
    assert!(matches!(err, SessionError::BadSelection { .. }));

    let mut session = sample_session();
    session.manifest.analyses[0].uncertainty.sigma = 4;
    let err = write_session(&session).unwrap_err();
    assert!(matches!(err, SessionError::BadSigma { .. }));
}

#[test]
fn session_checksum_and_same_length_changed_sample() {
    let session = sample_session();
    let bytes = write_session(&session).unwrap();
    let _loaded = read_session(&bytes, &session_limits()).unwrap();
    let source = b"abd";
    assert_eq!(source.len(), 3);
    let status = verify_linked(
        &Source {
            id: "src-1".into(),
            original_name: "record.bin".into(),
            format: SourceFormat::Npy,
            sha256: sha256_hex(b"abc"),
            byte_len: 3,
            storage: Storage::Linked {
                path_hint: "record.bin".into(),
            },
        },
        Some(source),
    );
    assert!(matches!(status, LinkedStatus::WrongChecksum { .. }));

    let missing = verify_linked(
        &Source {
            id: "src-1".into(),
            original_name: "record.bin".into(),
            format: SourceFormat::Npy,
            sha256: sha256_hex(b"abc"),
            byte_len: 3,
            storage: Storage::Linked {
                path_hint: "record.bin".into(),
            },
        },
        None,
    );
    assert_eq!(missing, LinkedStatus::Missing);

    let wrong_len = verify_linked(
        &Source {
            id: "src-1".into(),
            original_name: "record.bin".into(),
            format: SourceFormat::Npy,
            sha256: sha256_hex(b"abc"),
            byte_len: 3,
            storage: Storage::Linked {
                path_hint: "record.bin".into(),
            },
        },
        Some(b"abcd"),
    );
    assert!(matches!(wrong_len, LinkedStatus::WrongLength { .. }));

    // Same-length source with one changed byte, stored so the payload is visible.
    let session = sample_session();
    let json = {
        let written = write_session(&session).unwrap();
        let loaded = read_session(&written, &session_limits()).unwrap();
        serde_json::to_vec(&loaded.manifest).unwrap()
    };
    let npy = write_f64_le(&[1.0, 2.0, 3.0]);
    let archive = zip_members(&[
        ("session.json", &json, CompressionMethod::Stored),
        (
            "sources/src-1/record.bin",
            b"abd",
            CompressionMethod::Stored,
        ),
        ("results/an-1/asd.npy", &npy, CompressionMethod::Stored),
    ]);
    let err = read_session(&archive, &session_limits()).unwrap_err();
    assert!(
        matches!(err, SessionError::ChecksumMismatch { .. }),
        "{err:?}"
    );
}

#[test]
fn wrong_digest_string_is_rejected() {
    let mut session = sample_session();
    session.manifest.sources[0].sha256 = "not-a-digest".into();
    let err = write_session(&session).unwrap_err();
    assert!(matches!(
        err,
        SessionError::ChecksumMismatch { .. } | SessionError::Malformed { .. }
    ));
}

#[test]
fn version_mismatch_is_listed() {
    let saved = engine();
    let mut current = engine();
    current.versions.insert("numpy".into(), "2.0.0".into());
    current.speckit_wheel_sha256 =
        "ffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffff".into();
    let comparison = compare_pins(&saved, &current);
    assert!(
        comparison
            .mismatches
            .iter()
            .any(|m| m.field == "versions.numpy")
    );
    assert!(
        comparison
            .mismatches
            .iter()
            .any(|m| m.field == "speckit_wheel_sha256")
    );
}

#[test]
fn saved_result_is_not_overwritten() {
    let mut session = sample_session();
    let mut arrays = BTreeMap::new();
    arrays.insert("asd".into(), vec![9.0, 9.0, 9.0]);
    let err = save_result(&mut session, "an-1", arrays).unwrap_err();
    assert!(matches!(err, SessionError::ResultAlreadySaved { .. }));
    assert_eq!(session.arrays["an-1"]["asd"], vec![1.0, 2.0, 3.0]);
}

#[test]
fn session_roundtrip_embedded_source_larger_than_array_limit() {
    let mut session = sample_session();
    let source = vec![9_u8; 20_000];
    session.manifest.sources[0].byte_len = source.len() as u64;
    session.manifest.sources[0].sha256 = sha256_hex(&source);
    session.embedded_sources.insert("src-1".into(), source);
    let bytes = write_session(&session).unwrap();
    // The old reader used max_decoded_values*8 + 1 MiB as the member cap.
    // 20,000 source bytes already exceed a 1,000-value array limit of 8,000
    // bytes, and a CSV with 8,388,608 values is larger than 8 bytes each.
    let tight = SessionLimits::new(64 * 1024, 128 * 1024);
    let loaded = read_session(&bytes, &tight).expect("embedded source larger than the array limit");
    assert_eq!(loaded.embedded_sources["src-1"].len(), 20_000);
}

#[test]
fn plan_digest_must_be_lowercase_sha256() {
    let mut session = sample_session();
    session.manifest.analyses[0].plan_digest = "from-speckit".into();
    let err = write_session(&session).unwrap_err();
    assert!(
        matches!(err, SessionError::Malformed { .. }),
        "plan_digest 'from-speckit' must be rejected, got {err:?}"
    );
}

#[test]
fn compare_pins_ignores_numba_when_either_engine_did_not_run_numba() {
    let mut saved = engine();
    saved.backend = Backend::SerialNumba;
    saved.fallback_reason = None;
    saved.versions.insert("numba".into(), "0.60.0".into());
    let mut current = engine();
    current.backend = Backend::NumpyFallback;
    current.versions.remove("numba");
    let comparison = compare_pins(&saved, &current);
    assert!(
        !comparison
            .mismatches
            .iter()
            .any(|m| m.field == "versions.numba"),
        "Numba version must not mismatch when one engine did not run Numba: {:?}",
        comparison.mismatches
    );
    assert_eq!(
        comparison.backend_change,
        Some((Backend::SerialNumba, Backend::NumpyFallback))
    );
}

#[test]
fn wrong_digest_string_is_rejected_checks_source_sha256_not_plan_digest() {
    let mut session = sample_session();
    assert_eq!(
        session.manifest.analyses[0].plan_digest,
        "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef"
    );
    session.manifest.sources[0].sha256 = "not-a-digest".into();
    let err = write_session(&session).unwrap_err();
    assert!(matches!(
        err,
        SessionError::ChecksumMismatch { .. } | SessionError::Malformed { .. }
    ));
}

fn lcg(state: &mut u64) -> u64 {
    *state = state.wrapping_mul(6364136223846793005).wrapping_add(1);
    *state
}

fn mutate_and_probe(label: &str, valid: &[u8], format: SourceFormat, session: bool) {
    let limits = Limits::new(4_096);
    let session_limits = SessionLimits::new(64 * 1024, 128 * 1024);
    let options = DecodeOptions {
        sample_rate_hz: Some(20.0),
        time_column: None,
        csv_header: CsvHeader::Detect,
    };
    let mut state = 0x9e37_79b9_7f4a_7c15;
    for _ in 0..800 {
        let mut bytes = valid.to_vec();
        if bytes.is_empty() {
            break;
        }
        let pos = (lcg(&mut state) as usize) % bytes.len();
        if lcg(&mut state) & 1 == 0 {
            bytes[pos] ^= 1 << ((lcg(&mut state) % 8) as u8);
        } else {
            bytes.truncate(pos);
        }
        if session {
            let _ = read_session(&bytes, &session_limits);
        } else {
            if let Ok(inspection) = inspect(&bytes, format, &limits, &options) {
                assert!(
                    inspection.decoded_value_count <= limits.max_decoded_values,
                    "{label} inspect exceeded the value cap"
                );
                assert!(
                    inspection.channels.len() as u64 <= limits.max_decoded_values,
                    "{label} inspect exceeded the channel cap"
                );
            }
            let _ = decode_channel(&bytes, format, None, &limits, &options);
            if format == SourceFormat::Npz
                || format == SourceFormat::Csv
                || format == SourceFormat::Wav
            {
                let _ = decode_channel(&bytes, format, Some("0"), &limits, &options);
            }
        }
    }
}

#[test]
fn mutated_files_never_panic_or_exceed_limits() {
    let npy = npy_v1("<f8", false, "(3,)", &f8_payload(&[1.0, 2.0, 3.0]));
    mutate_and_probe("npy", &npy, SourceFormat::Npy, false);

    let npz = zip_members(&[("x.npy", &npy, CompressionMethod::Deflated)]);
    mutate_and_probe("npz", &npz, SourceFormat::Npz, false);

    mutate_and_probe("csv", b"1.0,2.0\n3.0,4.0\n", SourceFormat::Csv, false);
    mutate_and_probe("tsv", b"1.0\t2.0\n3.0\t4.0\n", SourceFormat::Tsv, false);

    let wav = write_pcm16_mono(16_000, &[0, 1, -1, 2]);
    mutate_and_probe("wav", &wav, SourceFormat::Wav, false);

    let session = write_session(&sample_session()).unwrap();
    mutate_and_probe("session", &session, SourceFormat::Npy, true);
}
