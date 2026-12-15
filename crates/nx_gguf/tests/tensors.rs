//! Tensor directory validation and on-demand tensor reads.

mod common;

use common::{
    Builder, TensorSpec, Val, f16_bits_data, f32_data, q8_0_block, sample_q4_0_data,
    sample_q4_0_expected, sample_q8_0_data, sample_q8_0_expected, standard_model,
};
use nx_gguf::{Error, ErrorKind, Gguf, GgmlType, Result};

fn expect_err<T: std::fmt::Debug>(result: Result<T>) -> Error {
    result.expect_err("expected an error")
}

/// Builds the standard synthetic model with one tensor per supported type.
fn supported_types_file() -> Vec<u8> {
    standard_model()
        .tensor(TensorSpec::new(
            "f32.weight",
            &[4],
            0,
            f32_data(&[1.0, -2.5, 0.0, 3.5]),
        ))
        .tensor(TensorSpec::new(
            "f16.weight",
            &[6],
            1,
            f16_bits_data(&[0x3c00, 0xc000, 0x3555, 0x0001, 0x7bff, 0x8000]),
        ))
        .tensor(TensorSpec::new("q4.weight", &[32], 2, sample_q4_0_data()))
        .tensor(TensorSpec::new("q8.weight", &[32], 8, sample_q8_0_data()))
        .build()
}

// ---------------------------------------------------------------------------
// End-to-end reads
// ---------------------------------------------------------------------------

#[test]
fn reads_every_supported_tensor_type_end_to_end() {
    let mut gguf = Gguf::from_bytes(supported_types_file()).expect("valid model");

    // The model helper can be used before mutable tensor reads; its borrow ends with the
    // owned hyperparams value.
    let hp = gguf.model().expect("model").hyperparams().expect("hyperparams");
    assert_eq!(hp.embedding_length, 64);
    let names: Vec<&str> = gguf.tensor_infos().iter().map(|t| t.name.as_str()).collect();
    assert_eq!(names, vec!["f32.weight", "f16.weight", "q4.weight", "q8.weight"]);
    assert_eq!(gguf.tensor_count(), 4);

    // F32: values are returned bit-for-bit.
    let f32_values = gguf.read_tensor_f32("f32.weight").unwrap();
    assert_eq!(f32_values, vec![1.0, -2.5, 0.0, 3.5]);

    // F16: 1.0, -2.0, 0.333251953125, 2^-24, 65504.0, -0.0.
    let f16_values = gguf.read_tensor_f32("f16.weight").unwrap();
    assert_eq!(
        f16_values,
        vec![
            1.0,
            -2.0,
            0.333_251_953_125,
            2.0f32.powi(-24),
            65504.0,
            -0.0
        ]
    );
    assert!(f16_values[5].is_sign_negative());

    // Q4_0 and Q8_0: hand-computed expectations (see tests/dequant.rs).
    assert_eq!(gguf.read_tensor_f32("q4.weight").unwrap(), sample_q4_0_expected());
    assert_eq!(gguf.read_tensor_f32("q8.weight").unwrap(), sample_q8_0_expected());

    // Output length always equals the logical element count, not the byte count.
    for name in ["f32.weight", "f16.weight", "q4.weight", "q8.weight"] {
        // `TensorInfo` borrows from the reader, so copy what is needed before the mutable
        // tensor read (or clone the info).
        let (n_elements, product) = {
            let info = gguf.tensor(name).unwrap();
            (info.n_elements, info.dims.iter().product::<u64>())
        };
        let values = gguf.read_tensor_f32(name).unwrap();
        assert_eq!(values.len() as u64, n_elements, "{name}");
        assert_eq!(values.len() as u64, product, "{name}");
    }
}

#[test]
fn raw_reads_return_exactly_the_stored_bytes() {
    let mut gguf = Gguf::from_bytes(supported_types_file()).expect("valid model");
    assert_eq!(
        gguf.read_tensor_raw("f32.weight").unwrap(),
        f32_data(&[1.0, -2.5, 0.0, 3.5])
    );
    assert_eq!(
        gguf.read_tensor_raw("f16.weight").unwrap(),
        f16_bits_data(&[0x3c00, 0xc000, 0x3555, 0x0001, 0x7bff, 0x8000])
    );
    let q4_raw = gguf.read_tensor_raw("q4.weight").unwrap();
    assert_eq!(q4_raw, sample_q4_0_data());
    assert_eq!(q4_raw.len(), 18, "raw Q4_0 stays quantized");
    assert_eq!(gguf.read_tensor_raw("q8.weight").unwrap(), sample_q8_0_data());
    // Raw reads do not disturb later dequantizing reads and vice versa.
    assert_eq!(gguf.read_tensor_f32("q4.weight").unwrap(), sample_q4_0_expected());
    assert_eq!(gguf.read_tensor_raw("q4.weight").unwrap(), sample_q4_0_data());
    // Each call returns a fresh buffer.
    let mut first = gguf.read_tensor_raw("q4.weight").unwrap();
    first[0] ^= 0xff;
    assert_eq!(gguf.read_tensor_raw("q4.weight").unwrap(), sample_q4_0_data());
}

#[test]
fn reads_by_index_match_reads_by_name() {
    let mut gguf = Gguf::from_bytes(supported_types_file()).expect("valid model");
    let by_name_f32 = gguf.read_tensor_f32("f16.weight").unwrap();
    let by_name_raw = gguf.read_tensor_raw("q8.weight").unwrap();
    assert_eq!(gguf.read_tensor_f32_at(1).unwrap(), by_name_f32);
    assert_eq!(gguf.read_tensor_raw_at(3).unwrap(), by_name_raw);
    assert_eq!(gguf.read_tensor_f32_at(2).unwrap(), sample_q4_0_expected());
    assert_eq!(gguf.read_tensor_raw_at(0).unwrap(), f32_data(&[1.0, -2.5, 0.0, 3.5]));
    assert_eq!(gguf.tensor_info_at(1).unwrap().name, "f16.weight");
    assert_eq!(gguf.tensor("f16.weight").unwrap().name, "f16.weight");
    assert_eq!(gguf.tensor_info("f16.weight").unwrap().name, "f16.weight");
    assert!(gguf.tensor_info("nope").is_none());
}

#[test]
fn tensor_infos_preserve_dims_types_sizes_and_offsets() {
    let builder = Builder::new()
        .meta("general.architecture", Val::str("llama"))
        // a: 4 x 8 F32 = 32 elems, 128 bytes, at offset 0.
        .tensor(TensorSpec::new("a", &[4, 8], 0, vec![0u8; 128]))
        // b: 8 x 4 F16 = 32 elems, 64 bytes, at offset 128 (already 32-aligned).
        .tensor(TensorSpec::new("b", &[8, 4], 1, vec![0u8; 64]))
        // c: 64 x 4 Q4_0 = 256 elems, 8 blocks * 18 = 144 bytes, at offset 192.
        .tensor(TensorSpec::new("c", &[64, 4], 2, vec![0u8; 144]))
        // d: 32 x 2 Q8_0 = 64 elems, 2 blocks * 34 = 68 bytes, at offset align(336, 32) = 352.
        .tensor(TensorSpec::new("d", &[32, 2], 8, vec![0u8; 68]));
    let gguf = Gguf::from_bytes(builder.build()).expect("valid tensor infos");
    let infos = gguf.tensor_infos();
    assert_eq!(infos.len(), 4);

    // dims stay in GGUF order: dims[0] is ne[0] (fastest varying).
    assert_eq!(infos[0].dims, vec![4, 8]);
    assert_eq!(infos[0].n_dims(), 2);
    assert_eq!(infos[0].n_elements, 32);
    assert_eq!(infos[0].ggml_type, GgmlType::F32);
    assert_eq!(infos[0].byte_len, 128);
    assert_eq!(infos[0].offset, 0);
    assert!(infos[0].is_dequantizable());

    assert_eq!(infos[1].dims, vec![8, 4]);
    assert_eq!(infos[1].n_elements, 32);
    assert_eq!(infos[1].ggml_type, GgmlType::F16);
    assert_eq!(infos[1].byte_len, 64);
    assert_eq!(infos[1].offset, 128);

    assert_eq!(infos[2].dims, vec![64, 4]);
    assert_eq!(infos[2].n_elements, 256);
    assert_eq!(infos[2].ggml_type, GgmlType::Q4_0);
    assert_eq!(infos[2].byte_len, 144);
    assert_eq!(infos[2].offset, 192);

    assert_eq!(infos[3].dims, vec![32, 2]);
    assert_eq!(infos[3].n_elements, 64);
    assert_eq!(infos[3].ggml_type, GgmlType::Q8_0);
    assert_eq!(infos[3].byte_len, 68);
    assert_eq!(infos[3].offset, 352);

    // absolute_offset is relative to the file; offset stays relative to the data section.
    for info in infos {
        assert_eq!(info.absolute_offset, gguf.data_offset() + info.offset);
        assert!(info.absolute_offset + info.byte_len <= gguf.file_len(), "{}", info.name);
        assert!(info.absolute_offset.is_multiple_of(32));
    }
    assert_eq!(infos[0].absolute_offset, gguf.data_offset());
}

#[test]
fn multi_chunk_dequantization_stays_block_aligned() {
    // The reader streams tensors in ~1 MiB chunks of raw data. 30845 Q8_0 blocks = 1,048,730
    // raw bytes, so the read spans two chunks (30840 + 5 blocks) and must not lose or
    // misalign a block at the boundary.
    let block = q8_0_block(0x3800, [1i8; 32]); // d = 0.5, every q = 1 -> every value 0.5
    let block_count = 30_845usize;
    let mut data = Vec::with_capacity(block_count * 34);
    for _ in 0..block_count {
        data.extend_from_slice(&block);
    }
    assert!(data.len() > (1 << 20), "must exceed one chunk ({} bytes)", data.len());
    let n_elements = (block_count * 32) as u64;
    let bytes = Builder::new()
        .tensor(TensorSpec::new("big.q8", &[n_elements], 8, data))
        .build();

    let mut gguf = Gguf::from_bytes(bytes).expect("multi-chunk model");
    let info = gguf.tensor("big.q8").unwrap();
    assert_eq!(info.n_elements, n_elements);
    assert_eq!(info.byte_len, (block_count * 34) as u64);

    let values = gguf.read_tensor_f32("big.q8").expect("dequantize multi-chunk tensor");
    assert_eq!(values.len() as u64, n_elements);
    assert!(values.iter().all(|&value| value == 0.5), "chunk boundary corrupted values");
    // Sanity-check positions around the first chunk boundary (30840 blocks * 32 values).
    let boundary = 30_840 * 32;
    for index in [0, 1, boundary - 1, boundary, boundary + 1, values.len() - 1] {
        assert_eq!(values[index], 0.5, "index {index}");
    }
}

// ---------------------------------------------------------------------------
// Unsupported-but-known tensor types
// ---------------------------------------------------------------------------

#[test]
fn known_unsupported_tensor_types_parse_and_read_raw_but_not_f32() {
    // (ggml code, name, n_elements, bytes)
    let cases: [(u32, &str, u64, usize); 6] = [
        (12, "Q4_K", 256, 144),
        (14, "Q6_K", 256, 210),
        (10, "Q2_K", 256, 84),
        (20, "IQ4_NL", 32, 18),
        (30, "BF16", 8, 16),
        (26, "I32", 8, 32),
    ];
    for (code, expected_name, n_elements, bytes_len) in cases {
        let payload: Vec<u8> = (0..bytes_len).map(|i| (i % 251) as u8).collect();
        let builder = Builder::new()
            .meta("general.architecture", Val::str("llama"))
            .tensor(TensorSpec::new("w", &[n_elements], code, payload.clone()));
        let mut gguf = Gguf::from_bytes(builder.build())
            .unwrap_or_else(|err| panic!("{expected_name} should parse: {err}"));
        let info = gguf.tensor("w").unwrap().clone();
        assert_eq!(info.ggml_type.name(), expected_name);
        assert_eq!(info.ggml_type.code(), code);
        assert_eq!(info.n_elements, n_elements);
        assert_eq!(info.byte_len, bytes_len as u64);
        assert!(!info.is_dequantizable());
        assert!(!info.ggml_type.is_dequantizable());
        // Raw bytes remain available for a future GPU kernel.
        assert_eq!(gguf.read_tensor_raw("w").unwrap(), payload);
        // Dequantization fails cleanly with the tensor and type in context.
        let err = expect_err(gguf.read_tensor_f32("w"));
        assert!(
            matches!(err.kind(), ErrorKind::UnsupportedDequantization { ggml_type } if ggml_type.name() == expected_name),
            "{err}"
        );
        assert_eq!(err.tensor(), Some("w"));
        assert_eq!(err.offset(), Some(info.absolute_offset));
        let message = err.to_string();
        assert!(message.contains(expected_name), "{message}");
        assert!(message.contains("only F32, F16, Q4_0 and Q8_0"), "{message}");
    }
}

// ---------------------------------------------------------------------------
// Invalid tensor infos
// ---------------------------------------------------------------------------

#[test]
fn tensor_element_count_must_be_a_multiple_of_the_block_size() {
    let builder = Builder::new().tensor(TensorSpec::new("bad.q4", &[33], 2, vec![0u8; 18]));
    let err = expect_err(Gguf::from_bytes(builder.build()));
    assert!(
        matches!(
            err.kind(),
            ErrorKind::TensorSizeNotBlockMultiple {
                n_elements: 33,
                block_size: 32
            }
        ),
        "{err}"
    );
    assert_eq!(err.tensor(), Some("bad.q4"));
    assert!(err.offset().is_some());
    // The same total element count in a 2-D shape is also rejected when ne[0] is bad.
    let builder = Builder::new().tensor(TensorSpec::new("bad.q8", &[33], 8, vec![0u8; 34]));
    let err = expect_err(Gguf::from_bytes(builder.build()));
    assert!(matches!(
        err.kind(),
        ErrorKind::TensorSizeNotBlockMultiple {
            n_elements: 33,
            block_size: 32
        }
    ));
}

#[test]
fn tensor_row_length_must_be_a_multiple_of_the_block_size() {
    // 33 x 32 = 1056 elements is a multiple of 32, but ne[0] = 33 is not: blocks would
    // have to cross a row boundary, which ggml layouts never do.
    let builder = Builder::new().tensor(TensorSpec::new("bad.row", &[33, 32], 2, vec![0u8; 594]));
    let err = expect_err(Gguf::from_bytes(builder.build()));
    assert!(
        matches!(
            err.kind(),
            ErrorKind::TensorRowNotBlockMultiple {
                row_len: 33,
                block_size: 32
            }
        ),
        "{err}"
    );
    assert_eq!(err.tensor(), Some("bad.row"));
    let message = err.to_string();
    assert!(message.contains("row length 33"), "{message}");
    assert!(message.contains("ne[0]"), "{message}");

    // A 2-D tensor with a valid row length is accepted.
    let builder = Builder::new()
        .tensor(TensorSpec::new("ok.row", &[64, 4], 2, vec![0u8; 144]));
    let gguf = Gguf::from_bytes(builder.build()).expect("64 x 4 Q4_0");
    let info = gguf.tensor("ok.row").unwrap();
    assert_eq!(info.n_elements, 256);
    assert_eq!(info.byte_len, 144);
}

#[test]
fn unknown_and_removed_ggml_type_codes_are_rejected() {
    for code in [4u32, 5, 31, 32, 33, 36, 37, 38, 44, 100, 999, u32::MAX] {
        let builder = Builder::new().tensor(TensorSpec::new("bad.type", &[4], code, vec![0u8; 16]));
        let err = expect_err(Gguf::from_bytes(builder.build()));
        assert!(
            matches!(err.kind(), ErrorKind::UnknownTensorType { ggml_type } if *ggml_type == code),
            "code {code}: {err}"
        );
        assert_eq!(err.tensor(), Some("bad.type"));
        assert!(err.offset().is_some());
        let message = err.to_string();
        assert!(message.contains("unknown ggml tensor type"), "{message}");
        assert!(message.contains(&code.to_string()), "{message}");
    }
}

#[test]
fn tensor_dimension_count_must_be_between_one_and_four() {
    for n_dims in [0u32, 5, 8, u32::MAX] {
        let builder = Builder::new().tensor(
            TensorSpec::new("bad.dims", &[4], 0, vec![0u8; 16]).n_dims_override(n_dims),
        );
        let err = expect_err(Gguf::from_bytes(builder.build()));
        assert!(
            matches!(err.kind(), ErrorKind::InvalidTensorDims { n_dims: n } if *n == n_dims),
            "n_dims {n_dims}: {err}"
        );
        assert_eq!(err.tensor(), Some("bad.dims"));
        assert!(err.offset().is_some());
    }
}

#[test]
fn zero_tensor_dimensions_are_rejected() {
    // dims = [4, 0]: the second dimension is zero.
    let builder = Builder::new().tensor(TensorSpec::new("zero.inner", &[4, 0], 0, vec![0u8; 64]));
    let err = expect_err(Gguf::from_bytes(builder.build()));
    assert!(
        matches!(err.kind(), ErrorKind::ZeroTensorDimension { dim: 1 }),
        "{err}"
    );
    assert_eq!(err.tensor(), Some("zero.inner"));
    // dims = [0, 4]: the fastest dimension is zero.
    let builder = Builder::new().tensor(TensorSpec::new("zero.outer", &[0, 4], 0, vec![0u8; 64]));
    let err = expect_err(Gguf::from_bytes(builder.build()));
    assert!(
        matches!(err.kind(), ErrorKind::ZeroTensorDimension { dim: 0 }),
        "{err}"
    );
    assert_eq!(err.tensor(), Some("zero.outer"));
    assert!(err.offset().is_some());
}

#[test]
fn tensor_element_count_overflow_is_rejected() {
    let builder = Builder::new().tensor(TensorSpec::new(
        "overflow",
        &[u64::MAX, 2],
        0,
        vec![0u8; 16],
    ));
    let err = expect_err(Gguf::from_bytes(builder.build()));
    assert!(matches!(err.kind(), ErrorKind::TensorDimensionOverflow), "{err}");
    assert_eq!(err.tensor(), Some("overflow"));
    assert!(err.offset().is_some());
    let message = err.to_string();
    assert!(message.contains("overflows u64"), "{message}");
}

#[test]
fn tensor_offsets_must_be_aligned_to_general_alignment() {
    let builder = Builder::new().tensor(
        TensorSpec::new("misaligned", &[4], 0, vec![0u8; 16]).offset_override(4),
    );
    let err = expect_err(Gguf::from_bytes(builder.build()));
    assert!(
        matches!(
            err.kind(),
            ErrorKind::TensorOffsetUnaligned {
                offset: 4,
                alignment: 32
            }
        ),
        "{err}"
    );
    assert_eq!(err.tensor(), Some("misaligned"));
    assert!(err.offset().is_some());
    let message = err.to_string();
    assert!(message.contains("offset 4"), "{message}");
    assert!(message.contains("alignment 32"), "{message}");

    // With a 64-byte alignment, offset 32 is unaligned while 64 is fine.
    let builder = Builder::new()
        .alignment(64)
        .tensor(TensorSpec::new("bad", &[4], 0, vec![0u8; 16]).offset_override(32));
    let err = expect_err(Gguf::from_bytes(builder.build()));
    assert!(
        matches!(
            err.kind(),
            ErrorKind::TensorOffsetUnaligned {
                offset: 32,
                alignment: 64
            }
        ),
        "{err}"
    );
}

#[test]
fn tensor_data_must_fit_inside_the_data_section() {
    // One 18-byte Q4_0 tensor at offset 0; its data section is exactly 18 bytes. Claiming
    // offset 32 (aligned, but past the end) must fail.
    let builder = Builder::new().tensor(
        TensorSpec::new("oob", &[32], 2, vec![0u8; 18]).offset_override(32),
    );
    let err = expect_err(Gguf::from_bytes(builder.build()));
    assert!(
        matches!(
            err.kind(),
            ErrorKind::TensorOutOfBounds {
                offset: 32,
                len: 18,
                data_len: 18
            }
        ),
        "{err}"
    );
    assert_eq!(err.tensor(), Some("oob"));
    assert!(err.offset().is_some());
    let message = err.to_string();
    assert!(message.contains("exceeds the 18-byte data section"), "{message}");
    assert!(message.contains("tensor \"oob\""), "{message}");
}

#[test]
fn tensor_offset_arithmetic_overflow_is_rejected() {
    // u64::MAX - 31 is aligned to 32 but offset + byte_len overflows u64.
    let huge = u64::MAX - 31;
    assert!(huge.is_multiple_of(32));
    let builder = Builder::new().tensor(
        TensorSpec::new("overflow", &[32], 2, vec![0u8; 18]).offset_override(huge),
    );
    let err = expect_err(Gguf::from_bytes(builder.build()));
    assert!(
        matches!(
            err.kind(),
            ErrorKind::TensorOutOfBounds {
                offset,
                len: 18,
                data_len: 18
            } if *offset == huge
        ),
        "{err}"
    );
    assert_eq!(err.tensor(), Some("overflow"));
    // The absolute file offset would overflow too, so no offset is attached.
    assert_eq!(err.offset(), None);
}

#[test]
fn overlapping_tensor_data_ranges_are_rejected() {
    // a: 64 bytes at offset 0. b: 16 bytes at its natural offset 64, but claimed at 32.
    // Both ranges are inside the 80-byte data section; they overlap in [32, 64).
    let builder = Builder::new()
        .tensor(TensorSpec::new("a.first", &[16], 0, vec![0u8; 64]))
        .tensor(TensorSpec::new("b.second", &[4], 0, vec![0u8; 16]).offset_override(32));
    let err = expect_err(Gguf::from_bytes(builder.build()));
    assert!(
        matches!(
            err.kind(),
            ErrorKind::TensorOverlap {
                first,
                first_end: 64,
                second,
                second_offset: 32
            } if first == "a.first" && second == "b.second"
        ),
        "{err}"
    );
    assert!(err.offset().is_some());
    let message = err.to_string();
    assert!(message.contains("overlaps"), "{message}");
    assert!(message.contains("a.first"), "{message}");
    assert!(message.contains("b.second"), "{message}");

    // Adjacent tensors (no gap needed) are fine: a ends where b starts.
    let builder = Builder::new()
        .alignment(64)
        .tensor(TensorSpec::new("a", &[16], 0, vec![0u8; 64]))
        .tensor(TensorSpec::new("b", &[16], 0, vec![0u8; 64]));
    let gguf = Gguf::from_bytes(builder.build()).expect("adjacent tensors");
    assert_eq!(gguf.tensor_infos()[0].offset, 0);
    assert_eq!(gguf.tensor_infos()[1].offset, 64);
}

#[test]
fn duplicate_tensor_names_are_rejected() {
    let builder = Builder::new()
        .tensor(TensorSpec::new("dup.weight", &[4], 0, vec![0u8; 16]))
        .tensor(TensorSpec::new("other.weight", &[4], 0, vec![0u8; 16]))
        .tensor(TensorSpec::new("dup.weight", &[4], 0, vec![0u8; 16]));
    let err = expect_err(Gguf::from_bytes(builder.build()));
    assert!(matches!(err.kind(), ErrorKind::DuplicateTensorName), "{err}");
    assert_eq!(err.tensor(), Some("dup.weight"));
    assert!(err.offset().is_some());
    let message = err.to_string();
    assert!(message.contains("duplicate tensor name"), "{message}");
    assert!(message.contains("dup.weight"), "{message}");
}

#[test]
fn empty_and_non_utf8_tensor_names_are_rejected() {
    let builder = Builder::new().tensor(TensorSpec::new("", &[4], 0, vec![0u8; 16]));
    let err = expect_err(Gguf::from_bytes(builder.build()));
    assert!(
        matches!(err.kind(), ErrorKind::InvalidTensorName { .. }),
        "{err}"
    );
    assert!(err.offset().is_some());

    let builder = Builder::new().tensor(
        TensorSpec::new("x", &[4], 0, vec![0u8; 16]).raw_name(&[b'w', 0xff]),
    );
    let err = expect_err(Gguf::from_bytes(builder.build()));
    assert!(
        matches!(err.kind(), ErrorKind::InvalidUtf8 { what } if *what == "tensor name"),
        "{err}"
    );
    assert!(err.offset().is_some());
}

#[test]
fn tensor_lookup_errors_are_structured() {
    let mut gguf = Gguf::from_bytes(supported_types_file()).expect("valid model");
    let err = expect_err(gguf.tensor("missing.weight"));
    assert!(matches!(err.kind(), ErrorKind::TensorNotFound), "{err}");
    assert_eq!(err.tensor(), Some("missing.weight"));
    assert!(err.to_string().contains("tensor not found"), "{err}");

    let err = expect_err(gguf.read_tensor_raw("missing.weight"));
    assert!(matches!(err.kind(), ErrorKind::TensorNotFound), "{err}");
    assert_eq!(err.tensor(), Some("missing.weight"));

    let err = expect_err(gguf.read_tensor_f32("missing.weight"));
    assert!(matches!(err.kind(), ErrorKind::TensorNotFound), "{err}");
    assert_eq!(err.tensor(), Some("missing.weight"));

    for (err, expected_index) in [
        (expect_err(gguf.tensor_info_at(99)), 99usize),
        (expect_err(gguf.read_tensor_raw_at(99)), 99),
        (expect_err(gguf.read_tensor_f32_at(99)), 99),
    ] {
        assert!(
            matches!(
                err.kind(),
                ErrorKind::TensorIndexOutOfBounds { index, count } if *index == expected_index && *count == 4
            ),
            "{err}"
        );
    }
    // Index == len is out of bounds; the last valid index works.
    let err = expect_err(gguf.tensor_info_at(4));
    assert!(matches!(err.kind(), ErrorKind::TensorIndexOutOfBounds { index: 4, count: 4 }), "{err}");
    assert!(gguf.tensor_info_at(3).is_ok());
}

#[test]
fn tensor_name_length_is_bounded() {
    // 256 bytes is the documented limit; 257 is rejected before any allocation.
    let ok_name = "n".repeat(256);
    let builder = Builder::new().tensor(TensorSpec::new(&ok_name, &[4], 0, vec![0u8; 16]));
    let gguf = Gguf::from_bytes(builder.build()).expect("256-byte tensor name");
    assert_eq!(gguf.tensor_infos()[0].name.len(), 256);

    let long_name = "n".repeat(257);
    let builder = Builder::new().tensor(TensorSpec::new(&long_name, &[4], 0, vec![0u8; 16]));
    let err = expect_err(Gguf::from_bytes(builder.build()));
    assert!(
        matches!(
            err.kind(),
            ErrorKind::LimitExceeded {
                what: "tensor name length",
                value: 257,
                limit: 256
            }
        ),
        "{err}"
    );
    assert!(err.offset().is_some());
}
