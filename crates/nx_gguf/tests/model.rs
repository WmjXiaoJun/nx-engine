//! Tests for the architecture-aware hyperparameter helper and the tokenizer metadata helper.

mod common;

use common::{Builder, Val, standard_model};
use nx_gguf::{
    DEFAULT_ROPE_FREQ_BASE, Error, ErrorKind, Gguf, ModelHyperparams, Result, Value,
};

fn load(builder: &Builder) -> Gguf<std::io::Cursor<Vec<u8>>> {
    Gguf::from_bytes(builder.build())
        .unwrap_or_else(|err| panic!("synthetic GGUF failed to parse: {err}"))
}

fn expect_err<T: std::fmt::Debug>(result: Result<T>) -> Error {
    result.expect_err("expected an error")
}

/// The four keys `hyperparams()` requires, plus `general.architecture`.
fn base_llama() -> Builder {
    Builder::new()
        .meta("general.architecture", Val::str("llama"))
        .meta("llama.context_length", Val::U32(128))
        .meta("llama.embedding_length", Val::U32(64))
        .meta("llama.block_count", Val::U32(2))
        .meta("llama.attention.head_count", Val::U32(4))
}

fn llama_with(overrides: &[(&str, Val)]) -> Builder {
    let mut builder = base_llama();
    for (key, value) in overrides {
        builder = builder.set_meta(key, value.clone());
    }
    builder
}

// ---------------------------------------------------------------------------
// ModelMetadata
// ---------------------------------------------------------------------------

#[test]
fn model_helper_reads_common_hyperparameters() {
    let gguf = load(&standard_model());
    let model = gguf.model().expect("general.architecture present");

    assert_eq!(model.architecture(), "llama");
    assert_eq!(model.name().unwrap(), Some("nx_gguf synthetic"));
    assert_eq!(model.context_length().unwrap(), 512);
    assert_eq!(model.embedding_length().unwrap(), 64);
    assert_eq!(model.block_count().unwrap(), 2);
    assert_eq!(model.feed_forward_length().unwrap(), Some(128));
    assert_eq!(model.attention_head_count().unwrap(), 4);
    assert_eq!(model.attention_head_count_kv().unwrap(), Some(2));
    assert_eq!(model.attention_key_length().unwrap(), None);
    assert_eq!(model.attention_value_length().unwrap(), None);
    assert_eq!(model.rope_dimension_count().unwrap(), Some(16));
    assert_eq!(model.rope_freq_base().unwrap(), Some(10_000.0));
    assert_eq!(model.rms_norm_epsilon().unwrap(), Some(1e-5));
    assert_eq!(model.layer_norm_epsilon().unwrap(), None);
    assert_eq!(model.expert_count().unwrap(), None);
    assert_eq!(model.expert_used_count().unwrap(), None);
    assert_eq!(model.tensor_data_layout().unwrap(), None);

    // Generic accessors take the key without the architecture prefix.
    assert_eq!(model.arch_key("context_length"), "llama.context_length");
    assert_eq!(model.arch_key("attention.head_count"), "llama.attention.head_count");
    assert_eq!(model.raw("context_length"), Some(&Value::U32(512)));
    assert_eq!(model.raw("attention.head_count_kv"), Some(&Value::U32(2)));
    assert_eq!(model.raw("not.a.key"), None);
    assert_eq!(model.u32("context_length").unwrap(), 512);
    assert_eq!(model.u64("embedding_length").unwrap(), 64);
    assert_eq!(model.f32("rope.freq_base").unwrap(), 10_000.0);
    assert_eq!(model.str("tensor_data_layout").unwrap_err().key(), Some("llama.tensor_data_layout"));
    assert_eq!(model.metadata().get_str("general.architecture").unwrap(), "llama");

    let hp = model.hyperparams().expect("resolved hyperparameters");
    assert_eq!(
        hp,
        ModelHyperparams {
            architecture: "llama".to_owned(),
            context_length: 512,
            embedding_length: 64,
            block_count: 2,
            feed_forward_length: Some(128),
            head_count: 4,
            head_count_kv: 2,
            key_length: 16,
            value_length: 16,
            rope_dimension_count: 16,
            rope_freq_base: 10_000.0,
            rms_norm_epsilon: Some(1e-5),
            layer_norm_epsilon: None,
            expert_count: None,
            expert_used_count: None,
        }
    );
}

#[test]
fn hyperparams_applies_llama_defaults() {
    let gguf = load(&base_llama());
    let model = gguf.model().unwrap();
    // Optional keys are absent as raw values ...
    assert_eq!(model.attention_head_count_kv().unwrap(), None);
    assert_eq!(model.attention_key_length().unwrap(), None);
    assert_eq!(model.attention_value_length().unwrap(), None);
    assert_eq!(model.rope_dimension_count().unwrap(), None);
    assert_eq!(model.rope_freq_base().unwrap(), None);
    assert_eq!(model.feed_forward_length().unwrap(), None);
    assert_eq!(model.rms_norm_epsilon().unwrap(), None);
    assert_eq!(model.layer_norm_epsilon().unwrap(), None);

    // ... and the resolver fills in llama.cpp's defaults.
    let hp = model.hyperparams().unwrap();
    assert_eq!(hp.architecture, "llama");
    assert_eq!(hp.context_length, 128);
    assert_eq!(hp.embedding_length, 64);
    assert_eq!(hp.block_count, 2);
    assert_eq!(hp.feed_forward_length, None);
    assert_eq!(hp.head_count, 4);
    assert_eq!(hp.head_count_kv, 4, "GQA head count defaults to head_count");
    assert_eq!(hp.key_length, 16, "embedding_length / head_count");
    assert_eq!(hp.value_length, 16, "defaults to key_length");
    assert_eq!(hp.rope_dimension_count, 16, "defaults to key_length");
    assert_eq!(hp.rope_freq_base, DEFAULT_ROPE_FREQ_BASE);
    assert_eq!(hp.rope_freq_base, 10_000.0);
    assert_eq!(hp.rms_norm_epsilon, None);
    assert_eq!(hp.layer_norm_epsilon, None);
    assert_eq!(hp.expert_count, None);
    assert_eq!(hp.expert_used_count, None);
}

#[test]
fn hyperparams_uses_explicit_overrides_and_widened_integer_types() {
    // Every numeric key is stored as uint64 / float64 here; the getters widen/narrow.
    let builder = base_llama()
        .set_meta("llama.context_length", Val::U64(4096))
        .set_meta("llama.embedding_length", Val::U64(128))
        .set_meta("llama.block_count", Val::U64(8))
        .set_meta("llama.feed_forward_length", Val::U64(512))
        .set_meta("llama.attention.head_count", Val::U64(8))
        .set_meta("llama.attention.head_count_kv", Val::U64(2))
        .set_meta("llama.attention.key_length", Val::U64(32))
        .set_meta("llama.attention.value_length", Val::U64(8))
        .set_meta("llama.rope.dimension_count", Val::U64(8))
        .set_meta("llama.rope.freq_base", Val::F64(500_000.0))
        .set_meta("llama.attention.layer_norm_epsilon", Val::F64(1e-6))
        .set_meta("llama.expert_count", Val::U32(4))
        .set_meta("llama.expert_used_count", Val::U32(2))
        .set_meta("llama.use_parallel_residual", Val::Bool(true))
        .set_meta("llama.tensor_data_layout", Val::str("reference"));
    let gguf = load(&builder);
    let model = gguf.model().unwrap();

    // Raw metadata keeps the declared widths.
    assert_eq!(model.raw("context_length"), Some(&Value::U64(4096)));
    assert_eq!(model.raw("rope.freq_base"), Some(&Value::F64(500_000.0)));
    assert!(model.bool("use_parallel_residual").unwrap());
    assert_eq!(model.tensor_data_layout().unwrap(), Some("reference"));
    assert_eq!(model.attention_key_length().unwrap(), Some(32));
    assert_eq!(model.attention_value_length().unwrap(), Some(8));
    assert_eq!(model.layer_norm_epsilon().unwrap(), Some(1e-6));
    assert_eq!(model.rms_norm_epsilon().unwrap(), None);

    let hp = model.hyperparams().unwrap();
    assert_eq!(hp.context_length, 4096);
    assert_eq!(hp.embedding_length, 128);
    assert_eq!(hp.block_count, 8);
    assert_eq!(hp.feed_forward_length, Some(512));
    assert_eq!(hp.head_count, 8);
    assert_eq!(hp.head_count_kv, 2);
    assert_eq!(hp.key_length, 32);
    assert_eq!(hp.value_length, 8);
    assert_eq!(hp.rope_dimension_count, 8);
    assert_eq!(hp.rope_freq_base, 500_000.0);
    assert_eq!(hp.rms_norm_epsilon, None);
    assert_eq!(hp.layer_norm_epsilon, Some(1e-6));
    assert_eq!(hp.expert_count, Some(4));
    assert_eq!(hp.expert_used_count, Some(2));
}

#[test]
fn hyperparams_use_the_architecture_prefix() {
    let builder = Builder::new()
        .meta("general.architecture", Val::str("qwen2"))
        .meta("qwen2.context_length", Val::U32(32_768))
        .meta("qwen2.embedding_length", Val::U32(896))
        .meta("qwen2.block_count", Val::U32(24))
        .meta("qwen2.feed_forward_length", Val::U32(4864))
        .meta("qwen2.attention.head_count", Val::U32(14))
        .meta("qwen2.attention.head_count_kv", Val::U32(2))
        .meta("qwen2.rope.freq_base", Val::F32(1_000_000.0))
        .meta("qwen2.attention.layer_norm_rms_epsilon", Val::F32(1e-6))
        // Decoys under a different architecture must be ignored.
        .meta("llama.context_length", Val::U32(1))
        .meta("llama.attention.head_count", Val::U32(99));
    let gguf = load(&builder);
    let model = gguf.model().unwrap();
    assert_eq!(model.architecture(), "qwen2");
    assert_eq!(model.arch_key("context_length"), "qwen2.context_length");
    assert_eq!(model.context_length().unwrap(), 32_768);
    assert_eq!(model.attention_head_count().unwrap(), 14);
    assert_eq!(
        model.raw("context_length"),
        Some(&Value::U32(32_768)),
        "decoy llama.context_length must not be used"
    );

    let hp = model.hyperparams().unwrap();
    assert_eq!(hp.architecture, "qwen2");
    assert_eq!(hp.context_length, 32_768);
    assert_eq!(hp.embedding_length, 896);
    assert_eq!(hp.block_count, 24);
    assert_eq!(hp.feed_forward_length, Some(4864));
    assert_eq!(hp.head_count, 14);
    assert_eq!(hp.head_count_kv, 2);
    assert_eq!(hp.key_length, 64, "896 / 14");
    assert_eq!(hp.value_length, 64);
    assert_eq!(hp.rope_dimension_count, 64);
    assert_eq!(hp.rope_freq_base, 1_000_000.0);
    assert_eq!(hp.rms_norm_epsilon, Some(1e-6));
    assert_eq!(hp.layer_norm_epsilon, None);
}

#[test]
fn hyperparams_accept_an_explicit_key_length_when_embedding_is_not_divisible() {
    // 64 is not divisible by 6, but an explicit attention.key_length makes it valid.
    let builder = base_llama()
        .set_meta("llama.attention.head_count", Val::U32(6))
        .set_meta("llama.attention.key_length", Val::U32(16));
    let gguf = load(&builder);
    let hp = gguf.model().unwrap().hyperparams().unwrap();
    assert_eq!(hp.head_count, 6);
    assert_eq!(hp.head_count_kv, 6, "defaults to head_count");
    assert_eq!(hp.key_length, 16);
    assert_eq!(hp.value_length, 16);
    assert_eq!(hp.rope_dimension_count, 16);
}

#[test]
fn model_helper_requires_a_valid_general_architecture() {
    // Missing key.
    let gguf = load(&Builder::new());
    let err = expect_err(gguf.model());
    assert!(matches!(err.kind(), ErrorKind::MissingMetadata), "{err}");
    assert_eq!(err.key(), Some("general.architecture"));
    assert_eq!(gguf.tokenizer().model().unwrap(), None);

    // Wrong type.
    let gguf = load(&Builder::new().meta("general.architecture", Val::U32(1)));
    let err = expect_err(gguf.model());
    assert!(
        matches!(err.kind(), ErrorKind::TypeMismatch { expected, found } if *expected == "string" && *found == "uint32"),
        "{err}"
    );
    assert_eq!(err.key(), Some("general.architecture"));

    // Empty architecture.
    let gguf = load(&Builder::new().meta("general.architecture", Val::str("")));
    let err = expect_err(gguf.model());
    assert!(matches!(err.kind(), ErrorKind::InconsistentMetadata { .. }), "{err}");
    assert_eq!(err.key(), Some("general.architecture"));
    assert!(err.to_string().contains("must not be empty"), "{err}");

    // Non-UTF-8 architecture.
    let gguf = load(&Builder::new().meta("general.architecture", Val::bytes(&[0xff])));
    let err = expect_err(gguf.model());
    assert!(
        matches!(err.kind(), ErrorKind::InvalidUtf8 { what } if *what == "metadata string value"),
        "{err}"
    );
    assert_eq!(err.key(), Some("general.architecture"));
}

#[test]
fn general_name_is_optional_but_typed() {
    let gguf = load(&base_llama());
    assert_eq!(gguf.model().unwrap().name().unwrap(), None);

    let gguf = load(&base_llama().set_meta("general.name", Val::str("My Model")));
    assert_eq!(gguf.model().unwrap().name().unwrap(), Some("My Model"));

    let gguf = load(&base_llama().set_meta("general.name", Val::U32(1)));
    let err = expect_err(gguf.model().unwrap().name());
    assert!(
        matches!(err.kind(), ErrorKind::TypeMismatch { expected, found } if *expected == "string" && *found == "uint32"),
        "{err}"
    );
    assert_eq!(err.key(), Some("general.name"));

    let gguf = load(&base_llama().set_meta("general.name", Val::bytes(&[0xff])));
    let err = expect_err(gguf.model().unwrap().name());
    assert!(matches!(err.kind(), ErrorKind::InvalidUtf8 { .. }), "{err}");
    assert_eq!(err.key(), Some("general.name"));
}

#[test]
fn model_generic_accessors_report_prefixed_key_context() {
    let builder = base_llama()
        .set_meta("llama.context_length", Val::str("512"))
        .set_meta("llama.rope.freq_base", Val::str("big"))
        .set_meta("llama.attention.head_count", Val::I32(-5))
        .set_meta("llama.block_count", Val::U64(u64::MAX));
    let gguf = load(&builder);
    let model = gguf.model().unwrap();

    let err = expect_err(model.context_length());
    assert!(
        matches!(err.kind(), ErrorKind::TypeMismatch { expected, found } if *expected == "unsigned integer" && *found == "string"),
        "{err}"
    );
    assert_eq!(err.key(), Some("llama.context_length"));
    let err = expect_err(model.u32("context_length"));
    assert_eq!(err.key(), Some("llama.context_length"));

    let err = expect_err(model.rope_freq_base());
    assert!(
        matches!(err.kind(), ErrorKind::TypeMismatch { expected, found } if *expected == "float32 or float64" && *found == "string"),
        "{err}"
    );
    assert_eq!(err.key(), Some("llama.rope.freq_base"));

    let err = expect_err(model.attention_head_count());
    assert!(
        matches!(err.kind(), ErrorKind::ValueOutOfRange { value, expected } if value == "-5" && *expected == "unsigned integer"),
        "{err}"
    );
    assert_eq!(err.key(), Some("llama.attention.head_count"));

    let err = expect_err(model.block_count());
    assert!(
        matches!(err.kind(), ErrorKind::ValueOutOfRange { expected, .. } if *expected == "uint32"),
        "{err}"
    );
    assert_eq!(err.key(), Some("llama.block_count"));

    // Optional accessors return None for absent keys; required ones report the prefixed key.
    let gguf = load(&base_llama().set_meta("llama.feed_forward_length", Val::U32(256)));
    let model = gguf.model().unwrap();
    assert_eq!(model.tensor_data_layout().unwrap(), None);
    assert_eq!(model.feed_forward_length().unwrap(), Some(256));
}

#[test]
fn hyperparams_reports_missing_required_keys_with_the_prefixed_key() {
    let required = [
        "llama.context_length",
        "llama.embedding_length",
        "llama.block_count",
        "llama.attention.head_count",
    ];
    for missing in required {
        let mut builder = Builder::new().meta("general.architecture", Val::str("llama"));
        let values: [(&str, Val); 4] = [
            ("llama.context_length", Val::U32(128)),
            ("llama.embedding_length", Val::U32(64)),
            ("llama.block_count", Val::U32(2)),
            ("llama.attention.head_count", Val::U32(4)),
        ];
        for (key, value) in values {
            if key != missing {
                builder = builder.meta(key, value);
            }
        }
        let gguf = load(&builder);
        let err = expect_err(gguf.model().unwrap().hyperparams());
        assert!(
            matches!(err.kind(), ErrorKind::MissingMetadata),
            "missing {missing}: {err}"
        );
        assert_eq!(err.key(), Some(missing), "missing {missing}: {err}");
    }
}

#[test]
fn hyperparams_rejects_inconsistent_metadata() {
    type Case = (&'static [(&'static str, Val)], &'static str);
    let cases: &[Case] = &[
        (&[("llama.context_length", Val::U32(0))], "llama.context_length"),
        (&[("llama.embedding_length", Val::U32(0))], "llama.embedding_length"),
        (&[("llama.block_count", Val::U32(0))], "llama.block_count"),
        (&[("llama.attention.head_count", Val::U32(0))], "llama.attention.head_count"),
        (&[("llama.attention.head_count_kv", Val::U32(0))], "llama.attention.head_count_kv"),
        (&[("llama.attention.head_count_kv", Val::U32(3))], "llama.attention.head_count_kv"),
        (
            &[
                ("llama.attention.head_count", Val::U32(6)),
                ("llama.embedding_length", Val::U32(64)),
            ],
            "llama.attention.key_length",
        ),
        (&[("llama.attention.key_length", Val::U32(0))], "llama.attention.key_length"),
        (&[("llama.attention.value_length", Val::U32(0))], "llama.attention.value_length"),
        (&[("llama.rope.dimension_count", Val::U32(0))], "llama.rope.dimension_count"),
        (&[("llama.rope.dimension_count", Val::U32(32))], "llama.rope.dimension_count"),
        (&[("llama.rope.freq_base", Val::F32(0.0))], "llama.rope.freq_base"),
        (&[("llama.rope.freq_base", Val::F32(-1.0))], "llama.rope.freq_base"),
        (&[("llama.rope.freq_base", Val::F32(f32::NAN))], "llama.rope.freq_base"),
        (&[("llama.rope.freq_base", Val::F64(f64::INFINITY))], "llama.rope.freq_base"),
        (&[("llama.feed_forward_length", Val::U32(0))], "llama.feed_forward_length"),
    ];
    for (overrides, expected_key) in cases {
        let builder = llama_with(overrides);
        let gguf = load(&builder);
        let model = gguf.model().unwrap();
        let err = match model.hyperparams() {
            Ok(hp) => panic!("expected InconsistentMetadata for {expected_key}, got {hp:?}"),
            Err(err) => err,
        };
        assert!(
            matches!(err.kind(), ErrorKind::InconsistentMetadata { .. }),
            "{expected_key}: {err}"
        );
        assert_eq!(err.key(), Some(*expected_key), "{err}");
        let message = err.to_string();
        assert!(message.contains("inconsistent model metadata"), "{message}");
    }
    // The unmodified base model resolves cleanly.
    let hp = load(&base_llama()).model().unwrap().hyperparams().unwrap();
    assert_eq!(hp.head_count_kv, 4);
}

#[test]
fn model_helper_is_a_cheap_copyable_view() {
    let gguf = load(&standard_model());
    let model = gguf.model().unwrap();
    let copy = model; // ModelMetadata: Copy
    assert_eq!(model.architecture(), copy.architecture());
    assert_eq!(copy.context_length().unwrap(), 512);
    let debug = format!("{model:?}");
    assert!(debug.contains("architecture: \"llama\""), "{debug}");
}

// ---------------------------------------------------------------------------
// TokenizerMetadata
// ---------------------------------------------------------------------------

#[test]
fn tokenizer_helper_reads_vocabulary_and_special_ids() {
    let gguf = load(&standard_model());
    let tokenizer = gguf.tokenizer();
    assert_eq!(tokenizer.model().unwrap(), Some("llama"));
    assert_eq!(tokenizer.token_count().unwrap(), 5);
    assert_eq!(
        tokenizer.tokens().unwrap(),
        vec!["<unk>", "<s>", "</s>", "▁hello", "world"]
    );
    let raw = tokenizer.tokens_raw().unwrap();
    assert_eq!(raw.len(), 5);
    assert_eq!(raw[0].as_bytes(), b"<unk>");
    assert_eq!(raw[3].as_bytes(), "▁hello".as_bytes());
    assert_eq!(raw[4].as_str(), Some("world"));

    assert_eq!(
        tokenizer.scores().unwrap(),
        Some(vec![0.0, 0.0, 0.0, -1.5, -2.25])
    );
    assert_eq!(
        tokenizer.token_types().unwrap(),
        Some(vec![2, 3, 3, 1, 1])
    );
    assert_eq!(
        tokenizer.merges().unwrap(),
        Some(vec!["h e", "l l"])
    );
    assert_eq!(tokenizer.added_tokens().unwrap(), None);
    assert_eq!(tokenizer.bos_token_id().unwrap(), Some(1));
    assert_eq!(tokenizer.eos_token_id().unwrap(), Some(2));
    assert_eq!(tokenizer.unknown_token_id().unwrap(), Some(0));
    assert_eq!(tokenizer.padding_token_id().unwrap(), Some(0));
    assert_eq!(tokenizer.separator_token_id().unwrap(), None);
    assert_eq!(tokenizer.mask_token_id().unwrap(), None);
    assert_eq!(
        tokenizer.chat_template().unwrap(),
        Some("{% for m in messages %}{{ m.content }}{% endfor %}")
    );

    // Raw access to the tokenizer namespace.
    assert_eq!(
        tokenizer.ggml("model"),
        Some(&Value::String("llama".into()))
    );
    assert_eq!(tokenizer.ggml("bos_token_id"), Some(&Value::U32(1)));
    assert_eq!(
        tokenizer.raw("tokenizer.chat_template"),
        Some(&Value::String(
            "{% for m in messages %}{{ m.content }}{% endfor %}".into()
        ))
    );
    assert!(tokenizer.raw("tokenizer.ggml.tokens").is_some());
    assert_eq!(tokenizer.ggml("add_bos_token"), None);
    assert_eq!(tokenizer.raw("nope"), None);
    assert_eq!(
        tokenizer.metadata().get_u32("tokenizer.ggml.bos_token_id").unwrap(),
        1
    );
}

#[test]
fn tokenizer_raw_tokens_tolerate_non_utf8_and_report_the_index() {
    let builder = Builder::new()
        .meta("tokenizer.ggml.model", Val::str("llama"))
        .meta(
            "tokenizer.ggml.tokens",
            Val::Array {
                element_type: 8,
                items: vec![
                    Val::bytes(b"ok"),
                    Val::bytes(&[0xff, 0xfe]),
                    Val::bytes(b"tail"),
                ],
            },
        );
    let gguf = load(&builder);
    let tokenizer = gguf.tokenizer();
    assert_eq!(tokenizer.token_count().unwrap(), 3);
    let raw = tokenizer.tokens_raw().unwrap();
    assert_eq!(raw.len(), 3);
    assert_eq!(raw[0].as_bytes(), b"ok");
    assert_eq!(raw[1].as_bytes(), &[0xff, 0xfe]);
    assert_eq!(raw[1].as_str(), None);
    assert_eq!(raw[2].as_str(), Some("tail"));

    let err = expect_err(tokenizer.tokens());
    assert!(
        matches!(err.kind(), ErrorKind::InvalidUtf8 { what } if *what == "token string"),
        "{err}"
    );
    assert_eq!(err.key(), Some("tokenizer.ggml.tokens"));
    assert_eq!(err.index(), Some(1));
}

#[test]
fn tokenizer_missing_keys_are_optional_except_tokens() {
    let gguf = load(&Builder::new());
    let tokenizer = gguf.tokenizer();
    assert_eq!(tokenizer.model().unwrap(), None);
    assert_eq!(tokenizer.scores().unwrap(), None);
    assert_eq!(tokenizer.token_types().unwrap(), None);
    assert_eq!(tokenizer.merges().unwrap(), None);
    assert_eq!(tokenizer.added_tokens().unwrap(), None);
    assert_eq!(tokenizer.bos_token_id().unwrap(), None);
    assert_eq!(tokenizer.eos_token_id().unwrap(), None);
    assert_eq!(tokenizer.unknown_token_id().unwrap(), None);
    assert_eq!(tokenizer.separator_token_id().unwrap(), None);
    assert_eq!(tokenizer.padding_token_id().unwrap(), None);
    assert_eq!(tokenizer.mask_token_id().unwrap(), None);
    assert_eq!(tokenizer.chat_template().unwrap(), None);
    assert_eq!(tokenizer.raw("tokenizer.chat_template"), None);
    assert_eq!(tokenizer.ggml("model"), None);

    // The vocabulary itself is required by tokens/tokens_raw/token_count.
    for err in [
        expect_err(tokenizer.token_count()),
        expect_err(tokenizer.tokens_raw()),
        expect_err(tokenizer.tokens()),
    ] {
        assert!(matches!(err.kind(), ErrorKind::MissingMetadata), "{err}");
        assert_eq!(err.key(), Some("tokenizer.ggml.tokens"));
    }
}

#[test]
fn tokenizer_separator_id_accepts_both_spellings() {
    // llama.cpp's constants use the historical "seperator" typo; the spec says "separator".
    let typo = load(&Builder::new().meta("tokenizer.ggml.seperator_token_id", Val::U32(3)));
    assert_eq!(typo.tokenizer().separator_token_id().unwrap(), Some(3));

    let spec = load(&Builder::new().meta("tokenizer.ggml.separator_token_id", Val::U32(4)));
    assert_eq!(spec.tokenizer().separator_token_id().unwrap(), Some(4));

    let both = load(
        &Builder::new()
            .meta("tokenizer.ggml.separator_token_id", Val::U32(5))
            .meta("tokenizer.ggml.seperator_token_id", Val::U32(3)),
    );
    assert_eq!(
        both.tokenizer().separator_token_id().unwrap(),
        Some(5),
        "the spec spelling wins when both are present"
    );

    let neither = load(&Builder::new());
    assert_eq!(neither.tokenizer().separator_token_id().unwrap(), None);
}

#[test]
fn tokenizer_special_ids_accept_widened_integer_types() {
    let builder = Builder::new()
        .meta("tokenizer.ggml.bos_token_id", Val::U64(1))
        .meta("tokenizer.ggml.eos_token_id", Val::I32(2))
        .meta("tokenizer.ggml.unknown_token_id", Val::I8(0))
        .meta("tokenizer.ggml.padding_token_id", Val::U8(3))
        .meta("tokenizer.ggml.mask_token_id", Val::U16(4))
        .meta("tokenizer.ggml.seperator_token_id", Val::U64(5));
    let gguf = load(&builder);
    let tokenizer = gguf.tokenizer();
    assert_eq!(tokenizer.bos_token_id().unwrap(), Some(1));
    assert_eq!(tokenizer.eos_token_id().unwrap(), Some(2));
    assert_eq!(tokenizer.unknown_token_id().unwrap(), Some(0));
    assert_eq!(tokenizer.padding_token_id().unwrap(), Some(3));
    assert_eq!(tokenizer.mask_token_id().unwrap(), Some(4));
    assert_eq!(tokenizer.separator_token_id().unwrap(), Some(5));
}

#[test]
fn tokenizer_reports_array_and_scalar_type_mismatches() {
    let builder = Builder::new()
        // Wrong element types for arrays.
        .meta("tokenizer.ggml.tokens", Val::u32s(&[1, 2]))
        .meta("tokenizer.ggml.scores", Val::strings(&["x"]))
        .meta("tokenizer.ggml.token_type", Val::f32s(&[1.0]))
        .meta("tokenizer.ggml.merges", Val::u32s(&[1]))
        .meta("tokenizer.ggml.added_tokens", Val::i32s(&[1]))
        // Wrong top-level types.
        .meta("tokenizer.chat_template", Val::U32(1))
        .meta("tokenizer.ggml.bos_token_id", Val::str("1"))
        .meta("tokenizer.ggml.model", Val::U32(1));
    let gguf = load(&builder);
    let tokenizer = gguf.tokenizer();

    for err in [
        expect_err(tokenizer.token_count()),
        expect_err(tokenizer.tokens_raw()),
        expect_err(tokenizer.tokens()),
    ] {
        assert!(
            matches!(err.kind(), ErrorKind::ArrayElementTypeMismatch { expected, found } if *expected == "string" && *found == nx_gguf::ValueType::U32),
            "{err}"
        );
        assert_eq!(err.key(), Some("tokenizer.ggml.tokens"));
        assert!(err.to_string().contains("expected array of string, found array of uint32"), "{err}");
    }

    let err = expect_err(tokenizer.scores());
    assert!(
        matches!(err.kind(), ErrorKind::ArrayElementTypeMismatch { expected, found } if *expected == "float" && *found == nx_gguf::ValueType::String),
        "{err}"
    );
    assert_eq!(err.key(), Some("tokenizer.ggml.scores"));

    let err = expect_err(tokenizer.token_types());
    assert!(
        matches!(err.kind(), ErrorKind::ArrayElementTypeMismatch { expected, found } if *expected == "integer" && *found == nx_gguf::ValueType::F32),
        "{err}"
    );
    assert_eq!(err.key(), Some("tokenizer.ggml.token_type"));

    let err = expect_err(tokenizer.merges());
    assert!(
        matches!(err.kind(), ErrorKind::ArrayElementTypeMismatch { expected, found } if *expected == "string" && *found == nx_gguf::ValueType::U32),
        "{err}"
    );
    assert_eq!(err.key(), Some("tokenizer.ggml.merges"));

    let err = expect_err(tokenizer.added_tokens());
    assert!(
        matches!(err.kind(), ErrorKind::ArrayElementTypeMismatch { expected, found } if *expected == "string" && *found == nx_gguf::ValueType::I32),
        "{err}"
    );
    assert_eq!(err.key(), Some("tokenizer.ggml.added_tokens"));

    let err = expect_err(tokenizer.chat_template());
    assert!(
        matches!(err.kind(), ErrorKind::TypeMismatch { expected, found } if *expected == "string" && *found == "uint32"),
        "{err}"
    );
    assert_eq!(err.key(), Some("tokenizer.chat_template"));

    let err = expect_err(tokenizer.bos_token_id());
    assert!(
        matches!(err.kind(), ErrorKind::TypeMismatch { expected, found } if *expected == "unsigned integer" && *found == "string"),
        "{err}"
    );
    assert_eq!(err.key(), Some("tokenizer.ggml.bos_token_id"));

    let err = expect_err(tokenizer.model());
    assert!(
        matches!(err.kind(), ErrorKind::TypeMismatch { expected, found } if *expected == "string" && *found == "uint32"),
        "{err}"
    );
    assert_eq!(err.key(), Some("tokenizer.ggml.model"));

    // A scalar where an array is expected.
    let gguf = load(&Builder::new().meta("tokenizer.ggml.tokens", Val::U32(5)));
    let err = expect_err(gguf.tokenizer().token_count());
    assert!(
        matches!(err.kind(), ErrorKind::TypeMismatch { expected, found } if *expected == "array" && *found == "uint32"),
        "{err}"
    );
    assert_eq!(err.key(), Some("tokenizer.ggml.tokens"));
}

#[test]
fn tokenizer_does_not_validate_cross_array_lengths() {
    // Documented behaviour: the helper exposes the arrays as stored and leaves consistency
    // checks (scores.len() == tokens.len(), etc.) to the tokenizer layer.
    let builder = Builder::new()
        .meta("tokenizer.ggml.tokens", Val::strings(&["a", "b"]))
        .meta("tokenizer.ggml.scores", Val::f32s(&[0.5]))
        .meta("tokenizer.ggml.token_type", Val::i32s(&[1]));
    let gguf = load(&builder);
    let tokenizer = gguf.tokenizer();
    assert_eq!(tokenizer.token_count().unwrap(), 2);
    assert_eq!(tokenizer.scores().unwrap(), Some(vec![0.5]));
    assert_eq!(tokenizer.token_types().unwrap(), Some(vec![1]));
}

#[test]
fn tokenizer_extra_raw_keys_are_reachable() {
    let builder = Builder::new()
        .meta("tokenizer.ggml.model", Val::str("gpt2"))
        .meta("tokenizer.ggml.pre", Val::str("qwen2"))
        .meta("tokenizer.ggml.add_bos_token", Val::Bool(false))
        .meta("tokenizer.ggml.add_eos_token", Val::Bool(true))
        .meta("tokenizer.huggingface.json", Val::str("{}"))
        .meta("tokenizer.ggml.tokens", Val::strings(&["a"]));
    let gguf = load(&builder);
    let tokenizer = gguf.tokenizer();
    assert_eq!(tokenizer.model().unwrap(), Some("gpt2"));
    assert_eq!(tokenizer.ggml("pre"), Some(&Value::String("qwen2".into())));
    assert_eq!(tokenizer.ggml("add_bos_token"), Some(&Value::Bool(false)));
    assert_eq!(tokenizer.ggml("add_eos_token"), Some(&Value::Bool(true)));
    assert_eq!(
        tokenizer.raw("tokenizer.huggingface.json"),
        Some(&Value::String("{}".into()))
    );
    assert_eq!(tokenizer.token_count().unwrap(), 1);
}

// ---------------------------------------------------------------------------
// Model helper and tensor reads on the same file
// ---------------------------------------------------------------------------

#[test]
fn model_and_tokenizer_helpers_coexist_with_tensor_reads() {
    let bytes = standard_model()
        .tensor(common::TensorSpec::new(
            "token_embd.weight",
            &[32],
            2,
            common::sample_q4_0_data(),
        ))
        .build();
    let mut gguf = Gguf::from_bytes(bytes).unwrap();
    let hp = gguf.model().unwrap().hyperparams().unwrap();
    assert_eq!(hp.rope_freq_base, 10_000.0);
    let vocab = gguf.tokenizer().tokens().unwrap();
    assert_eq!(vocab.len(), 5);
    let values = gguf.read_tensor_f32("token_embd.weight").unwrap();
    assert_eq!(values, common::sample_q4_0_expected());
    assert_eq!(gguf.read_tensor_f32("token_embd.weight").unwrap(), values);
}
