//! `session.json` must keep every float64 and reject unknown fields.

use speckit_format::session::{RateOrigin, Signal, StartTime, is_rfc3339};

fn signal() -> Signal {
    Signal {
        id: "sig-1".into(),
        source_id: "src-1".into(),
        channel: None,
        n_samples: 8000,
        sample_rate_hz: 20.0,
        rate_origin: RateOrigin::User,
        time_column: None,
        sample_interval_s: None,
        start_time: None,
        unit: "V".into(),
        gain: 1.0,
        offset: 0.0,
        repairs: vec![],
        csv_header: None,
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

#[test]
fn absent_time_fields_are_written_as_null() {
    let value = serde_json::to_value(signal()).unwrap();
    assert_eq!(value["time_column"], serde_json::Value::Null);
    assert_eq!(value["sample_interval_s"], serde_json::Value::Null);
    assert_eq!(value["start_time"], serde_json::Value::Null);
}

#[test]
fn start_time_keeps_seconds_and_rfc3339_text() {
    let mut seconds = signal();
    seconds.start_time = Some(StartTime::Seconds { value: 1.7e9 });
    let text = serde_json::to_string(&seconds).unwrap();
    let after: Signal = serde_json::from_str(&text).unwrap();
    assert_eq!(after.start_time, seconds.start_time);

    let mut stamp = signal();
    stamp.start_time = Some(StartTime::Timestamp {
        value: "2026-12-27T17:57:00.123456789-07:00".into(),
    });
    let text = serde_json::to_string(&stamp).unwrap();
    let after: Signal = serde_json::from_str(&text).unwrap();
    assert_eq!(after.start_time, stamp.start_time);
}

#[test]
fn rfc3339_requires_an_offset_and_a_real_calendar_date() {
    assert!(is_rfc3339("2026-12-27T17:57:00Z"));
    assert!(is_rfc3339("2026-12-27t17:57:00z"));
    assert!(is_rfc3339("2026-12-27T17:57:00.5+00:00"));
    assert!(is_rfc3339("2016-12-31T23:59:60Z"));
    assert!(is_rfc3339("2024-02-29T00:00:00-07:00"));
    assert!(!is_rfc3339("2026-12-27T17:57:00"));
    assert!(!is_rfc3339("2026-12-27 17:57:00Z"));
    assert!(!is_rfc3339("2026-02-29T00:00:00Z"));
    assert!(!is_rfc3339("2026-12-27T24:00:00Z"));
    assert!(!is_rfc3339("2026-12-27T17:57:00+0000"));
    assert!(!is_rfc3339("not-a-time"));
}
