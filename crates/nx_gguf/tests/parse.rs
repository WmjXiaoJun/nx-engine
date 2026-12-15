//! Header, metadata, limits, truncation and alignment tests for the GGUF parser.

mod common;

use common::{Builder, TensorSpec, Val, f32_data, f16_bits_data, sample_q4_0_data};
use nx_gguf::{
    Error, ErrorKind, Gguf, MAX_ALIGNMENT, MAX_ARRAY_ELEMENTS, MAX_METADATA_KV,
    MAX_METADATA_KEY_BYTES, MAX_STRING_BYTES, MAX_TENSORS, Result, Value, ValueType,
};

fn expect_err<T: std::fmt::Debug>(result: Result<T>) -> Error {
    result.expect_err("expected an error")
}

fn parse_minimal(builder: &Builder) -> Result<Gguf<std::io::Cursor<Vec<u8>>>> {
    Gguf::from_bytes(builder.build())
}

/// A small, valid file used by the truncation and file-backed tests.
fn sample_file() -> Vec<u8> {
    Builder::new()
        .meta("general.architecture", Val::str("llama"))
        .meta("llama.context_length", Val::U32(128))
        .meta("tokenizer.ggml.tokens", Val::strings(&["a", "b"]))
        .tensor(TensorSpec::new("a.weight", &[4], 0, f32_data(&[1.0, -2.0, 0.5, 3.0])))
        .tensor(TensorSpec::new("b.weight", &[32], 2, sample_q4_0_data()))
        .build()
}

// ---------------------------------------------------------------------------
// Header
// ---------------------------------------------------------------------------

#[test]
fn parses_a_valid_file_and_reports_its_layout() {
    let bytes = sample_file();
    let gguf = Gguf::from_bytes(&bytes).expect("valid synthetic GGUF");
    assert_eq!(gguf.version(), 3);
    assert_eq!(gguf.file_len(), bytes.len() as u64);
    assert_eq!(gguf.alignment(), 32);
    assert_eq!(gguf.metadata().len(), 3);
    assert_eq!(gguf.tensor_count(), 2);
    assert_eq!(gguf.tensor_infos().len(), 2);
    assert!(gguf.data_offset().is_multiple_of(32));
    // The first tensor starts at the beginning of the data section.
    assert_eq!(gguf.tensor_infos()[0].offset, 0);
    assert_eq!(gguf.tensor_infos()[0].absolute_offset, gguf.data_offset());
    // Second tensor is aligned to 32 bytes after the first (16-byte) tensor.
    assert_eq!(gguf.tensor_infos()[1].offset, 32);
    assert_eq!(
        gguf.tensor_infos()[1].absolute_offset,
        gguf.data_offset() + 32
    );
    for tensor in gguf.tensor_infos() {
        assert!(tensor.absolute_offset + tensor.byte_len <= gguf.file_len());
        assert!(tensor.offset.is_multiple_of(gguf.alignment()));
    }
    // Debug prints a compact summary, not the entire metadata table.
    let debug = format!("{gguf:?}");
    assert!(debug.contains("tensor_count: 2"), "{debug}");
    assert!(debug.contains("metadata_count: 3"), "{debug}");
}

#[test]
fn version_two_files_are_accepted() {
    let bytes = Builder::new()
        .version(2)
        .meta("general.architecture", Val::str("llama"))
        .tensor(TensorSpec::new("w", &[2], 0, f32_data(&[1.0, 2.0])))
        .build();
    let mut gguf = Gguf::from_bytes(bytes).expect("v2 file");
    assert_eq!(gguf.version(), 2);
    assert_eq!(gguf.read_tensor_f32("w").unwrap(), vec![1.0, 2.0]);
}

#[test]
fn minimal_metadata_only_file_parses() {
    // A bare 24-byte header: no metadata, no tensors, no padding.
    let mut bytes = Vec::new();
    bytes.extend_from_slice(b"GGUF");
    bytes.extend_from_slice(&2u32.to_le_bytes());
    bytes.extend_from_slice(&0u64.to_le_bytes()); // tensor_count
    bytes.extend_from_slice(&0u64.to_le_bytes()); // metadata_kv_count
    assert_eq!(bytes.len(), 24, "header only");
    let mut gguf = Gguf::from_bytes(&bytes).expect("header-only v2 file");
    assert_eq!(gguf.version(), 2);
    assert_eq!(gguf.tensor_count(), 0);
    assert_eq!(gguf.metadata().len(), 0);
    assert!(gguf.metadata().is_empty());
    assert_eq!(gguf.alignment(), 32);
    // The aligned data offset lies past EOF, which is fine for a file with no tensors.
    assert_eq!(gguf.data_offset(), 32);
    assert_eq!(gguf.file_len(), 24);

    let err = expect_err(gguf.model());
    assert!(matches!(err.kind(), ErrorKind::MissingMetadata), "{err}");
    assert_eq!(err.key(), Some("general.architecture"));
    let err = expect_err(gguf.tokenizer().token_count());
    assert!(matches!(err.kind(), ErrorKind::MissingMetadata), "{err}");
    assert_eq!(err.key(), Some("tokenizer.ggml.tokens"));
    assert!(gguf.tensor_info("missing").is_none());
    let err = expect_err(gguf.read_tensor_f32("missing"));
    assert!(matches!(err.kind(), ErrorKind::TensorNotFound), "{err}");
    assert_eq!(err.tensor(), Some("missing"));
}

#[test]
fn empty_and_too_short_input_is_reported_as_truncated() {
    for (bytes, needed) in [
        (&b""[..], 4u64),
        (&b"G"[..], 4),
        (&b"GG"[..], 4),
        (&b"GGU"[..], 4),
    ] {
        let err = expect_err(Gguf::from_bytes(bytes));
        assert!(
            matches!(err.kind(), ErrorKind::Truncated { needed: n, available: a } if *n == needed && *a == bytes.len() as u64),
            "input {bytes:?}: {err}"
        );
        assert_eq!(err.offset(), Some(0), "{err}");
    }
    // A full magic with a truncated version field.
    let err = expect_err(Gguf::from_bytes(b"GGUF\x03\x00"));
    assert!(
        matches!(err.kind(), ErrorKind::Truncated { needed: 4, available: 2 }),
        "{err}"
    );
    assert_eq!(err.offset(), Some(4));
}

#[test]
fn bad_magic_reports_the_four_bytes_found() {
    let mut bytes = sample_file();
    bytes[..4].copy_from_slice(b"GGML");
    let err = expect_err(Gguf::from_bytes(&bytes));
    match err.kind() {
        ErrorKind::BadMagic { found } => assert_eq!(found, b"GGML"),
        other => panic!("unexpected error: {other}"),
    }
    assert_eq!(err.offset(), Some(0));
    let message = err.to_string();
    assert!(message.contains("invalid GGUF magic"), "{message}");
    assert!(message.contains("GGML"), "{message}");
    assert!(message.contains("0x47 47 4d 4c"), "{message}");
    // Non-printable bytes are rendered as dots.
    let mut bytes = sample_file();
    bytes[..4].copy_from_slice(&[0x00, 0xff, b'A', b'B']);
    let err = expect_err(Gguf::from_bytes(&bytes));
    assert!(
        matches!(err.kind(), ErrorKind::BadMagic { found } if *found == [0x00, 0xff, b'A', b'B']),
        "{err}"
    );
}

#[test]
fn unsupported_versions_are_rejected() {
    for version in [0u32, 1, 4, 99, u32::MAX] {
        let err = expect_err(parse_minimal(&Builder::new().version(version)));
        assert!(
            matches!(err.kind(), ErrorKind::UnsupportedVersion { version: v } if *v == version),
            "{err}"
        );
        assert_eq!(err.offset(), Some(4), "{err}");
        let message = err.to_string();
        assert!(message.contains("only versions 2 and 3"), "{message}");
    }
}

#[test]
fn big_endian_header_is_detected_and_reported() {
    let mut bytes = sample_file();
    // A big-endian v3 header stores the version as 00 00 00 03; LE decoding sees 0x03000000.
    bytes[4..8].copy_from_slice(&3u32.to_be_bytes());
    let err = expect_err(Gguf::from_bytes(&bytes));
    assert!(
        matches!(err.kind(), ErrorKind::UnsupportedEndianness { version: 3 }),
        "{err}"
    );
    assert_eq!(err.offset(), Some(4));
    assert!(err.to_string().contains("big-endian"), "{err}");

    // Big-endian v2 is detected too.
    let mut bytes = sample_file();
    bytes[4..8].copy_from_slice(&2u32.to_be_bytes());
    let err = expect_err(Gguf::from_bytes(&bytes));
    assert!(
        matches!(err.kind(), ErrorKind::UnsupportedEndianness { version: 2 }),
        "{err}"
    );
}

#[test]
fn oversized_header_counts_are_rejected_before_any_loop() {
    let err = expect_err(parse_minimal(&Builder::new().tensor_count_override(
        MAX_TENSORS + 1,
    )));
    assert!(
        matches!(err.kind(), ErrorKind::LimitExceeded { what, value, limit } if *what == "tensor count" && *value == MAX_TENSORS + 1 && *limit == MAX_TENSORS),
        "{err}"
    );
    assert_eq!(err.offset(), Some(8));

    let err = expect_err(parse_minimal(
        &Builder::new().tensor_count_override(u64::MAX),
    ));
    assert!(
        matches!(err.kind(), ErrorKind::LimitExceeded { what: "tensor count", .. }),
        "{err}"
    );

    let err = expect_err(parse_minimal(
        &Builder::new().metadata_count_override(MAX_METADATA_KV + 1),
    ));
    assert!(
        matches!(err.kind(), ErrorKind::LimitExceeded { what, value, limit } if *what == "metadata key-value count" && *value == MAX_METADATA_KV + 1 && *limit == MAX_METADATA_KV),
        "{err}"
    );
    assert_eq!(err.offset(), Some(16));

    let err = expect_err(parse_minimal(
        &Builder::new().metadata_count_override(u64::MAX),
    ));
    assert!(
        matches!(err.kind(), ErrorKind::LimitExceeded { what: "metadata key-value count", .. }),
        "{err}"
    );
}

// ---------------------------------------------------------------------------
// Truncation
// ---------------------------------------------------------------------------

#[test]
fn every_strict_prefix_of_a_valid_file_is_rejected_with_context() {
    let bytes = sample_file();
    assert!(bytes.len() > 200);
    for cut in 0..bytes.len() {
        let result = Gguf::from_bytes(&bytes[..cut]);
        let err = match result {
            Ok(_) => panic!("prefix of {cut}/{} bytes unexpectedly parsed", bytes.len()),
            Err(err) => err,
        };
        assert!(
            !matches!(err.kind(), ErrorKind::Io { .. }),
            "cut {cut}: unexpected I/O error: {err}"
        );
        assert!(
            err.offset().is_some(),
            "cut {cut}: error lacks an offset: {err}"
        );
    }
}

#[test]
fn truncation_error_reports_needed_and_available_bytes() {
    // Header with one metadata key whose declared key length is 100 but only 3 bytes follow.
    let mut bytes = Vec::new();
    bytes.extend_from_slice(b"GGUF");
    bytes.extend_from_slice(&3u32.to_le_bytes());
    bytes.extend_from_slice(&0u64.to_le_bytes()); // tensor_count
    bytes.extend_from_slice(&1u64.to_le_bytes()); // metadata_kv_count
    bytes.extend_from_slice(&100u64.to_le_bytes()); // key length
    bytes.extend_from_slice(b"abc");
    let err = expect_err(Gguf::from_bytes(bytes));
    assert!(
        matches!(err.kind(), ErrorKind::Truncated { needed: 100, available: 3 }),
        "{err}"
    );
    assert_eq!(err.offset(), Some(32), "offset of the string payload");

    // A metadata value string with a length beyond EOF. Built by hand so that there is no
    // alignment padding after the value (the builder pads the data section).
    let mut bytes = Vec::new();
    bytes.extend_from_slice(b"GGUF");
    bytes.extend_from_slice(&3u32.to_le_bytes());
    bytes.extend_from_slice(&0u64.to_le_bytes()); // tensor_count
    bytes.extend_from_slice(&1u64.to_le_bytes()); // metadata_kv_count
    bytes.extend_from_slice(&1u64.to_le_bytes()); // key length
    bytes.push(b's');
    bytes.extend_from_slice(&8u32.to_le_bytes()); // value type STRING
    bytes.extend_from_slice(&100u64.to_le_bytes()); // declared string length
    let err = expect_err(Gguf::from_bytes(&bytes));
    assert!(
        matches!(err.kind(), ErrorKind::Truncated { needed: 100, available: 0 }),
        "{err}"
    );
    assert_eq!(err.key(), Some("s"));
    assert_eq!(err.offset(), Some(45), "offset of the string payload");
}

#[test]
fn trailing_bytes_after_the_last_tensor_are_tolerated() {
    let bytes = Builder::new()
        .meta("general.architecture", Val::str("llama"))
        .tensor(TensorSpec::new("w", &[4], 0, f32_data(&[1.0, 2.0, 3.0, 4.0])))
        .trailing(&[0xaa; 64])
        .build();
    let mut gguf = Gguf::from_bytes(&bytes).expect("trailing bytes are allowed");
    assert_eq!(gguf.read_tensor_f32("w").unwrap(), vec![1.0, 2.0, 3.0, 4.0]);
    assert!(gguf.file_len() >= 64);
}

// ---------------------------------------------------------------------------
// Metadata values
// ---------------------------------------------------------------------------

#[test]
fn all_scalar_metadata_types_are_preserved() {
    let builder = Builder::new()
        .meta("t.u8", Val::U8(200))
        .meta("t.i8", Val::I8(-5))
        .meta("t.u16", Val::U16(60_000))
        .meta("t.i16", Val::I16(-30_000))
        .meta("t.u32", Val::U32(4_000_000_000))
        .meta("t.i32", Val::I32(-2_000_000_000))
        .meta("t.f32", Val::F32(1.5))
        .meta("t.bool_t", Val::Bool(true))
        .meta("t.bool_f", Val::Bool(false))
        .meta("t.str", Val::str("hello"))
        .meta("t.u64", Val::U64(1 << 40))
        .meta("t.i64", Val::I64(-(1 << 40)))
        .meta("t.f64", Val::F64(2.5));
    let gguf = parse_minimal(&builder).expect("all scalar types");
    let metadata = gguf.metadata();
    assert_eq!(metadata.len(), 13);

    assert_eq!(metadata.get("t.u8"), Some(&Value::U8(200)));
    assert_eq!(metadata.get("t.i8"), Some(&Value::I8(-5)));
    assert_eq!(metadata.get("t.u16"), Some(&Value::U16(60_000)));
    assert_eq!(metadata.get("t.i16"), Some(&Value::I16(-30_000)));
    assert_eq!(metadata.get("t.u32"), Some(&Value::U32(4_000_000_000)));
    assert_eq!(metadata.get("t.i32"), Some(&Value::I32(-2_000_000_000)));
    assert_eq!(metadata.get("t.f32"), Some(&Value::F32(1.5)));
    assert_eq!(metadata.get("t.bool_t"), Some(&Value::Bool(true)));
    assert_eq!(metadata.get("t.bool_f"), Some(&Value::Bool(false)));
    assert_eq!(
        metadata.get("t.str"),
        Some(&Value::String("hello".into()))
    );
    assert_eq!(metadata.get("t.u64"), Some(&Value::U64(1 << 40)));
    assert_eq!(metadata.get("t.i64"), Some(&Value::I64(-(1 << 40))));
    assert_eq!(metadata.get("t.f64"), Some(&Value::F64(2.5)));
    assert!(metadata.contains_key("t.f64"));
    assert!(!metadata.contains_key("t.nope"));
    assert_eq!(metadata.get("t.nope"), None);

    // The original type width/signedness is kept, not normalized.
    assert_eq!(metadata.get("t.u8").unwrap().value_type(), ValueType::U8);
    assert_eq!(metadata.get("t.i8").unwrap().value_type(), ValueType::I8);
    assert_eq!(metadata.get("t.u16").unwrap().value_type(), ValueType::U16);
    assert_eq!(metadata.get("t.i16").unwrap().value_type(), ValueType::I16);
    assert_eq!(metadata.get("t.u32").unwrap().value_type(), ValueType::U32);
    assert_eq!(metadata.get("t.i32").unwrap().value_type(), ValueType::I32);
    assert_eq!(metadata.get("t.f32").unwrap().value_type(), ValueType::F32);
    assert_eq!(
        metadata.get("t.bool_t").unwrap().value_type(),
        ValueType::Bool
    );
    assert_eq!(
        metadata.get("t.str").unwrap().value_type(),
        ValueType::String
    );
    assert_eq!(metadata.get("t.u64").unwrap().value_type(), ValueType::U64);
    assert_eq!(metadata.get("t.i64").unwrap().value_type(), ValueType::I64);
    assert_eq!(metadata.get("t.f64").unwrap().value_type(), ValueType::F64);
}

#[test]
fn all_array_element_types_and_nested_arrays_are_preserved() {
    let nested = Val::nested(vec![
        Val::u32s(&[1, 2]),
        Val::u32s(&[3]),
        Val::strings(&["deep", "values"]),
    ]);
    let builder = Builder::new()
        .meta(
            "arr.u8",
            Val::Array {
                element_type: 0,
                items: vec![Val::U8(1), Val::U8(255)],
            },
        )
        .meta(
            "arr.i8",
            Val::Array {
                element_type: 1,
                items: vec![Val::I8(-2), Val::I8(3)],
            },
        )
        .meta(
            "arr.u16",
            Val::Array {
                element_type: 2,
                items: vec![Val::U16(2), Val::U16(60_000)],
            },
        )
        .meta(
            "arr.i16",
            Val::Array {
                element_type: 3,
                items: vec![Val::I16(-2), Val::I16(3)],
            },
        )
        .meta("arr.u32", Val::u32s(&[1, 2, 3]))
        .meta("arr.i32", Val::i32s(&[-1, 0, 1]))
        .meta("arr.f32", Val::f32s(&[0.5, -1.25]))
        .meta(
            "arr.bool",
            Val::Array {
                element_type: 7,
                items: vec![Val::Bool(true), Val::Bool(false)],
            },
        )
        .meta("arr.str", Val::strings(&["alpha", "beta"]))
        .meta("arr.u64", Val::u64s(&[1, u64::MAX]))
        .meta(
            "arr.i64",
            Val::Array {
                element_type: 11,
                items: vec![Val::I64(-1), Val::I64(1 << 40)],
            },
        )
        .meta(
            "arr.f64",
            Val::Array {
                element_type: 12,
                items: vec![Val::F64(0.5), Val::F64(2.0)],
            },
        )
        .meta("arr.nested", nested)
        .meta("arr.empty", Val::u32s(&[]));
    let gguf = parse_minimal(&builder).expect("all array element types");
    let metadata = gguf.metadata();

    let arr_u8 = metadata.get_array("arr.u8").unwrap();
    assert_eq!(arr_u8.element_type(), ValueType::U8);
    assert_eq!(arr_u8.len(), 2);
    assert_eq!(arr_u8.values(), &[Value::U8(1), Value::U8(255)]);

    let arr_i8 = metadata.get_array("arr.i8").unwrap();
    assert_eq!(arr_i8.values(), &[Value::I8(-2), Value::I8(3)]);
    let arr_u16 = metadata.get_array("arr.u16").unwrap();
    assert_eq!(arr_u16.values(), &[Value::U16(2), Value::U16(60_000)]);
    let arr_i16 = metadata.get_array("arr.i16").unwrap();
    assert_eq!(arr_i16.values(), &[Value::I16(-2), Value::I16(3)]);
    assert_eq!(
        metadata.get_array("arr.u32").unwrap().values(),
        &[Value::U32(1), Value::U32(2), Value::U32(3)]
    );
    assert_eq!(
        metadata.get_array("arr.i32").unwrap().values(),
        &[Value::I32(-1), Value::I32(0), Value::I32(1)]
    );
    assert_eq!(
        metadata.get_array("arr.f32").unwrap().values(),
        &[Value::F32(0.5), Value::F32(-1.25)]
    );
    assert_eq!(
        metadata.get_array("arr.bool").unwrap().values(),
        &[Value::Bool(true), Value::Bool(false)]
    );
    assert_eq!(
        metadata.get_array("arr.str").unwrap().values(),
        &[
            Value::String("alpha".into()),
            Value::String("beta".into())
        ]
    );
    assert_eq!(
        metadata.get_array("arr.u64").unwrap().values(),
        &[Value::U64(1), Value::U64(u64::MAX)]
    );
    assert_eq!(
        metadata.get_array("arr.i64").unwrap().values(),
        &[Value::I64(-1), Value::I64(1 << 40)]
    );
    assert_eq!(
        metadata.get_array("arr.f64").unwrap().values(),
        &[Value::F64(0.5), Value::F64(2.0)]
    );
    let empty = metadata.get_array("arr.empty").unwrap();
    assert!(empty.is_empty());
    assert_eq!(empty.element_type(), ValueType::U32);
    assert_eq!(metadata.get_u32_array("arr.empty").unwrap(), Vec::<u32>::new());

    // Nested arrays: outer is array-of-array; each inner array keeps its own element type.
    let outer = metadata.get_array("arr.nested").unwrap();
    assert_eq!(outer.element_type(), ValueType::Array);
    assert_eq!(outer.len(), 3);
    let first = outer.get(0).unwrap().as_array().unwrap();
    assert_eq!(first.element_type(), ValueType::U32);
    assert_eq!(first.values(), &[Value::U32(1), Value::U32(2)]);
    let second = outer.get(1).unwrap().as_array().unwrap();
    assert_eq!(second.values(), &[Value::U32(3)]);
    let third = outer.get(2).unwrap().as_array().unwrap();
    assert_eq!(third.element_type(), ValueType::String);
    assert_eq!(
        third.values(),
        &[
            Value::String("deep".into()),
            Value::String("values".into())
        ]
    );
    assert_eq!(outer.get(3), None);
    // Iteration and IntoIterator work on &Array.
    let count = (&outer).into_iter().count();
    assert_eq!(count, 3);
    assert_eq!(outer.iter().count(), 3);
    assert!(metadata.get_u32_array("arr.nested").is_err());
}

#[test]
fn array_payload_is_element_type_then_count_on_disk() {
    // Regression guard for the on-disk array layout: `element_type u32`, then `count u64`,
    // then the elements (the order of the spec's `gguf_metadata_value_t.array` struct and of
    // llama.cpp/gguf-py's `_get_field_parts`). The file below is encoded by hand so the test
    // fails if the reader (or the synthetic writer) ever swaps the two fields.
    let mut bytes = Vec::new();
    bytes.extend_from_slice(b"GGUF");
    bytes.extend_from_slice(&3u32.to_le_bytes());
    bytes.extend_from_slice(&0u64.to_le_bytes()); // tensor_count
    bytes.extend_from_slice(&1u64.to_le_bytes()); // metadata_kv_count
    bytes.extend_from_slice(&1u64.to_le_bytes()); // key length
    bytes.push(b'a');
    bytes.extend_from_slice(&9u32.to_le_bytes()); // value type ARRAY
    let array_payload_offset = bytes.len(); // 37
    bytes.extend_from_slice(&4u32.to_le_bytes()); // element type UINT32
    bytes.extend_from_slice(&3u64.to_le_bytes()); // count
    for value in [10u32, 20, 30] {
        bytes.extend_from_slice(&value.to_le_bytes());
    }
    // The layout is pinned by the byte sequence itself.
    assert_eq!(
        &bytes[array_payload_offset..array_payload_offset + 12],
        &[4, 0, 0, 0, 3, 0, 0, 0, 0, 0, 0, 0]
    );
    assert_eq!(bytes.len(), 61);

    let gguf = Gguf::from_bytes(&bytes).expect("hand-encoded array");
    let array = gguf.metadata().get_array("a").unwrap();
    assert_eq!(array.element_type(), ValueType::U32);
    assert_eq!(
        array.values(),
        &[Value::U32(10), Value::U32(20), Value::U32(30)]
    );
    assert_eq!(gguf.metadata().get_u32_array("a").unwrap(), vec![10, 20, 30]);
    // The synthetic writer encodes the same order: the first 12 payload bytes after the
    // ARRAY type code match the hand-encoded pattern above.
    let built = Builder::new().meta("a", Val::u32s(&[10, 20, 30])).build();
    assert_eq!(
        &built[array_payload_offset..array_payload_offset + 12],
        &bytes[array_payload_offset..array_payload_offset + 12]
    );
    let reparsed = parse_minimal(&Builder::new().meta("a", Val::u32s(&[10, 20, 30]))).unwrap();
    assert_eq!(reparsed.metadata().get_u32_array("a").unwrap(), vec![10, 20, 30]);
}

#[test]
fn integer_getters_widen_and_range_check() {
    let builder = Builder::new()
        .meta("int.u8", Val::U8(255))
        .meta("int.u16", Val::U16(65_535))
        .meta("int.u32", Val::U32(123))
        .meta("int.u64", Val::U64(456))
        .meta("int.i8pos", Val::I8(5))
        .meta("int.i16pos", Val::I16(6))
        .meta("int.i32pos", Val::I32(7))
        .meta("int.i64pos", Val::I64(8))
        .meta("int.neg", Val::I8(-1))
        .meta("int.i32neg", Val::I32(-9))
        .meta("int.u64big", Val::U64(u64::MAX))
        .meta("int.u64fit", Val::U64(9))
        .meta("int.i64big", Val::I64(i64::MAX))
        .meta("x.float", Val::F32(1.0))
        .meta("x.str", Val::str("x"))
        .meta("x.bool", Val::Bool(true));
    let gguf = parse_minimal(&builder).expect("integer metadata");
    let metadata = gguf.metadata();

    // Any integer width is accepted by the unsigned getters.
    assert_eq!(metadata.get_u32("int.u8").unwrap(), 255);
    assert_eq!(metadata.get_u32("int.u16").unwrap(), 65_535);
    assert_eq!(metadata.get_u32("int.u32").unwrap(), 123);
    assert_eq!(metadata.get_u32("int.u64").unwrap(), 456);
    assert_eq!(metadata.get_u32("int.i8pos").unwrap(), 5);
    assert_eq!(metadata.get_u32("int.i16pos").unwrap(), 6);
    assert_eq!(metadata.get_u32("int.i32pos").unwrap(), 7);
    assert_eq!(metadata.get_u32("int.i64pos").unwrap(), 8);
    assert_eq!(metadata.get_u64("int.u64big").unwrap(), u64::MAX);
    assert_eq!(metadata.get_u64("int.u64fit").unwrap(), 9);
    assert_eq!(metadata.get_u64("int.i8pos").unwrap(), 5);

    // Negative values are not valid unsigned integers.
    let err = expect_err(metadata.get_u32("int.neg"));
    assert!(
        matches!(err.kind(), ErrorKind::ValueOutOfRange { value, expected } if value == "-1" && *expected == "unsigned integer"),
        "{err}"
    );
    assert_eq!(err.key(), Some("int.neg"));
    let err = expect_err(metadata.get_u64("int.i32neg"));
    assert!(matches!(err.kind(), ErrorKind::ValueOutOfRange { .. }), "{err}");

    // Values that do not fit the narrower target are range errors, not silent truncation.
    let err = expect_err(metadata.get_u32("int.u64big"));
    assert!(
        matches!(err.kind(), ErrorKind::ValueOutOfRange { expected, .. } if *expected == "uint32"),
        "{err}"
    );
    assert!(err.to_string().contains("18446744073709551615"), "{err}");
    assert_eq!(metadata.get_i32("int.neg").unwrap(), -1);
    // i64 getter: fits for small U64, fails for u64::MAX; i32 getter fails for i64::MAX.
    assert_eq!(metadata.get_i64("int.u64fit").unwrap(), 9);
    let err = expect_err(metadata.get_i64("int.u64big"));
    assert!(
        matches!(err.kind(), ErrorKind::ValueOutOfRange { expected, .. } if *expected == "int64"),
        "{err}"
    );
    let err = expect_err(metadata.get_i32("int.i64big"));
    assert!(
        matches!(err.kind(), ErrorKind::ValueOutOfRange { expected, .. } if *expected == "int32"),
        "{err}"
    );
    assert_eq!(metadata.get_i32("int.i32neg").unwrap(), -9);

    // Wrong types are type mismatches with the key attached.
    let err = expect_err(metadata.get_u32("x.float"));
    assert!(
        matches!(err.kind(), ErrorKind::TypeMismatch { expected, found } if *expected == "unsigned integer" && *found == "float32"),
        "{err}"
    );
    assert_eq!(err.key(), Some("x.float"));
    let err = expect_err(metadata.get_u64("x.str"));
    assert!(
        matches!(err.kind(), ErrorKind::TypeMismatch { found: "string", .. }),
        "{err}"
    );
    // Missing keys.
    let err = expect_err(metadata.get_u32("int.nope"));
    assert!(matches!(err.kind(), ErrorKind::MissingMetadata), "{err}");
    assert_eq!(err.key(), Some("int.nope"));
    let err = expect_err(metadata.value("int.nope"));
    assert!(matches!(err.kind(), ErrorKind::MissingMetadata), "{err}");
    assert_eq!(err.key(), Some("int.nope"));
}

#[test]
fn float_and_bool_getters_accept_the_expected_types() {
    let builder = Builder::new()
        .meta("f.f32", Val::F32(1.5))
        .meta("f.f64", Val::F64(2.5))
        .meta("f.f64_big", Val::F64(1e300))
        .meta("f.int", Val::U32(3))
        .meta("b.true", Val::Bool(true))
        .meta("b.false", Val::Bool(false))
        .meta("b.int", Val::U32(1));
    let gguf = parse_minimal(&builder).expect("float/bool metadata");
    let metadata = gguf.metadata();
    assert_eq!(metadata.get_f32("f.f32").unwrap(), 1.5);
    assert_eq!(metadata.get_f32("f.f64").unwrap(), 2.5);
    assert_eq!(metadata.get_f64("f.f32").unwrap(), 1.5);
    assert_eq!(metadata.get_f64("f.f64").unwrap(), 2.5);
    // f64 -> f32 narrowing is explicit in get_f32 and documented.
    assert!(metadata.get_f32("f.f64_big").unwrap().is_infinite());
    let err = expect_err(metadata.get_f32("f.int"));
    assert!(
        matches!(err.kind(), ErrorKind::TypeMismatch { expected, found } if *expected == "float32 or float64" && *found == "uint32"),
        "{err}"
    );
    let err = expect_err(metadata.get_f64("f.int"));
    assert!(
        matches!(err.kind(), ErrorKind::TypeMismatch { expected, .. } if *expected == "float32 or float64"),
        "{err}"
    );
    assert!(metadata.get_bool("b.true").unwrap());
    assert!(!metadata.get_bool("b.false").unwrap());
    let err = expect_err(metadata.get_bool("b.int"));
    assert!(
        matches!(err.kind(), ErrorKind::TypeMismatch { expected, found } if *expected == "bool" && *found == "uint32"),
        "{err}"
    );
}

#[test]
fn strings_keep_raw_bytes_and_validate_utf8_on_access() {
    let builder = Builder::new()
        .meta("s.ok", Val::str("hello"))
        .meta("s.bad", Val::bytes(&[b'h', 0xff, b'i']))
        .meta("s.arr", Val::strings(&["a", "b"]))
        .meta(
            "s.arr_bad",
            Val::Array {
                element_type: 8,
                items: vec![Val::str("ok"), Val::bytes(&[0xff, 0xfe])],
            },
        )
        .meta("s.arr_u32", Val::u32s(&[1, 2]))
        .meta("s.u32", Val::U32(7));
    let gguf = parse_minimal(&builder).expect("string metadata");
    let metadata = gguf.metadata();

    assert_eq!(metadata.get_str("s.ok").unwrap(), "hello");
    assert_eq!(metadata.get_bytes("s.ok").unwrap(), b"hello");
    // Raw bytes survive invalid UTF-8; get_str reports the encoding problem with the key.
    assert_eq!(metadata.get_bytes("s.bad").unwrap(), &[b'h', 0xff, b'i']);
    assert_eq!(metadata.get("s.bad"), Some(&Value::String(vec![b'h', 0xff, b'i'].into())));
    assert!(metadata.get("s.bad").unwrap().as_str().is_none());
    let err = expect_err(metadata.get_str("s.bad"));
    assert!(
        matches!(err.kind(), ErrorKind::InvalidUtf8 { what } if *what == "metadata string value"),
        "{err}"
    );
    assert_eq!(err.key(), Some("s.bad"));

    assert_eq!(metadata.get_string_array("s.arr").unwrap(), vec!["a", "b"]);
    let err = expect_err(metadata.get_string_array("s.arr_bad"));
    assert!(
        matches!(err.kind(), ErrorKind::InvalidUtf8 { what } if *what == "string array element"),
        "{err}"
    );
    assert_eq!(err.key(), Some("s.arr_bad"));
    assert_eq!(err.index(), Some(1));

    // Array element type mismatches.
    let err = expect_err(metadata.get_string_array("s.arr_u32"));
    assert!(
        matches!(err.kind(), ErrorKind::ArrayElementTypeMismatch { expected, found } if *expected == "string" && *found == ValueType::U32),
        "{err}"
    );
    assert_eq!(err.key(), Some("s.arr_u32"));
    assert!(err.to_string().contains("expected array of string"), "{err}");
    // Top-level type mismatches.
    let err = expect_err(metadata.get_string_array("s.u32"));
    assert!(
        matches!(err.kind(), ErrorKind::TypeMismatch { expected, found } if *expected == "array" && *found == "uint32"),
        "{err}"
    );
    let err = expect_err(metadata.get_bytes("s.u32"));
    assert!(
        matches!(err.kind(), ErrorKind::TypeMismatch { expected, found } if *expected == "string" && *found == "uint32"),
        "{err}"
    );
    let err = expect_err(metadata.get_array("s.u32"));
    assert!(
        matches!(err.kind(), ErrorKind::TypeMismatch { expected, found } if *expected == "array" && *found == "uint32"),
        "{err}"
    );
}

#[test]
fn numeric_array_getters_convert_and_report_element_errors() {
    let builder = Builder::new()
        .meta("a.u32", Val::u32s(&[1, 2, u32::MAX]))
        .meta("a.i32", Val::i32s(&[-1, 2, 3]))
        .meta("a.u64big", Val::u64s(&[u64::MAX, 1]))
        .meta("a.u64fit", Val::u64s(&[1, 2]))
        .meta("a.i64big", Val::Array {
            element_type: 11,
            items: vec![Val::I64(i64::MAX)],
        })
        .meta("a.f32", Val::f32s(&[0.5, -1.5]))
        .meta(
            "a.f64",
            Val::Array {
                element_type: 12,
                items: vec![Val::F64(0.25), Val::F64(2.0)],
            },
        )
        .meta("a.str", Val::strings(&["x"]))
        .meta("a.u8", Val::Array {
            element_type: 0,
            items: vec![Val::U8(1), Val::U8(2)],
        });
    let gguf = parse_minimal(&builder).expect("array metadata");
    let metadata = gguf.metadata();

    assert_eq!(metadata.get_u32_array("a.u32").unwrap(), vec![1, 2, u32::MAX]);
    assert_eq!(metadata.get_u64_array("a.u32").unwrap(), vec![1, 2, u64::from(u32::MAX)]);
    assert_eq!(metadata.get_u64_array("a.u64big").unwrap(), vec![u64::MAX, 1]);
    assert_eq!(metadata.get_u64_array("a.u64fit").unwrap(), vec![1, 2]);
    assert_eq!(metadata.get_u32_array("a.u64fit").unwrap(), vec![1, 2]);
    assert_eq!(metadata.get_i32_array("a.i32").unwrap(), vec![-1, 2, 3]);
    assert_eq!(metadata.get_u32_array("a.u8").unwrap(), vec![1, 2]);
    assert_eq!(metadata.get_f32_array("a.f32").unwrap(), vec![0.5, -1.5]);
    assert_eq!(metadata.get_f32_array("a.f64").unwrap(), vec![0.25, 2.0]);

    // Negative element: error names the element index.
    let err = expect_err(metadata.get_u32_array("a.i32"));
    assert!(
        matches!(err.kind(), ErrorKind::ValueOutOfRange { value, expected } if value == "-1" && *expected == "unsigned integer"),
        "{err}"
    );
    assert_eq!(err.key(), Some("a.i32"));
    assert_eq!(err.index(), Some(0));
    // Element too large for u32.
    let err = expect_err(metadata.get_u32_array("a.u64big"));
    assert!(
        matches!(err.kind(), ErrorKind::ValueOutOfRange { expected, .. } if *expected == "uint32"),
        "{err}"
    );
    assert_eq!(err.index(), Some(0));
    // get_i32 against i64::MAX is a range error, not a wrap.
    let err = expect_err(metadata.get_i32_array("a.i64big"));
    assert!(
        matches!(err.kind(), ErrorKind::ValueOutOfRange { expected, .. } if *expected == "int32"),
        "{err}"
    );
    assert_eq!(err.index(), Some(0));
    // Element type mismatches.
    let err = expect_err(metadata.get_f32_array("a.u32"));
    assert!(
        matches!(err.kind(), ErrorKind::ArrayElementTypeMismatch { expected, found } if *expected == "float" && *found == ValueType::U32),
        "{err}"
    );
    let err = expect_err(metadata.get_u32_array("a.str"));
    assert!(
        matches!(err.kind(), ErrorKind::ArrayElementTypeMismatch { expected, found } if *expected == "unsigned integer" && *found == ValueType::String),
        "{err}"
    );
    let err = expect_err(metadata.get_i32_array("a.f32"));
    assert!(
        matches!(err.kind(), ErrorKind::ArrayElementTypeMismatch { expected, found } if *expected == "integer" && *found == ValueType::F32),
        "{err}"
    );
    let err = expect_err(metadata.get_u32_array("a.nope"));
    assert!(matches!(err.kind(), ErrorKind::MissingMetadata), "{err}");
}

#[test]
fn metadata_iteration_follows_file_order() {
    let builder = Builder::new()
        .meta("z.last", Val::U32(1))
        .meta("a.first", Val::U32(2))
        .meta("m.middle", Val::U32(3));
    let gguf = parse_minimal(&builder).expect("metadata order");
    let metadata = gguf.metadata();
    let keys: Vec<&str> = metadata.keys().collect();
    assert_eq!(keys, vec!["z.last", "a.first", "m.middle"]);
    let entries: Vec<(&str, &Value)> = metadata.iter().collect();
    assert_eq!(entries.len(), 3);
    assert_eq!(entries[0].0, "z.last");
    assert_eq!(entries[2].1, &Value::U32(3));
    assert_eq!(metadata.entries().len(), 3);
    assert_eq!(metadata.entries()[1].0, "a.first");
    // Lookup is by key, not position.
    assert_eq!(metadata.get("a.first"), Some(&Value::U32(2)));
    let debug = format!("{metadata:?}");
    assert!(debug.contains("z.last"), "{debug}");
}

// ---------------------------------------------------------------------------
// Malformed metadata
// ---------------------------------------------------------------------------

#[test]
fn unknown_metadata_value_type_is_rejected_with_key_and_offset() {
    let bytes = Builder::new()
        .meta_raw(b"bad.unknown", Val::Raw {
            type_code: 99,
            payload: Vec::new(),
        })
        .build();
    let err = expect_err(Gguf::from_bytes(bytes));
    assert!(
        matches!(err.kind(), ErrorKind::UnknownValueType { value_type: 99 }),
        "{err}"
    );
    assert_eq!(err.key(), Some("bad.unknown"));
    // 24-byte header + 8-byte key length + len("bad.unknown") + 4-byte type.
    assert_eq!(err.offset(), Some(24 + 8 + 11));
}

#[test]
fn unknown_array_element_type_is_rejected() {
    let mut payload = 42u32.to_le_bytes().to_vec(); // element type 42
    payload.extend_from_slice(&0u64.to_le_bytes()); // zero elements
    let bytes = Builder::new()
        .meta("bad.array", Val::Raw {
            type_code: 9,
            payload,
        })
        .build();
    let err = expect_err(Gguf::from_bytes(bytes));
    assert!(
        matches!(err.kind(), ErrorKind::UnknownValueType { value_type: 42 }),
        "{err}"
    );
    assert_eq!(err.key(), Some("bad.array"));
    assert!(err.offset().is_some());
}

#[test]
fn invalid_bool_value_is_rejected() {
    for bad in [2u8, 3, 255] {
        let err = expect_err(parse_minimal(&Builder::new().meta(
            "b.bad",
            Val::Raw {
                type_code: 7,
                payload: vec![bad],
            },
        )));
        assert!(
            matches!(err.kind(), ErrorKind::InvalidBool { value } if *value == bad),
            "{err}"
        );
        assert_eq!(err.key(), Some("b.bad"));
        assert!(err.offset().is_some());
    }
}

#[test]
fn oversized_string_length_is_rejected_without_allocating() {
    let declared = MAX_STRING_BYTES + 1;
    let err = expect_err(parse_minimal(&Builder::new().meta(
        "s.huge",
        Val::Raw {
            type_code: 8,
            payload: declared.to_le_bytes().to_vec(),
        },
    )));
    assert!(
        matches!(err.kind(), ErrorKind::LimitExceeded { what, value, limit } if *what == "metadata string length" && *value == declared && *limit == MAX_STRING_BYTES),
        "{err}"
    );
    assert_eq!(err.key(), Some("s.huge"));
    assert!(err.offset().is_some());
}

#[test]
fn oversized_metadata_key_length_is_rejected() {
    // Key length prefix alone; the declared length exceeds the key limit.
    let mut bytes = Vec::new();
    bytes.extend_from_slice(b"GGUF");
    bytes.extend_from_slice(&3u32.to_le_bytes());
    bytes.extend_from_slice(&0u64.to_le_bytes());
    bytes.extend_from_slice(&1u64.to_le_bytes());
    bytes.extend_from_slice(&(MAX_METADATA_KEY_BYTES + 1).to_le_bytes());
    let err = expect_err(Gguf::from_bytes(bytes));
    assert!(
        matches!(err.kind(), ErrorKind::LimitExceeded { what, value, limit } if *what == "metadata key length" && *value == MAX_METADATA_KEY_BYTES + 1 && *limit == MAX_METADATA_KEY_BYTES),
        "{err}"
    );
    assert_eq!(err.offset(), Some(24));
}

#[test]
fn oversized_array_count_is_rejected() {
    let declared = MAX_ARRAY_ELEMENTS + 1;
    let mut payload = 4u32.to_le_bytes().to_vec(); // element type U32
    payload.extend_from_slice(&declared.to_le_bytes());
    let err = expect_err(parse_minimal(&Builder::new().meta(
        "a.huge",
        Val::Raw {
            type_code: 9,
            payload,
        },
    )));
    assert!(
        matches!(err.kind(), ErrorKind::LimitExceeded { what, value, limit } if *what == "array element count" && *value == declared && *limit == MAX_ARRAY_ELEMENTS),
        "{err}"
    );
    assert_eq!(err.key(), Some("a.huge"));

    // u64::MAX is caught by the limit, not by an attempt to read that many elements.
    let mut payload = 4u32.to_le_bytes().to_vec(); // element type U32
    payload.extend_from_slice(&u64::MAX.to_le_bytes());
    let err = expect_err(parse_minimal(&Builder::new().meta(
        "a.max",
        Val::Raw {
            type_code: 9,
            payload,
        },
    )));
    assert!(
        matches!(err.kind(), ErrorKind::LimitExceeded { what: "array element count", value, .. } if *value == u64::MAX),
        "{err}"
    );
}

#[test]
fn array_count_beyond_remaining_bytes_is_reported_as_truncated() {
    // Declares 1000 U8 elements but the file ends right after the element type. Built by
    // hand so the file ends exactly there (the builder would pad the data section).
    let mut bytes = Vec::new();
    bytes.extend_from_slice(b"GGUF");
    bytes.extend_from_slice(&3u32.to_le_bytes());
    bytes.extend_from_slice(&0u64.to_le_bytes()); // tensor_count
    bytes.extend_from_slice(&1u64.to_le_bytes()); // metadata_kv_count
    bytes.extend_from_slice(&7u64.to_le_bytes()); // key length
    bytes.extend_from_slice(b"a.short");
    bytes.extend_from_slice(&9u32.to_le_bytes()); // value type ARRAY
    bytes.extend_from_slice(&0u32.to_le_bytes()); // element type U8
    bytes.extend_from_slice(&1000u64.to_le_bytes()); // element count
    let err = expect_err(Gguf::from_bytes(&bytes));
    assert!(
        matches!(err.kind(), ErrorKind::Truncated { needed: 1000, available: 0 }),
        "{err}"
    );
    assert_eq!(err.key(), Some("a.short"));
    assert_eq!(err.offset(), Some(55), "offset where the first element would be");
}

#[test]
fn array_nesting_depth_is_limited() {
    fn nested(levels: usize) -> Val {
        let mut value = Val::u32s(&[1, 2]);
        for _ in 0..levels {
            value = Val::nested(vec![value]);
        }
        value
    }

    // 31 wrappers + the innermost array = depth 31, which is accepted.
    let gguf = parse_minimal(&Builder::new().meta("deep.ok", nested(31))).expect("depth 31");
    let mut value = gguf.metadata().get("deep.ok").unwrap();
    for _ in 0..31 {
        value = value.as_array().unwrap().get(0).unwrap();
    }
    assert_eq!(
        value.as_array().unwrap().values(),
        &[Value::U32(1), Value::U32(2)]
    );

    // 32 wrappers = depth 32, which exceeds MAX_ARRAY_DEPTH.
    let err = expect_err(parse_minimal(&Builder::new().meta("deep.bad", nested(32))));
    assert!(
        matches!(err.kind(), ErrorKind::LimitExceeded { what, limit, .. } if *what == "array nesting depth" && *limit == 32),
        "{err}"
    );
    assert_eq!(err.key(), Some("deep.bad"));
    assert!(err.offset().is_some());
}

#[test]
fn duplicate_metadata_keys_are_rejected() {
    let bytes = Builder::new()
        .meta("dup.key", Val::U32(1))
        .meta("other.key", Val::U32(2))
        .meta("dup.key", Val::U32(3))
        .build();
    let err = expect_err(Gguf::from_bytes(bytes));
    assert!(matches!(err.kind(), ErrorKind::DuplicateMetadataKey), "{err}");
    assert_eq!(err.key(), Some("dup.key"));
    assert!(err.offset().is_some());
    let message = err.to_string();
    assert!(message.contains("duplicate metadata key"), "{message}");
    assert!(message.contains("dup.key"), "{message}");
    assert!(message.contains("byte offset"), "{message}");
}

#[test]
fn empty_and_non_utf8_metadata_keys_are_rejected() {
    let err = expect_err(parse_minimal(
        &Builder::new().meta_raw(b"", Val::U32(1)),
    ));
    assert!(
        matches!(err.kind(), ErrorKind::InvalidMetadataKey { .. }),
        "{err}"
    );
    assert!(err.offset().is_some());

    let err = expect_err(parse_minimal(
        &Builder::new().meta_raw(&[b'k', 0xff], Val::U32(1)),
    ));
    assert!(
        matches!(err.kind(), ErrorKind::InvalidUtf8 { what } if *what == "metadata key"),
        "{err}"
    );
    assert!(err.offset().is_some());
}

#[test]
fn duplicate_keys_with_invalid_values_still_report_the_value_error() {
    // The first key is parsed fully (and fails) before any duplicate check could happen.
    let err = expect_err(parse_minimal(
        &Builder::new()
            .meta("dup", Val::U32(1))
            .meta("dup", Val::Raw {
                type_code: 99,
                payload: Vec::new(),
            }),
    ));
    assert!(
        matches!(err.kind(), ErrorKind::UnknownValueType { value_type: 99 }),
        "{err}"
    );
    assert_eq!(err.key(), Some("dup"));
}

// ---------------------------------------------------------------------------
// Alignment
// ---------------------------------------------------------------------------

#[test]
fn alignment_defaults_to_32_when_the_key_is_absent() {
    let gguf = parse_minimal(&Builder::new()).expect("default alignment");
    assert_eq!(gguf.alignment(), 32);
    assert!(!gguf.metadata().contains_key("general.alignment"));
}

#[test]
fn alignment_zero_or_non_power_of_two_is_rejected() {
    for bad in [0u32, 3, 24, 48, 100] {
        let err = expect_err(parse_minimal(
            &Builder::new().alignment_key(Val::U32(bad)),
        ));
        assert!(
            matches!(err.kind(), ErrorKind::InvalidAlignment { alignment } if *alignment == u64::from(bad)),
            "alignment {bad}: {err}"
        );
        assert_eq!(err.key(), Some("general.alignment"));
    }
}

#[test]
fn oversized_alignment_is_rejected() {
    let too_big = (MAX_ALIGNMENT * 2) as u32;
    let err = expect_err(parse_minimal(
        &Builder::new().alignment_key(Val::U32(too_big)),
    ));
    assert!(
        matches!(err.kind(), ErrorKind::LimitExceeded { what, value, limit } if *what == "general.alignment" && *value == u64::from(too_big) && *limit == MAX_ALIGNMENT),
        "{err}"
    );
    assert_eq!(err.key(), Some("general.alignment"));
}

#[test]
fn alignment_with_the_wrong_type_is_a_type_error() {
    let err = expect_err(parse_minimal(
        &Builder::new().alignment_key(Val::str("32")),
    ));
    assert!(
        matches!(err.kind(), ErrorKind::TypeMismatch { expected, found } if *expected == "unsigned integer" && *found == "string"),
        "{err}"
    );
    assert_eq!(err.key(), Some("general.alignment"));
}

#[test]
fn alignment_accepts_any_integer_width() {
    // general.alignment stored as uint64: widened by the getter.
    let builder = Builder::new()
        .alignment(64)
        .alignment_key(Val::U64(64))
        .tensor(TensorSpec::new("w", &[4], 0, f32_data(&[1.0, 2.0, 3.0, 4.0])));
    // The layout is 64; the key itself is stored as uint64 instead of the usual uint32.
    let mut gguf = parse_minimal(&builder).expect("uint64 alignment");
    assert_eq!(gguf.alignment(), 64);
    assert!(gguf.data_offset().is_multiple_of(64));
    assert_eq!(gguf.read_tensor_f32("w").unwrap(), vec![1.0, 2.0, 3.0, 4.0]);
}

#[test]
fn custom_alignments_are_honoured() {
    for alignment in [8u64, 16, 64, 128, 256] {
        let builder = Builder::new()
            .alignment(alignment)
            .meta("general.architecture", Val::str("llama"))
            .tensor(TensorSpec::new("a", &[4], 0, f32_data(&[1.0, 2.0, 3.0, 4.0])))
            .tensor(TensorSpec::new("b", &[32], 2, sample_q4_0_data()))
            .tensor(TensorSpec::new("c", &[4], 1, f16_bits_data(&[0x3c00, 0x4000, 0xc000, 0x8000])));
        let mut gguf = parse_minimal(&builder).unwrap_or_else(|err| panic!("alignment {alignment}: {err}"));
        assert_eq!(gguf.alignment(), alignment);
        assert!(gguf.data_offset().is_multiple_of(alignment), "alignment {alignment}");
        for tensor in gguf.tensor_infos() {
            assert!(
                tensor.offset.is_multiple_of(alignment),
                "tensor {} offset {} not aligned to {alignment}",
                tensor.name,
                tensor.offset
            );
            assert!(tensor.absolute_offset.is_multiple_of(alignment));
        }
        assert_eq!(gguf.read_tensor_f32("a").unwrap(), vec![1.0, 2.0, 3.0, 4.0]);
        assert_eq!(gguf.read_tensor_f32("b").unwrap(), common::sample_q4_0_expected());
        assert_eq!(gguf.read_tensor_f32("c").unwrap(), vec![1.0, 2.0, -2.0, 0.0]);
    }
}

// ---------------------------------------------------------------------------
// File-backed access
// ---------------------------------------------------------------------------

#[test]
fn open_reads_a_file_from_disk_and_reports_the_path_on_failure() {
    let bytes = sample_file();
    let path = common::write_temp("parse_open.gguf", &bytes);
    let mut gguf = Gguf::open(&path).expect("open file-backed gguf");
    assert_eq!(gguf.file_len(), bytes.len() as u64);
    assert_eq!(gguf.tensor_count(), 2);
    assert_eq!(
        gguf.read_tensor_f32("a.weight").unwrap(),
        vec![1.0, -2.0, 0.5, 3.0]
    );
    let raw = gguf.read_tensor_raw("b.weight").unwrap();
    assert_eq!(raw, sample_q4_0_data());
    assert_eq!(gguf.read_tensor_f32("b.weight").unwrap(), common::sample_q4_0_expected());

    let missing = common::temp_dir().join("definitely_missing_model.gguf");
    let err = expect_err(Gguf::open(&missing));
    match err.kind() {
        ErrorKind::Io { path: Some(path), source } => {
            assert_eq!(path, &missing);
            assert_eq!(source.kind(), std::io::ErrorKind::NotFound);
        }
        other => panic!("expected Io with path, got {other}"),
    }
    assert!(std::error::Error::source(&err).is_some());
    assert!(
        err.to_string().contains("definitely_missing_model.gguf"),
        "{err}"
    );

    // A file with bad magic also works through `open`.
    let bad = common::write_temp("parse_bad_magic.gguf", b"NOTGGUF-and-more-bytes-here");
    let err = expect_err(Gguf::open(&bad));
    assert!(matches!(err.kind(), ErrorKind::BadMagic { .. }), "{err}");
}
