//! Optional smoke test against a real GGUF model.
//!
//! Ignored by default and never downloads anything: point `NX_GGUF_SMOKE_MODEL` at a local
//! `.gguf` file (the `out/` directory at the repository root is git-ignored). The test opens
//! the model, resolves the model/tokenizer helpers, reads every tensor's raw bytes and
//! dequantizes every supported tensor to `f32`, checking sizes and finiteness.
//!
//! ```text
//! # from engine/ (tests run with the crate directory as cwd, so use an absolute path)
//! NX_GGUF_SMOKE_MODEL=/abs/path/to/stories15M-q4_0.gguf \
//!   cargo test -p nx_gguf --test real_smoke -- --ignored --nocapture
//! ```
//!
//! The same checks are available interactively through
//! `cargo run -p nx_gguf --example inspect -- <model.gguf> --check`.

use nx_gguf::Gguf;

#[test]
#[ignore = "requires NX_GGUF_SMOKE_MODEL pointing at a local .gguf file"]
fn real_gguf_smoke() {
    let path = std::env::var("NX_GGUF_SMOKE_MODEL")
        .expect("set NX_GGUF_SMOKE_MODEL to a local .gguf file path");
    let mut gguf = Gguf::open(&path).unwrap_or_else(|err| panic!("open {path}: {err}"));

    println!("file: {path}");
    println!(
        "version={} file_len={} alignment={} data_offset={} metadata={} tensors={}",
        gguf.version(),
        gguf.file_len(),
        gguf.alignment(),
        gguf.data_offset(),
        gguf.metadata().len(),
        gguf.tensor_count(),
    );
    assert!([2, 3].contains(&gguf.version()));
    assert!(!gguf.metadata().is_empty(), "real model should have metadata");
    assert!(gguf.tensor_count() > 0, "real model should have tensors");
    assert_eq!(
        gguf.tensor_infos().len(),
        gguf.tensor_count(),
        "tensor directory length"
    );
    assert_eq!(
        gguf.tensor_infos().iter().map(|t| t.name.as_str()).collect::<std::collections::HashSet<_>>().len(),
        gguf.tensor_count(),
        "tensor names must be unique"
    );

    // Model metadata helper.
    let model = gguf.model().expect("general.architecture");
    let architecture = model.architecture().to_owned();
    let name = model.name().unwrap_or(None).map(str::to_owned);
    println!("architecture: {architecture}");
    println!("name: {name:?}");
    match model.hyperparams() {
        Ok(hp) => {
            println!(
                "hyperparams: ctx={} embd={} blocks={} ff={:?} heads={}/{} key={} value={} rope_dim={} rope_freq={} rms_eps={:?}",
                hp.context_length,
                hp.embedding_length,
                hp.block_count,
                hp.feed_forward_length,
                hp.head_count,
                hp.head_count_kv,
                hp.key_length,
                hp.value_length,
                hp.rope_dimension_count,
                hp.rope_freq_base,
                hp.rms_norm_epsilon,
            );
            assert!(hp.context_length > 0);
            assert!(hp.embedding_length > 0);
            assert!(hp.block_count > 0);
            assert!(hp.head_count > 0);
            assert!(hp.head_count % hp.head_count_kv == 0);
        }
        Err(err) => println!("hyperparams: not available for this architecture: {err}"),
    }

    // Tokenizer metadata helper (not a tokenizer implementation: just embedded metadata).
    let tokenizer = gguf.tokenizer();
    match tokenizer.model() {
        Ok(model) => println!("tokenizer model: {model:?}"),
        Err(err) => println!("tokenizer model: error: {err}"),
    }
    match tokenizer.token_count() {
        Ok(count) => {
            assert!(count > 0, "tokenizer vocabulary should not be empty");
            let tokens = tokenizer.tokens().expect("tokens should be valid UTF-8");
            assert_eq!(tokens.len(), count);
            println!(
                "tokenizer: {count} tokens, first={:?}, last={:?}",
                tokens.first(),
                tokens.last()
            );
            if let Some(scores) = tokenizer.scores().expect("scores type") {
                println!("tokenizer scores: {}", scores.len());
            }
            if let Some(types) = tokenizer.token_types().expect("token_type type") {
                println!("tokenizer token_type: {}", types.len());
            }
            if let Some(merges) = tokenizer.merges().expect("merges type") {
                println!("tokenizer merges: {}", merges.len());
            }
            println!(
                "bos={:?} eos={:?} unk={:?} chat_template={} chars",
                tokenizer.bos_token_id().expect("bos id type"),
                tokenizer.eos_token_id().expect("eos id type"),
                tokenizer.unknown_token_id().expect("unk id type"),
                tokenizer
                    .chat_template()
                    .expect("chat template type")
                    .map_or(0, |template| template.chars().count()),
            );
        }
        Err(err) => println!("tokenizer tokens: not available: {err}"),
    }

    // Walk the whole tensor directory: raw bytes for every tensor, plus f32 dequantization
    // for supported types. This exercises every offset/size check on real data.
    let mut supported = 0usize;
    let mut supported_elements = 0u64;
    let mut raw_only: Vec<(String, String)> = Vec::new();
    let mut raw_bytes_total = 0u64;
    for index in 0..gguf.tensor_count() {
        let (name, dims, ggml_type, n_elements, byte_len, data_offset) = {
            let info = gguf.tensor_info_at(index).expect("tensor info");
            (
                info.name.clone(),
                info.dims.clone(),
                info.ggml_type,
                info.n_elements,
                info.byte_len,
                info.absolute_offset,
            )
        };
        let raw = gguf
            .read_tensor_raw_at(index)
            .unwrap_or_else(|err| panic!("raw read {name}: {err}"));
        assert_eq!(raw.len() as u64, byte_len, "raw size of {name}");
        raw_bytes_total += byte_len;
        assert!(
            data_offset + byte_len <= gguf.file_len(),
            "tensor {name} must stay inside the file"
        );

        if ggml_type.is_dequantizable() {
            let values = gguf
                .read_tensor_f32_at(index)
                .unwrap_or_else(|err| panic!("dequantize {name}: {err}"));
            assert_eq!(values.len() as u64, n_elements, "element count of {name}");
            assert_eq!(
                n_elements,
                dims.iter().product::<u64>(),
                "dims product of {name}"
            );
            assert!(
                values.iter().all(|value| value.is_finite()),
                "tensor {name} contains non-finite values"
            );
            supported += 1;
            supported_elements += n_elements;
            println!(
                "  [f32] {name}: {ggml_type} {dims:?} -> {} values",
                values.len()
            );
        } else {
            raw_only.push((name.clone(), ggml_type.name().to_owned()));
            println!("  [raw] {name}: {ggml_type} {dims:?}, {byte_len} bytes (dequant unsupported)");
        }
    }

    println!(
        "summary: {} tensor(s) dequantized ({} elements), {} raw-only tensor(s), {} raw bytes read",
        supported,
        supported_elements,
        raw_only.len(),
        raw_bytes_total
    );
    assert!(
        supported > 0,
        "expected at least one F32/F16/Q4_0/Q8_0 tensor in the smoke model"
    );
    assert!(supported_elements > 0);
    assert!(raw_bytes_total > 0);
    let raw_only_summary: Vec<String> = raw_only
        .iter()
        .map(|(name, ty)| format!("{name} ({ty})"))
        .collect();
    if !raw_only_summary.is_empty() {
        println!("raw-only tensors: {}", raw_only_summary.join(", "));
    }
    println!("real GGUF smoke passed for {architecture} ({path})");
}
