//! `session.json` must keep every float64 and reject unknown fields.

use spike_format::session::{RateOrigin, Signal};

fn signal() -> Signal {
    Signal {
        id: "sig-1".into(),
        source_id: "src-1".into(),
        channel: None,
        n_samples: 8000,
        sample_rate_hz: 20.0,
        rate_origin: RateOrigin::User,
        unit: "V".into(),
        gain: 1.0,
        offset: 0.0,
        repairs: vec![],
    }
}

#[test]
fn every_f64_survives_json() {
    // A 64-bit linear congruential sequence covers random bit patterns.
    let mut state = 0x9e37_79b9_7f4a_7c15_u64;
    let mut checked = 0;
    while checked < 100_000 {
        state = state.wrapping_mul(0x5851_f42d_4c95_7f2d).wrapping_add(1);
        let value = f64::from_bits(state);
        if !value.is_finite() {
            continue;
        }
        let mut before = signal();
        before.gain = value;
        let text = serde_json::to_string(&before).unwrap();
        let after: Signal = serde_json::from_str(&text).unwrap();
        assert_eq!(after.gain.to_bits(), value.to_bits(), "{text}");
        checked += 1;
    }
}

#[test]
fn unknown_field_is_an_error() {
    let mut value = serde_json::to_value(signal()).unwrap();
    value["decimated"] = true.into();
    assert!(serde_json::from_value::<Signal>(value).is_err());
}
