//! Decoders, limits and findings.

use std::io::{Cursor, Write};

use speckit_format::session::{RateOrigin, SourceFormat};
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipWriter};

use crate::hash::sha256_hex;
use crate::import::*;
use crate::wav::write_pcm16_mono;

fn limits() -> Limits {
    Limits::new(8_388_608)
}

fn user_rate() -> DecodeOptions {
    DecodeOptions {
        sample_rate_hz: Some(20.0),
        sample_interval_s: None,
        time_column: None,
        csv_header: CsvHeader::Detect,
    }
}

pub(super) fn npy_v1(descr: &str, fortran: bool, shape: &str, payload: &[u8]) -> Vec<u8> {
    let dict = format!(
        "{{'descr': '{descr}', 'fortran_order': {}, 'shape': {shape}, }}",
        if fortran { "True" } else { "False" }
    );
    let prefix = 10_usize;
    let mut header = dict.into_bytes();
    let unpadded = header.len() + 1;
    let pad = (64 - ((prefix + unpadded) % 64)) % 64;
    header.extend(std::iter::repeat_n(b' ', pad));
    header.push(b'\n');
    let mut out = Vec::new();
    out.extend_from_slice(b"\x93NUMPY");
    out.push(1);
    out.push(0);
    out.extend_from_slice(&(header.len() as u16).to_le_bytes());
    out.extend_from_slice(&header);
    out.extend_from_slice(payload);
    out
}

fn npy_header_only(shape: &str) -> Vec<u8> {
    npy_v1("<f8", false, shape, &[])
}

pub(super) fn f8_payload(values: &[f64]) -> Vec<u8> {
    let mut out = Vec::new();
    for value in values {
        out.extend_from_slice(&value.to_le_bytes());
    }
    out
}

pub(super) fn zip_members(members: &[(&str, &[u8], CompressionMethod)]) -> Vec<u8> {
    let mut cursor = Cursor::new(Vec::new());
    {
        let mut zip = ZipWriter::new(&mut cursor);
        for (name, data, method) in members {
            let options = SimpleFileOptions::default().compression_method(*method);
            zip.start_file(*name, options).unwrap();
            zip.write_all(data).unwrap();
        }
        zip.finish().unwrap();
    }
    cursor.into_inner()
}

fn patch_declared_uncompressed(archive: &mut [u8], new_size: u32) {
    // Local header uncompressed size sits at offset 22. Central directory
    // uncompressed size sits 24 bytes into each CD entry. Patch every
    // occurrence of the original size that belongs to those fields by
    // rewriting both local and central records from the end-of-directory.
    let eocd = archive
        .windows(4)
        .rposition(|w| w == [0x50, 0x4b, 0x05, 0x06])
        .expect("EOCD");
    let cd_offset = u32::from_le_bytes(archive[eocd + 16..eocd + 20].try_into().unwrap()) as usize;
    let mut offset = 0;
    while offset + 30 <= cd_offset {
        if archive[offset..offset + 4] != [0x50, 0x4b, 0x03, 0x04] {
            break;
        }
        archive[offset + 22..offset + 26].copy_from_slice(&new_size.to_le_bytes());
        let name_len =
            u16::from_le_bytes(archive[offset + 26..offset + 28].try_into().unwrap()) as usize;
        let extra_len =
            u16::from_le_bytes(archive[offset + 28..offset + 30].try_into().unwrap()) as usize;
        let compressed =
            u32::from_le_bytes(archive[offset + 18..offset + 22].try_into().unwrap()) as usize;
        offset += 30 + name_len + extra_len + compressed;
    }
    let mut cd = cd_offset;
    while cd + 46 <= eocd {
        if archive[cd..cd + 4] != [0x50, 0x4b, 0x01, 0x02] {
            break;
        }
        archive[cd + 24..cd + 28].copy_from_slice(&new_size.to_le_bytes());
        let name_len = u16::from_le_bytes(archive[cd + 28..cd + 30].try_into().unwrap()) as usize;
        let extra_len = u16::from_le_bytes(archive[cd + 30..cd + 32].try_into().unwrap()) as usize;
        let comment_len =
            u16::from_le_bytes(archive[cd + 32..cd + 34].try_into().unwrap()) as usize;
        cd += 46 + name_len + extra_len + comment_len;
    }
}

#[test]
fn npy_f8_roundtrip_and_sha256() {
    let values = [1.0, -2.5, 3.25];
    let bytes = npy_v1("<f8", false, "(3,)", &f8_payload(&values));
    let inspection = inspect(&bytes, SourceFormat::Npy, &limits(), &user_rate()).unwrap();
    assert_eq!(inspection.decoded_value_count, 3);
    assert_eq!(inspection.sha256, sha256_hex(&bytes));
    assert_eq!(inspection.channels[0].len, 3);
    let decoded = decode_channel(&bytes, SourceFormat::Npy, None, &limits(), &user_rate()).unwrap();
    assert_eq!(decoded, values);
}

#[test]
fn npy_big_endian_f4_and_fortran_2d() {
    let mut payload = Vec::new();
    // Fortran order, shape (2, 2): column 0 then column 1.
    for value in [1.0_f32, 3.0, 2.0, 4.0] {
        payload.extend_from_slice(&value.to_be_bytes());
    }
    let bytes = npy_v1(">f4", true, "(2, 2)", &payload);
    let inspection = inspect(&bytes, SourceFormat::Npy, &limits(), &user_rate()).unwrap();
    assert_eq!(inspection.channels.len(), 2);
    assert_eq!(inspection.decoded_value_count, 4);
    let col0 = decode_channel(
        &bytes,
        SourceFormat::Npy,
        Some("0"),
        &limits(),
        &user_rate(),
    )
    .unwrap();
    let col1 = decode_channel(
        &bytes,
        SourceFormat::Npy,
        Some("1"),
        &limits(),
        &user_rate(),
    )
    .unwrap();
    assert_eq!(col0, vec![1.0, 3.0]);
    assert_eq!(col1, vec![2.0, 4.0]);
}

#[test]
fn npy_v2_and_v3_headers() {
    let payload = f8_payload(&[9.0]);
    for major in [2_u8, 3] {
        let dict = "{'descr': '<f8', 'fortran_order': False, 'shape': (1,), }";
        let mut header = dict.as_bytes().to_vec();
        header.push(b'\n');
        let mut bytes = Vec::new();
        bytes.extend_from_slice(b"\x93NUMPY");
        bytes.push(major);
        bytes.push(0);
        bytes.extend_from_slice(&(header.len() as u32).to_le_bytes());
        bytes.extend_from_slice(&header);
        bytes.extend_from_slice(&payload);
        let decoded =
            decode_channel(&bytes, SourceFormat::Npy, None, &limits(), &user_rate()).unwrap();
        assert_eq!(decoded, vec![9.0]);
    }
}

#[test]
fn npy_integer_types_and_c_order() {
    let mut payload = Vec::new();
    payload.extend_from_slice(&1_i16.to_le_bytes());
    payload.extend_from_slice(&2_i16.to_le_bytes());
    payload.extend_from_slice(&3_i16.to_le_bytes());
    payload.extend_from_slice(&4_i16.to_le_bytes());
    let bytes = npy_v1("<i2", false, "(2, 2)", &payload);
    let col1 = decode_channel(
        &bytes,
        SourceFormat::Npy,
        Some("1"),
        &limits(),
        &user_rate(),
    )
    .unwrap();
    assert_eq!(col1, vec![2.0, 4.0]);
}

#[test]
fn npy_rejects_object_complex_and_inexact_integer() {
    let object = npy_v1("|O", false, "(1,)", &[0]);
    let err = inspect(&object, SourceFormat::Npy, &limits(), &user_rate()).unwrap_err();
    assert!(matches!(err, ImportError::Unsupported { .. }));

    let complex = npy_v1("<c16", false, "(1,)", &[0; 16]);
    let err = inspect(&complex, SourceFormat::Npy, &limits(), &user_rate()).unwrap_err();
    assert!(matches!(err, ImportError::Unsupported { .. }));

    let big = 9_007_199_254_740_993_u64; // 2^53 + 1
    let bytes = npy_v1("<u8", false, "(1,)", &big.to_le_bytes());
    let err = inspect(&bytes, SourceFormat::Npy, &limits(), &user_rate()).unwrap_err();
    assert!(matches!(err, ImportError::InexactInteger { .. }));
}

#[test]
fn npy_reports_nan_inf_and_clipping() {
    let values = [0.0, 1.0, 1.0, f64::NAN, f64::INFINITY];
    let bytes = npy_v1("<f8", false, "(5,)", &f8_payload(&values));
    let inspection = inspect(&bytes, SourceFormat::Npy, &limits(), &user_rate()).unwrap();
    assert!(inspection.findings.iter().any(|f| matches!(
        f,
        Finding::NaN {
            count: 1,
            first_index: 3,
            ..
        }
    )));
    assert!(inspection.findings.iter().any(|f| matches!(
        f,
        Finding::Infinity {
            count: 1,
            first_index: 4,
            ..
        }
    )));
    assert!(inspection.findings.iter().any(|f| matches!(
        f,
        Finding::Clipping {
            longest_run: 2,
            first_index: 1,
            run_count: 1,
            ..
        }
    )));
}

#[test]
fn cap_exactly_8388608_accepted_and_8388609_refused_from_header() {
    let allowed = npy_header_only("(8388608,)");
    let err = inspect(&allowed, SourceFormat::Npy, &limits(), &user_rate()).unwrap_err();
    assert!(
        !matches!(err, ImportError::OverLimit { .. }),
        "8,388,608 must pass the cap check, got {err:?}"
    );
    assert!(matches!(err, ImportError::Truncated { .. }));

    let refused = npy_header_only("(8388609,)");
    let err = inspect(&refused, SourceFormat::Npy, &limits(), &user_rate()).unwrap_err();
    assert_eq!(
        err,
        ImportError::OverLimit {
            requested: 8_388_609,
            allowed: 8_388_608
        }
    );
}

#[test]
fn missing_sample_rate_names_what_is_needed() {
    let bytes = npy_v1("<f8", false, "(1,)", &f8_payload(&[1.0]));
    let err = inspect(
        &bytes,
        SourceFormat::Npy,
        &limits(),
        &DecodeOptions::default(),
    )
    .unwrap_err();
    match err {
        ImportError::MissingSampleRate { needed } => {
            assert!(needed.contains(".npy"), "{needed}");
        }
        other => panic!("{other:?}"),
    }
}

#[test]
fn hdf5_is_explicitly_unsupported() {
    let err = inspect(b"not-hdf5", SourceFormat::Hdf5, &limits(), &user_rate()).unwrap_err();
    match err {
        ImportError::Unsupported { reason } => assert!(reason.contains("HDF5")),
        other => panic!("{other:?}"),
    }
}

#[test]
fn npz_stored_and_deflated() {
    let a = npy_v1("<f8", false, "(2,)", &f8_payload(&[1.0, 2.0]));
    let b = npy_v1("<f8", false, "(2,)", &f8_payload(&[3.0, 4.0]));
    let stored = zip_members(&[
        ("x.npy", &a, CompressionMethod::Stored),
        ("y.npy", &b, CompressionMethod::Stored),
    ]);
    let inspection = inspect(&stored, SourceFormat::Npz, &limits(), &user_rate()).unwrap();
    assert_eq!(inspection.decoded_value_count, 4);
    let y = decode_channel(
        &stored,
        SourceFormat::Npz,
        Some("y"),
        &limits(),
        &user_rate(),
    )
    .unwrap();
    assert_eq!(y, vec![3.0, 4.0]);

    let deflated = zip_members(&[("x.npy", &a, CompressionMethod::Deflated)]);
    let x = decode_channel(&deflated, SourceFormat::Npz, None, &limits(), &user_rate()).unwrap();
    assert_eq!(x, vec![1.0, 2.0]);
}

fn decode_every_reported_npz_name(archive: &[u8]) -> Inspection {
    let inspection = inspect(archive, SourceFormat::Npz, &limits(), &user_rate()).unwrap();
    for channel in &inspection.channels {
        let name = channel.name.as_deref();
        let decoded = decode_channel(archive, SourceFormat::Npz, name, &limits(), &user_rate())
            .unwrap_or_else(|err| panic!("channel {name:?} must decode: {err}"));
        assert_eq!(decoded.len() as u64, channel.len, "channel {name:?}");
    }
    inspection
}

#[test]
fn npz_nested_names_decode_every_reported_channel() {
    let nested = npy_v1("<f8", false, "(2,)", &f8_payload(&[1.0, 2.0]));
    let grid = npy_v1("<f8", false, "(2, 2)", &f8_payload(&[1.0, 2.0, 3.0, 4.0]));
    let archive = zip_members(&[
        ("dir/x.npy", &nested, CompressionMethod::Stored),
        ("dir/grid.npy", &grid, CompressionMethod::Deflated),
    ]);
    let inspection = decode_every_reported_npz_name(&archive);
    let names: Vec<_> = inspection
        .channels
        .iter()
        .map(|channel| channel.name.clone())
        .collect();
    assert_eq!(
        names,
        vec![
            Some("dir/x".into()),
            Some("dir/grid/0".into()),
            Some("dir/grid/1".into()),
        ]
    );
    let x = decode_channel(
        &archive,
        SourceFormat::Npz,
        Some("dir/x"),
        &limits(),
        &user_rate(),
    )
    .unwrap();
    assert_eq!(x, vec![1.0, 2.0]);
    let col0 = decode_channel(
        &archive,
        SourceFormat::Npz,
        Some("dir/grid/0"),
        &limits(),
        &user_rate(),
    )
    .unwrap();
    assert_eq!(col0, vec![1.0, 3.0]);
}

#[test]
fn npz_refuses_a_channel_name_listed_twice() {
    let grid = npy_v1("<f8", false, "(2, 2)", &f8_payload(&[1.0, 2.0, 3.0, 4.0]));
    let nested = npy_v1("<f8", false, "(2,)", &f8_payload(&[9.0, 8.0]));
    let archive = zip_members(&[
        ("a.npy", &grid, CompressionMethod::Stored),
        ("a/0.npy", &nested, CompressionMethod::Stored),
    ]);
    let err = inspect(&archive, SourceFormat::Npz, &limits(), &user_rate()).unwrap_err();
    match err {
        ImportError::Malformed { reason } => {
            assert!(
                reason.contains("a/0") && (reason.contains("twice") || reason.contains("listed")),
                "ambiguous npz must name the repeated channel, got {reason}"
            );
        }
        other => panic!("{other:?}"),
    }
    let decode_err = decode_channel(
        &archive,
        SourceFormat::Npz,
        Some("a/0"),
        &limits(),
        &user_rate(),
    )
    .unwrap_err();
    assert!(
        matches!(decode_err, ImportError::Malformed { .. }),
        "{decode_err:?}"
    );
}

#[test]
fn zip_member_inflating_past_declared_size_is_rejected() {
    let payload = npy_v1("<f8", false, "(8,)", &f8_payload(&[1.0; 8]));
    let mut archive = zip_members(&[("blob.npy", &payload, CompressionMethod::Deflated)]);
    patch_declared_uncompressed(&mut archive, 10);
    let err = inspect(&archive, SourceFormat::Npz, &limits(), &user_rate()).unwrap_err();
    assert!(
        matches!(err, ImportError::InflatedPastDeclared { .. }),
        "{err:?}"
    );
}

#[test]
fn csv_header_time_column_and_exact_parse() {
    let text = "t,x\n0.0,1.5\n0.05,2.5\n0.10,3.5\n";
    let options = DecodeOptions {
        sample_rate_hz: None,
        sample_interval_s: None,
        time_column: Some("t".into()),
        csv_header: CsvHeader::Present,
    };
    let inspection = inspect(text.as_bytes(), SourceFormat::Csv, &limits(), &options).unwrap();
    assert_eq!(inspection.decoded_value_count, 6);
    assert_eq!(inspection.rate_origin, RateOrigin::Timestamps);
    assert!((inspection.sample_rate_hz - 20.0).abs() < 1e-12);
    let x = decode_channel(
        text.as_bytes(),
        SourceFormat::Csv,
        Some("x"),
        &limits(),
        &options,
    )
    .unwrap();
    assert_eq!(x, vec![1.5, 2.5, 3.5]);
}

#[test]
fn csv_reports_gaps_and_nonuniform_timestamps() {
    let text = "t,x\n0.0,1\n1.0,2\n2.0,3\n5.0,4\n6.5,5\n";
    let options = DecodeOptions {
        sample_rate_hz: Some(1.0),
        sample_interval_s: None,
        time_column: Some("t".into()),
        csv_header: CsvHeader::Present,
    };
    let inspection = inspect(text.as_bytes(), SourceFormat::Csv, &limits(), &options).unwrap();
    assert!(
        inspection
            .findings
            .iter()
            .any(|f| matches!(f, Finding::Gaps { .. }))
    );
    assert!(
        inspection
            .findings
            .iter()
            .any(|f| matches!(f, Finding::NonUniformTimestamps { .. }))
    );
}

#[test]
fn csv_rejects_inexact_integer() {
    let text = "9007199254740993\n";
    let options = DecodeOptions {
        sample_rate_hz: Some(1.0),
        sample_interval_s: None,
        time_column: None,
        csv_header: CsvHeader::Absent,
    };
    let err = inspect(text.as_bytes(), SourceFormat::Csv, &limits(), &options).unwrap_err();
    assert!(matches!(err, ImportError::InexactInteger { .. }));
}

#[test]
fn tsv_without_header() {
    let text = "1.0\t2.0\n3.0\t4.0\n";
    let options = DecodeOptions {
        sample_rate_hz: Some(8.0),
        sample_interval_s: None,
        time_column: None,
        csv_header: CsvHeader::Absent,
    };
    let inspection = inspect(text.as_bytes(), SourceFormat::Tsv, &limits(), &options).unwrap();
    assert_eq!(inspection.channels.len(), 2);
    assert_eq!(inspection.decoded_value_count, 4);
}

fn write_wav(sample_rate: u32, format: u16, bits: u16, payload: &[u8]) -> Vec<u8> {
    let block_align = bits / 8;
    let mut out = Vec::new();
    out.extend_from_slice(b"RIFF");
    let riff_size = 36 + payload.len() as u32;
    out.extend_from_slice(&riff_size.to_le_bytes());
    out.extend_from_slice(b"WAVE");
    out.extend_from_slice(b"fmt ");
    out.extend_from_slice(&16_u32.to_le_bytes());
    out.extend_from_slice(&format.to_le_bytes());
    out.extend_from_slice(&1_u16.to_le_bytes());
    out.extend_from_slice(&sample_rate.to_le_bytes());
    let byte_rate = sample_rate * u32::from(block_align);
    out.extend_from_slice(&byte_rate.to_le_bytes());
    out.extend_from_slice(&block_align.to_le_bytes());
    out.extend_from_slice(&bits.to_le_bytes());
    out.extend_from_slice(b"data");
    out.extend_from_slice(&(payload.len() as u32).to_le_bytes());
    out.extend_from_slice(payload);
    out
}

#[test]
fn wav_pcm24_pcm32_and_float_keep_stored_values() {
    let mut pcm24 = Vec::new();
    pcm24.extend_from_slice(&[0x00, 0x00, 0x80]); // -8388608
    pcm24.extend_from_slice(&[0xff, 0xff, 0x7f]); // 8388607
    let bytes = write_wav(8_000, 1, 24, &pcm24);
    let decoded = decode_channel(
        &bytes,
        SourceFormat::Wav,
        None,
        &limits(),
        &DecodeOptions::default(),
    )
    .unwrap();
    assert_eq!(decoded, vec![-8_388_608.0, 8_388_607.0]);

    let mut pcm32 = Vec::new();
    pcm32.extend_from_slice(&(-2_147_483_648_i32).to_le_bytes());
    pcm32.extend_from_slice(&2_147_483_647_i32.to_le_bytes());
    let bytes = write_wav(8_000, 1, 32, &pcm32);
    let decoded = decode_channel(
        &bytes,
        SourceFormat::Wav,
        None,
        &limits(),
        &DecodeOptions::default(),
    )
    .unwrap();
    assert_eq!(decoded, vec![-2_147_483_648.0, 2_147_483_647.0]);

    let mut f32s = Vec::new();
    f32s.extend_from_slice(&0.5_f32.to_le_bytes());
    f32s.extend_from_slice(&(-1.25_f32).to_le_bytes());
    let bytes = write_wav(8_000, 3, 32, &f32s);
    let decoded = decode_channel(
        &bytes,
        SourceFormat::Wav,
        None,
        &limits(),
        &DecodeOptions::default(),
    )
    .unwrap();
    assert_eq!(decoded, vec![0.5, -1.25]);

    let mut f64s = Vec::new();
    f64s.extend_from_slice(&1.0_f64.to_le_bytes());
    f64s.extend_from_slice(&(-0.0_f64).to_le_bytes());
    let bytes = write_wav(8_000, 3, 64, &f64s);
    let decoded = decode_channel(
        &bytes,
        SourceFormat::Wav,
        None,
        &limits(),
        &DecodeOptions::default(),
    )
    .unwrap();
    assert_eq!(decoded[0].to_bits(), 1.0_f64.to_bits());
    assert_eq!(decoded[1].to_bits(), (-0.0_f64).to_bits());
}

#[test]
fn npy_signed_and_unsigned_byte_and_i32() {
    let bytes = npy_v1("|i1", false, "(2,)", &[0xff, 0x7f]);
    let decoded = decode_channel(&bytes, SourceFormat::Npy, None, &limits(), &user_rate()).unwrap();
    assert_eq!(decoded, vec![-1.0, 127.0]);

    let bytes = npy_v1("|u1", false, "(2,)", &[0, 255]);
    let decoded = decode_channel(&bytes, SourceFormat::Npy, None, &limits(), &user_rate()).unwrap();
    assert_eq!(decoded, vec![0.0, 255.0]);

    let mut payload = Vec::new();
    payload.extend_from_slice(&(-7_i32).to_be_bytes());
    let bytes = npy_v1(">i4", false, "(1,)", &payload);
    let decoded = decode_channel(&bytes, SourceFormat::Npy, None, &limits(), &user_rate()).unwrap();
    assert_eq!(decoded, vec![-7.0]);
}

#[test]
fn wav_pcm16_returns_raw_integers_and_file_rate() {
    let bytes = write_pcm16_mono(16_000, &[0, 32767, -32768, -32768]);
    let inspection = inspect(
        &bytes,
        SourceFormat::Wav,
        &limits(),
        &DecodeOptions::default(),
    )
    .unwrap();
    assert_eq!(inspection.sample_rate_hz, 16_000.0);
    assert_eq!(inspection.rate_origin, RateOrigin::File);
    let decoded = decode_channel(
        &bytes,
        SourceFormat::Wav,
        None,
        &limits(),
        &DecodeOptions::default(),
    )
    .unwrap();
    assert_eq!(decoded, vec![0.0, 32767.0, -32768.0, -32768.0]);
    assert!(inspection.findings.iter().any(|f| matches!(
        f,
        Finding::Clipping {
            first_index: 2,
            longest_run: 2,
            run_count: 1,
            ..
        }
    )));
}

fn wav_with_fmt(
    channels: u16,
    sample_rate: u32,
    block_align: u16,
    bits: u16,
    payload: &[u8],
) -> Vec<u8> {
    let mut out = Vec::new();
    out.extend_from_slice(b"RIFF");
    let riff_size = 36 + payload.len() as u32;
    out.extend_from_slice(&riff_size.to_le_bytes());
    out.extend_from_slice(b"WAVE");
    out.extend_from_slice(b"fmt ");
    out.extend_from_slice(&16_u32.to_le_bytes());
    out.extend_from_slice(&1_u16.to_le_bytes());
    out.extend_from_slice(&channels.to_le_bytes());
    out.extend_from_slice(&sample_rate.to_le_bytes());
    let byte_rate = sample_rate * u32::from(block_align);
    out.extend_from_slice(&byte_rate.to_le_bytes());
    out.extend_from_slice(&block_align.to_le_bytes());
    out.extend_from_slice(&bits.to_le_bytes());
    out.extend_from_slice(b"data");
    out.extend_from_slice(&(payload.len() as u32).to_le_bytes());
    out.extend_from_slice(payload);
    out
}

#[test]
fn wav_block_align_must_equal_channels_times_sample_bytes() {
    // 4 channels of 16-bit samples need block_align 8, not 2.
    let bytes = wav_with_fmt(4, 8_000, 2, 16, &[0, 0, 1, 0]);
    let err = inspect(
        &bytes,
        SourceFormat::Wav,
        &limits(),
        &DecodeOptions::default(),
    )
    .unwrap_err();
    assert!(
        matches!(err, ImportError::Malformed { .. }),
        "expected Malformed, got {err:?}"
    );
}

#[test]
fn npy_zero_dimension_and_huge_channel_count_are_rejected() {
    let bytes = npy_header_only("(0, 1000000000000000000)");
    let err = inspect(&bytes, SourceFormat::Npy, &limits(), &user_rate()).unwrap_err();
    assert!(
        matches!(
            err,
            ImportError::Malformed { .. } | ImportError::OverLimit { .. }
        ),
        "expected a rejection without building 10^18 channels, got {err:?}"
    );
}

#[test]
fn csv_strips_utf8_bom_and_caps_before_storing_every_cell() {
    let mut bytes = vec![0xef, 0xbb, 0xbf];
    bytes.extend_from_slice(b"1.0\n2.0\n");
    let options = DecodeOptions {
        sample_rate_hz: Some(1.0),
        sample_interval_s: None,
        time_column: None,
        csv_header: CsvHeader::Absent,
    };
    let decoded = decode_channel(&bytes, SourceFormat::Csv, None, &limits(), &options).unwrap();
    assert_eq!(decoded, vec![1.0, 2.0]);

    let mut over = String::new();
    for i in 0..20 {
        over.push_str(&format!("{i}.0\n"));
    }
    let tight = Limits::new(5);
    let err = inspect(over.as_bytes(), SourceFormat::Csv, &tight, &options).unwrap_err();
    assert_eq!(
        err,
        ImportError::OverLimit {
            requested: 20,
            allowed: 5
        }
    );
}

fn crc32_ieee(data: &[u8]) -> u32 {
    let mut crc = 0xffff_ffff_u32;
    for byte in data {
        crc ^= u32::from(*byte);
        for _ in 0..8 {
            let mask = (!(crc & 1)).wrapping_add(1);
            crc = (crc >> 1) ^ (0xedb8_8320 & mask);
        }
    }
    !crc
}

fn stored_zip_one(name: &str, data: &[u8], crc: u32) -> Vec<u8> {
    let name_bytes = name.as_bytes();
    let mut out = Vec::new();
    out.extend_from_slice(&[0x50, 0x4b, 0x03, 0x04]);
    out.extend_from_slice(&20_u16.to_le_bytes());
    out.extend_from_slice(&0_u16.to_le_bytes());
    out.extend_from_slice(&0_u16.to_le_bytes());
    out.extend_from_slice(&0_u16.to_le_bytes());
    out.extend_from_slice(&0_u16.to_le_bytes());
    out.extend_from_slice(&crc.to_le_bytes());
    out.extend_from_slice(&(data.len() as u32).to_le_bytes());
    out.extend_from_slice(&(data.len() as u32).to_le_bytes());
    out.extend_from_slice(&(name_bytes.len() as u16).to_le_bytes());
    out.extend_from_slice(&0_u16.to_le_bytes());
    out.extend_from_slice(name_bytes);
    out.extend_from_slice(data);
    let cd_start = out.len() as u32;
    out.extend_from_slice(&[0x50, 0x4b, 0x01, 0x02]);
    out.extend_from_slice(&20_u16.to_le_bytes());
    out.extend_from_slice(&20_u16.to_le_bytes());
    out.extend_from_slice(&0_u16.to_le_bytes());
    out.extend_from_slice(&0_u16.to_le_bytes());
    out.extend_from_slice(&0_u16.to_le_bytes());
    out.extend_from_slice(&0_u16.to_le_bytes());
    out.extend_from_slice(&crc.to_le_bytes());
    out.extend_from_slice(&(data.len() as u32).to_le_bytes());
    out.extend_from_slice(&(data.len() as u32).to_le_bytes());
    out.extend_from_slice(&(name_bytes.len() as u16).to_le_bytes());
    out.extend_from_slice(&0_u16.to_le_bytes());
    out.extend_from_slice(&0_u16.to_le_bytes());
    out.extend_from_slice(&0_u16.to_le_bytes());
    out.extend_from_slice(&0_u16.to_le_bytes());
    out.extend_from_slice(&0_u32.to_le_bytes());
    out.extend_from_slice(&0_u32.to_le_bytes());
    out.extend_from_slice(name_bytes);
    let cd_size = out.len() as u32 - cd_start;
    out.extend_from_slice(&[0x50, 0x4b, 0x05, 0x06]);
    out.extend_from_slice(&0_u16.to_le_bytes());
    out.extend_from_slice(&0_u16.to_le_bytes());
    out.extend_from_slice(&1_u16.to_le_bytes());
    out.extend_from_slice(&1_u16.to_le_bytes());
    out.extend_from_slice(&cd_size.to_le_bytes());
    out.extend_from_slice(&cd_start.to_le_bytes());
    out.extend_from_slice(&0_u16.to_le_bytes());
    out
}

fn stored_zip_duplicate(name: &str, first: &[u8], second: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    let mut offsets = Vec::new();
    for data in [first, second] {
        offsets.push(out.len() as u32);
        let crc = crc32_ieee(data);
        let name_bytes = name.as_bytes();
        out.extend_from_slice(&[0x50, 0x4b, 0x03, 0x04]);
        out.extend_from_slice(&20_u16.to_le_bytes());
        out.extend_from_slice(&0_u16.to_le_bytes());
        out.extend_from_slice(&0_u16.to_le_bytes());
        out.extend_from_slice(&0_u16.to_le_bytes());
        out.extend_from_slice(&0_u16.to_le_bytes());
        out.extend_from_slice(&crc.to_le_bytes());
        out.extend_from_slice(&(data.len() as u32).to_le_bytes());
        out.extend_from_slice(&(data.len() as u32).to_le_bytes());
        out.extend_from_slice(&(name_bytes.len() as u16).to_le_bytes());
        out.extend_from_slice(&0_u16.to_le_bytes());
        out.extend_from_slice(name_bytes);
        out.extend_from_slice(data);
    }
    let cd_start = out.len() as u32;
    for (data, offset) in [first, second].into_iter().zip(offsets) {
        let crc = crc32_ieee(data);
        let name_bytes = name.as_bytes();
        out.extend_from_slice(&[0x50, 0x4b, 0x01, 0x02]);
        out.extend_from_slice(&20_u16.to_le_bytes());
        out.extend_from_slice(&20_u16.to_le_bytes());
        out.extend_from_slice(&0_u16.to_le_bytes());
        out.extend_from_slice(&0_u16.to_le_bytes());
        out.extend_from_slice(&0_u16.to_le_bytes());
        out.extend_from_slice(&0_u16.to_le_bytes());
        out.extend_from_slice(&crc.to_le_bytes());
        out.extend_from_slice(&(data.len() as u32).to_le_bytes());
        out.extend_from_slice(&(data.len() as u32).to_le_bytes());
        out.extend_from_slice(&(name_bytes.len() as u16).to_le_bytes());
        out.extend_from_slice(&0_u16.to_le_bytes());
        out.extend_from_slice(&0_u16.to_le_bytes());
        out.extend_from_slice(&0_u16.to_le_bytes());
        out.extend_from_slice(&0_u16.to_le_bytes());
        out.extend_from_slice(&0_u32.to_le_bytes());
        out.extend_from_slice(&offset.to_le_bytes());
        out.extend_from_slice(name_bytes);
    }
    let cd_size = out.len() as u32 - cd_start;
    out.extend_from_slice(&[0x50, 0x4b, 0x05, 0x06]);
    out.extend_from_slice(&0_u16.to_le_bytes());
    out.extend_from_slice(&0_u16.to_le_bytes());
    out.extend_from_slice(&2_u16.to_le_bytes());
    out.extend_from_slice(&2_u16.to_le_bytes());
    out.extend_from_slice(&cd_size.to_le_bytes());
    out.extend_from_slice(&cd_start.to_le_bytes());
    out.extend_from_slice(&0_u16.to_le_bytes());
    out
}

#[test]
fn zip_crc_mismatch_is_rejected() {
    let npy = npy_v1("<f8", false, "(1,)", &f8_payload(&[1.0]));
    let archive = stored_zip_one("x.npy", &npy, crc32_ieee(&npy) ^ 1);
    let err = inspect(&archive, SourceFormat::Npz, &limits(), &user_rate()).unwrap_err();
    assert!(
        matches!(
            err,
            ImportError::ChecksumMismatch { .. } | ImportError::Malformed { .. }
        ),
        "expected a CRC rejection, got {err:?}"
    );
}

#[test]
fn zip_duplicate_member_name_is_rejected() {
    let a = npy_v1("<f8", false, "(1,)", &f8_payload(&[1.0]));
    let b = npy_v1("<f8", false, "(1,)", &f8_payload(&[2.0]));
    let archive = stored_zip_duplicate("x.npy", &a, &b);
    let err = inspect(&archive, SourceFormat::Npz, &limits(), &user_rate()).unwrap_err();
    assert!(
        matches!(
            err,
            ImportError::UnsafePath { .. } | ImportError::Malformed { .. }
        ),
        "expected duplicate rejection, got {err:?}"
    );
}

#[test]
fn clipping_reports_one_finding_per_channel_and_extreme() {
    let values = [0.0, 0.0, 1.0, 1.0, 0.0, 0.0, 1.0, 1.0];
    let bytes = npy_v1("<f8", false, "(8,)", &f8_payload(&values));
    let inspection = inspect(&bytes, SourceFormat::Npy, &limits(), &user_rate()).unwrap();
    let clips: Vec<_> = inspection
        .findings
        .iter()
        .filter(|f| matches!(f, Finding::Clipping { .. }))
        .collect();
    assert_eq!(
        clips.len(),
        2,
        "alternating extrema must emit one finding per extreme, got {}",
        clips.len()
    );
    assert!(clips.iter().any(|f| matches!(
        f,
        Finding::Clipping {
            extreme,
            first_index: 0,
            run_count: 2,
            longest_run: 2,
            ..
        } if extreme == "minimum"
    )));
    assert!(clips.iter().any(|f| matches!(
        f,
        Finding::Clipping {
            extreme,
            first_index: 2,
            run_count: 2,
            longest_run: 2,
            ..
        } if extreme == "maximum"
    )));
}

#[test]
fn timestamp_rate_uses_the_whole_span() {
    let mut text = String::from("t,x\n");
    let mut times = Vec::new();
    for i in 0..8000 {
        let t = i as f64 * 0.05;
        times.push(t);
        // Display writes the shortest round-trip decimal of this float64.
        text.push_str(&format!("{t},1.0\n"));
    }
    let options = DecodeOptions {
        sample_rate_hz: None,
        sample_interval_s: None,
        time_column: Some("t".into()),
        csv_header: CsvHeader::Present,
    };
    let inspection = inspect(text.as_bytes(), SourceFormat::Csv, &limits(), &options).unwrap();
    let span_rate = 7999.0 / (times[7999] - times[0]);
    assert_eq!(inspection.sample_rate_hz, span_rate);
    // 7999 * 0.05 is 399.95000000000005 in float64, so the span rate is
    // 19.999999999999996, not 20.0. The decimal 399.95 would give 20.0.
    assert_eq!(inspection.sample_rate_hz, 19.999999999999996);
    assert_ne!(inspection.sample_rate_hz, 20.0);
}

#[test]
fn unix_timestamps_use_float64_spacing_and_still_flag_one_percent_error() {
    let mut uniform = String::from("t,x\n");
    let mut skewed = String::from("t,x\n");
    for i in 0..200 {
        let t = 1.7e9 + i as f64 * 0.05;
        uniform.push_str(&format!("{t},1.0\n"));
        let t_skew = if i == 100 {
            1.7e9 + i as f64 * 0.05 + 0.0005
        } else {
            1.7e9 + i as f64 * 0.05
        };
        skewed.push_str(&format!("{t_skew},1.0\n"));
    }
    let options = DecodeOptions {
        sample_rate_hz: None,
        sample_interval_s: None,
        time_column: Some("t".into()),
        csv_header: CsvHeader::Present,
    };
    inspect(uniform.as_bytes(), SourceFormat::Csv, &limits(), &options)
        .expect("uniform Unix timestamps must be accepted");
    let err = inspect(skewed.as_bytes(), SourceFormat::Csv, &limits(), &options).unwrap_err();
    assert!(
        matches!(err, ImportError::MissingSampleRate { .. }),
        "1% timing error must still be flagged, got {err:?}"
    );
}

#[test]
fn interval_sets_rate_to_the_reciprocal() {
    let bytes = npy_v1("<f8", false, "(3,)", &f8_payload(&[1.0, 2.0, 3.0]));
    let options = DecodeOptions {
        sample_rate_hz: None,
        sample_interval_s: Some(0.05),
        time_column: None,
        csv_header: CsvHeader::Detect,
    };
    let inspection = inspect(&bytes, SourceFormat::Npy, &limits(), &options).unwrap();
    assert_eq!(inspection.sample_rate_hz, 1.0 / 0.05);
    assert_eq!(inspection.rate_origin, RateOrigin::Interval);
}

#[test]
fn rate_and_interval_together_are_refused() {
    let bytes = npy_v1("<f8", false, "(1,)", &f8_payload(&[1.0]));
    let options = DecodeOptions {
        sample_rate_hz: Some(20.0),
        sample_interval_s: Some(0.05),
        time_column: None,
        csv_header: CsvHeader::Detect,
    };
    let err = inspect(&bytes, SourceFormat::Npy, &limits(), &options).unwrap_err();
    assert!(
        matches!(
            err,
            ImportError::Malformed { .. } | ImportError::MissingSampleRate { .. }
        ),
        "{err:?}"
    );
}

#[test]
fn interval_must_be_finite_and_positive() {
    let bytes = npy_v1("<f8", false, "(1,)", &f8_payload(&[1.0]));
    for interval in [0.0, -0.05, f64::NAN, f64::INFINITY] {
        let options = DecodeOptions {
            sample_rate_hz: None,
            sample_interval_s: Some(interval),
            time_column: None,
            csv_header: CsvHeader::Detect,
        };
        let err = inspect(&bytes, SourceFormat::Npy, &limits(), &options).unwrap_err();
        assert!(
            matches!(
                err,
                ImportError::Malformed { .. } | ImportError::MissingSampleRate { .. }
            ),
            "interval {interval} must be refused, got {err:?}"
        );
    }
}

#[test]
fn interval_whose_reciprocal_is_infinite_is_refused() {
    let bytes = npy_v1("<f8", false, "(1,)", &f8_payload(&[1.0]));
    let options = DecodeOptions {
        sample_rate_hz: None,
        sample_interval_s: Some(1e-320),
        time_column: None,
        csv_header: CsvHeader::Detect,
    };
    let err = inspect(&bytes, SourceFormat::Npy, &limits(), &options).unwrap_err();
    assert!(
        matches!(
            err,
            ImportError::Malformed { .. } | ImportError::MissingSampleRate { .. }
        ),
        "interval 1e-320 must be refused, got {err:?}"
    );
}

#[test]
fn csv_interval_wins_over_a_time_column() {
    let text = "t,x\n0.0,1.5\n0.05,2.5\n0.10,3.5\n";
    let options = DecodeOptions {
        sample_rate_hz: None,
        sample_interval_s: Some(0.1),
        time_column: Some("t".into()),
        csv_header: CsvHeader::Present,
    };
    let inspection = inspect(text.as_bytes(), SourceFormat::Csv, &limits(), &options).unwrap();
    assert_eq!(inspection.sample_rate_hz, 1.0 / 0.1);
    assert_eq!(inspection.rate_origin, RateOrigin::Interval);
}

#[test]
fn wav_keeps_the_file_rate_when_an_interval_is_supplied() {
    let bytes = write_pcm16_mono(16_000, &[0, 1, -1, 2]);
    let options = DecodeOptions {
        sample_rate_hz: None,
        sample_interval_s: Some(0.05),
        time_column: None,
        csv_header: CsvHeader::Detect,
    };
    let inspection = inspect(&bytes, SourceFormat::Wav, &limits(), &options).unwrap();
    assert_eq!(inspection.sample_rate_hz, 16_000.0);
    assert_eq!(inspection.rate_origin, RateOrigin::File);
}

fn csv_options(header: CsvHeader) -> DecodeOptions {
    DecodeOptions {
        sample_rate_hz: Some(1.0),
        sample_interval_s: None,
        time_column: None,
        csv_header: header,
    }
}

#[test]
fn csv_bare_cr_ends_a_row() {
    let one = decode_channel(
        b"1\r2\r3\n4\n",
        SourceFormat::Csv,
        None,
        &limits(),
        &csv_options(CsvHeader::Absent),
    )
    .unwrap();
    assert_eq!(one, vec![1.0, 2.0, 3.0, 4.0]);

    let headed = decode_channel(
        b"x\r1\r2\r",
        SourceFormat::Csv,
        Some("x"),
        &limits(),
        &csv_options(CsvHeader::Present),
    )
    .unwrap();
    assert_eq!(headed, vec![1.0, 2.0]);

    let two = decode_channel(
        b"1,10\r2,20\r3,30\n",
        SourceFormat::Csv,
        Some("1"),
        &limits(),
        &csv_options(CsvHeader::Absent),
    )
    .unwrap();
    assert_eq!(two, vec![10.0, 20.0, 30.0]);

    let two_headed = decode_channel(
        b"t,x\r0.0,1.5\r0.05,2.5\r",
        SourceFormat::Csv,
        Some("x"),
        &limits(),
        &csv_options(CsvHeader::Present),
    )
    .unwrap();
    assert_eq!(two_headed, vec![1.5, 2.5]);

    let detected = decode_channel(
        b"1\r2\r3\n4\n",
        SourceFormat::Csv,
        None,
        &limits(),
        &csv_options(CsvHeader::Detect),
    )
    .unwrap();
    assert_eq!(detected, vec![1.0, 2.0, 3.0, 4.0]);

    let blank = decode_channel(
        b"1\r\r2\n",
        SourceFormat::Csv,
        None,
        &limits(),
        &csv_options(CsvHeader::Absent),
    )
    .unwrap();
    assert_eq!(blank, vec![1.0, 2.0]);

    let quoted = inspect(
        b"\"a\rb\",x\n1.0,2.0\n",
        SourceFormat::Csv,
        &limits(),
        &csv_options(CsvHeader::Present),
    )
    .unwrap();
    assert_eq!(quoted.channels[0].name.as_deref(), Some("a\rb"));
    let x = decode_channel(
        b"\"a\rb\",x\n1.0,2.0\n",
        SourceFormat::Csv,
        Some("x"),
        &limits(),
        &csv_options(CsvHeader::Present),
    )
    .unwrap();
    assert_eq!(x, vec![2.0]);

    let mut over = String::new();
    for i in 0..20 {
        over.push_str(&format!("{i}.0\r"));
    }
    let tight = Limits::new(5);
    let err = inspect(
        over.as_bytes(),
        SourceFormat::Csv,
        &tight,
        &csv_options(CsvHeader::Absent),
    )
    .unwrap_err();
    assert_eq!(
        err,
        ImportError::OverLimit {
            requested: 20,
            allowed: 5
        }
    );
}

#[test]
fn csv_detect_refuses_an_inexact_integer_instead_of_dropping_it() {
    for text in ["9007199254740993\n1\n", "1735340000123456789\n1\n"] {
        let err = inspect(
            text.as_bytes(),
            SourceFormat::Csv,
            &limits(),
            &csv_options(CsvHeader::Detect),
        )
        .unwrap_err();
        assert!(
            matches!(err, ImportError::InexactInteger { .. }),
            "{text:?} must be refused as an inexact integer, got {err:?}"
        );
    }

    let underscored = decode_channel(
        b"1_0\n2.0\n",
        SourceFormat::Csv,
        Some("1_0"),
        &limits(),
        &csv_options(CsvHeader::Detect),
    )
    .unwrap();
    assert_eq!(underscored, vec![2.0]);

    let arabic = decode_channel(
        "١٢\n2.0\n".as_bytes(),
        SourceFormat::Csv,
        Some("١٢"),
        &limits(),
        &csv_options(CsvHeader::Detect),
    )
    .unwrap();
    assert_eq!(arabic, vec![2.0]);
}
