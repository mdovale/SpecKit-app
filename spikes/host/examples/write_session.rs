//! Write a small `.speckitsession` archive for the NumPy interop check.
//!
//! Usage: `write_session <output path>`
//!
//! The library itself takes and returns bytes. This example writes the
//! returned bytes to the path given on the command line.

use std::collections::BTreeMap;
use std::env;
use std::fs;

use spike_format::layout::{Axis, FigureLayout, Rect, Scale, Series, Stroke, TextStyle};
use spike_format::session::{
    Analysis, Backend, Engine, Figure, Manifest, RateOrigin, SCHEMA, Selection, Signal, Source,
    SourceFormat, Storage, Uncertainty, UncertaintyKind,
};
use spike_host::session::{Session, write_session};

fn main() {
    let path = env::args()
        .nth(1)
        .expect("usage: write_session <output path>");
    let values = vec![1.0, -0.0, f64::from_bits(0x3ff0_0000_0000_0001), 42.5];
    let source_bytes = b"example-source".to_vec();
    let sha = sha256_hex(&source_bytes);

    let mut versions = BTreeMap::new();
    versions.insert("python".into(), "3.12.0".into());
    versions.insert("numpy".into(), "2.5.5".into());
    versions.insert("scipy".into(), "1.14.0".into());
    versions.insert("speckit".into(), "1.1.0".into());
    versions.insert("numba".into(), "0.60.0".into());

    let mut arrays = BTreeMap::new();
    arrays.insert(
        "asd".into(),
        spike_format::session::CachedArray {
            member: "results/an-1/asd.npy".into(),
            len: values.len() as u64,
            sha256: String::new(),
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
            sha256: sha,
            byte_len: source_bytes.len() as u64,
            storage: Storage::Embedded {
                member: "sources/src-1/record.bin".into(),
            },
        }],
        signals: vec![Signal {
            id: "sig-1".into(),
            source_id: "src-1".into(),
            channel: None,
            n_samples: 4,
            sample_rate_hz: 20.0,
            rate_origin: RateOrigin::User,
            time_column: None,
            sample_interval_s: None,
            start_time: None,
            unit: "V".into(),
            gain: 1.0,
            offset: 0.0,
            repairs: vec![],
        }],
        selections: vec![Selection {
            id: "sel-1".into(),
            name: "all".into(),
            start: 0,
            stop: 4,
        }],
        analyses: vec![Analysis {
            id: "an-1".into(),
            signal_ids: vec!["sig-1".into()],
            selection_id: "sel-1".into(),
            settings: serde_json::Map::new(),
            uncertainty: Uncertainty {
                kind: UncertaintyKind::Analytic,
                sigma: 1,
            },
            plan_digest: "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef".into(),
            engine: Engine {
                backend: Backend::NumpyFallback,
                fallback_reason: Some("Numba was not loaded".into()),
                platform: "example".into(),
                versions,
                speckit_wheel_sha256:
                    "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef".into(),
            },
            arrays,
        }],
        figures: vec![Figure {
            id: "fig-1".into(),
            analysis_id: "an-1".into(),
            layout: empty_layout(),
        }],
    };

    let mut embedded = BTreeMap::new();
    embedded.insert("src-1".into(), source_bytes);
    let mut array_map = BTreeMap::new();
    let mut named = BTreeMap::new();
    named.insert("asd".into(), values);
    array_map.insert("an-1".into(), named);

    let session = Session {
        manifest,
        embedded_sources: embedded,
        arrays: array_map,
    };
    let bytes = write_session(&session).expect("write session");
    fs::write(path, bytes).expect("write output path");
}

fn sha256_hex(bytes: &[u8]) -> String {
    use sha2::{Digest, Sha256};
    let digest = Sha256::digest(bytes);
    digest.iter().map(|b| format!("{b:02x}")).collect()
}

fn empty_layout() -> FigureLayout {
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
            scale: Scale::Log,
            min: 1.0,
            max: 10.0,
            title: "f".into(),
            title_style: style.clone(),
            tick_style: style.clone(),
        },
        y: Axis {
            scale: Scale::Log,
            min: 1e-6,
            max: 1.0,
            title: "ASD".into(),
            title_style: style.clone(),
            tick_style: style,
        },
        frame_width_pt: 1.0,
        grid: None,
        series: vec![Series {
            label: "asd".into(),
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
