//! Command-line inspector for GGUF files, built on `nx_gguf`.
//!
//! ```text
//! cargo run -p nx_gguf --example inspect -- <model.gguf> [--metadata] [--tensor NAME] [--check]
//! ```
//!
//! * default: print the header, model hyperparameters, tokenizer summary and tensor list;
//! * `--metadata`: also print the full metadata table (long strings and arrays truncated);
//! * `--tensor NAME`: dequantize one tensor to `f32` and print shape/statistics;
//! * `--check`: read every tensor once (raw bytes for unsupported types, `f32` for supported
//!   types) and print a summary — useful as a real-model smoke test.
//!
//! Exits with status 1 on any error.

use std::process::ExitCode;

use nx_gguf::{Gguf, TensorInfo, Value};

struct Args {
    path: String,
    metadata: bool,
    check: bool,
    tensor: Option<String>,
}

fn usage() -> ! {
    eprintln!(
        "usage: cargo run -p nx_gguf --example inspect -- <model.gguf> [--metadata] [--tensor NAME] [--check]"
    );
    std::process::exit(2);
}

fn parse_args() -> Args {
    let mut path: Option<String> = None;
    let mut metadata = false;
    let mut check = false;
    let mut tensor = None;
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "-h" | "--help" => usage(),
            "--metadata" => metadata = true,
            "--check" => check = true,
            "--tensor" => {
                let Some(name) = args.next() else {
                    eprintln!("--tensor needs a tensor name");
                    usage();
                };
                tensor = Some(name);
            }
            other if other.starts_with("--") => {
                eprintln!("unknown option {other}");
                usage();
            }
            other => {
                if path.replace(other.to_owned()).is_some() {
                    eprintln!("unexpected extra argument {other}");
                    usage();
                }
            }
        }
    }
    let Some(path) = path else {
        usage();
    };
    Args {
        path,
        metadata,
        check,
        tensor,
    }
}

fn truncate(text: &str, max_chars: usize) -> String {
    if text.chars().count() <= max_chars {
        text.to_owned()
    } else {
        let mut out: String = text.chars().take(max_chars).collect();
        out.push_str("...");
        out
    }
}

/// Compact rendering of a metadata value: scalars as-is, strings truncated, arrays summarized.
fn summarize(value: &Value, max_items: usize) -> String {
    match value {
        Value::String(string) => format!("{:?}", truncate(&string.to_string_lossy(), 60)),
        Value::Array(array) => {
            let preview: Vec<String> = array
                .iter()
                .take(max_items)
                .map(|item| summarize(item, 2))
                .collect();
            let more = if array.len() > max_items {
                format!(", ... +{} more", array.len() - max_items)
            } else {
                String::new()
            };
            format!(
                "<{} x {}> [{}{}]",
                array.element_type(),
                array.len(),
                preview.join(", "),
                more
            )
        }
        other => other.to_string(),
    }
}

fn tensor_summary(info: &TensorInfo) -> String {
    let shape: Vec<String> = info.dims.iter().map(|dim| dim.to_string()).collect();
    format!(
        "{:<40} {:<6} [{}]  {} elems, {} bytes @ +{} (file offset {} )",
        info.name,
        info.ggml_type,
        shape.join(" x "),
        info.n_elements,
        info.byte_len,
        info.offset,
        info.absolute_offset,
    )
}

fn print_stats(name: &str, values: &[f32]) {
    let mut min = f32::INFINITY;
    let mut max = f32::NEG_INFINITY;
    let mut sum = 0.0f64;
    let mut non_finite = 0usize;
    for &value in values {
        if value.is_finite() {
            min = min.min(value);
            max = max.max(value);
            sum += f64::from(value);
        } else {
            non_finite += 1;
        }
    }
    let finite = values.len() - non_finite;
    let mean = if finite > 0 { sum / finite as f64 } else { f64::NAN };
    let first: Vec<String> = values.iter().take(8).map(|value| format!("{value:.4}")).collect();
    println!(
        "  {name}: {} values; finite {finite}, non-finite {non_finite}; min {min:.6}, max {max:.6}, mean {mean:.6}",
        values.len()
    );
    println!("  first values: [{}]", first.join(", "));
}

fn run(args: &Args) -> nx_gguf::Result<()> {
    let mut gguf = Gguf::open(&args.path)?;
    println!("== file ==");
    println!("path: {}", args.path);
    println!(
        "version: {}, file_len: {}, metadata: {}, tensors: {}, alignment: {}, data_offset: {}",
        gguf.version(),
        gguf.file_len(),
        gguf.metadata().len(),
        gguf.tensor_count(),
        gguf.alignment(),
        gguf.data_offset(),
    );

    println!("\n== model ==");
    match gguf.model() {
        Ok(model) => {
            println!("architecture: {}", model.architecture());
            println!("name: {:?}", model.name()?);
            match model.hyperparams() {
                Ok(hp) => {
                    println!("context_length: {}", hp.context_length);
                    println!("embedding_length: {}", hp.embedding_length);
                    println!("block_count: {}", hp.block_count);
                    println!("feed_forward_length: {:?}", hp.feed_forward_length);
                    println!(
                        "heads: {} (kv {}), key_length: {}, value_length: {}",
                        hp.head_count, hp.head_count_kv, hp.key_length, hp.value_length
                    );
                    println!(
                        "rope: dimension_count {}, freq_base {}",
                        hp.rope_dimension_count, hp.rope_freq_base
                    );
                    println!("rms_norm_epsilon: {:?}", hp.rms_norm_epsilon);
                    println!("layer_norm_epsilon: {:?}", hp.layer_norm_epsilon);
                    println!("experts: {:?} used {:?}", hp.expert_count, hp.expert_used_count);
                }
                Err(error) => println!("hyperparams unavailable: {error}"),
            }
        }
        Err(error) => println!("model metadata unavailable: {error}"),
    }

    println!("\n== tokenizer ==");
    let tokenizer = gguf.tokenizer();
    match tokenizer.model() {
        Ok(model) => println!("model: {model:?}"),
        Err(error) => println!("tokenizer model: error: {error}"),
    }
    match tokenizer.token_count() {
        Ok(count) => {
            println!("tokens: {count}");
            match tokenizer.tokens() {
                Ok(tokens) => {
                    let preview: Vec<String> = tokens
                        .iter()
                        .take(8)
                        .map(|token| format!("{token:?}"))
                        .collect();
                    println!("first tokens: [{}]", preview.join(", "));
                }
                Err(error) => println!("token strings: {error}"),
            }
        }
        Err(error) => println!("tokens: {error}"),
    }
    match tokenizer.bos_token_id() {
        Ok(bos) => println!(
            "bos: {bos:?}, eos: {:?}, unk: {:?}",
            tokenizer.eos_token_id()?,
            tokenizer.unknown_token_id()?
        ),
        Err(error) => println!("special token ids: {error}"),
    }
    match tokenizer.scores() {
        Ok(Some(scores)) => println!("scores: {} entries", scores.len()),
        Ok(None) => println!("scores: none"),
        Err(error) => println!("scores: {error}"),
    }
    match tokenizer.token_types() {
        Ok(Some(types)) => println!("token_type: {} entries", types.len()),
        Ok(None) => println!("token_type: none"),
        Err(error) => println!("token_type: {error}"),
    }
    match tokenizer.merges() {
        Ok(Some(merges)) => println!("merges: {} entries", merges.len()),
        Ok(None) => println!("merges: none"),
        Err(error) => println!("merges: {error}"),
    }
    match tokenizer.chat_template() {
        Ok(Some(template)) => println!("chat_template: {} chars", template.chars().count()),
        Ok(None) => println!("chat_template: none"),
        Err(error) => println!("chat_template: {error}"),
    }

    if args.metadata {
        println!("\n== metadata ==");
        for (key, value) in gguf.metadata().iter() {
            println!(
                "{key} = <{}> {}",
                value.value_type(),
                summarize(value, 4)
            );
        }
    }

    println!("\n== tensors ==");
    for info in gguf.tensor_infos() {
        println!("{}", tensor_summary(info));
    }

    if let Some(name) = &args.tensor {
        let info = gguf.tensor(name)?.clone();
        println!("\n== tensor {name} ==");
        println!("{}", tensor_summary(&info));
        if !info.is_dequantizable() {
            let raw = gguf.read_tensor_raw(name)?;
            println!(
                "raw read ok: {} bytes ({} is not dequantizable yet)",
                raw.len(),
                info.ggml_type
            );
        } else {
            let values = gguf.read_tensor_f32(name)?;
            assert_eq!(values.len() as u64, info.n_elements);
            print_stats(name, &values);
        }
    }

    if args.check {
        println!("\n== check ==");
        let mut dequantized = 0usize;
        let mut raw_only: Vec<String> = Vec::new();
        let mut total_values = 0u64;
        let mut non_finite = 0u64;
        for index in 0..gguf.tensor_count() {
            let info = gguf.tensor_info_at(index)?.clone();
            if info.is_dequantizable() {
                let values = gguf.read_tensor_f32_at(index)?;
                if values.len() as u64 != info.n_elements {
                    return Err(nx_gguf::Error::from(std::io::Error::other(format!(
                        "tensor {}: expected {} values, got {}",
                        info.name,
                        info.n_elements,
                        values.len()
                    ))));
                }
                total_values += info.n_elements;
                non_finite += values.iter().filter(|value| !value.is_finite()).count() as u64;
                dequantized += 1;
            } else {
                let raw = gguf.read_tensor_raw_at(index)?;
                if raw.len() as u64 != info.byte_len {
                    return Err(nx_gguf::Error::from(std::io::Error::other(format!(
                        "tensor {}: expected {} raw bytes, got {}",
                        info.name,
                        info.byte_len,
                        raw.len()
                    ))));
                }
                raw_only.push(format!("{} ({})", info.name, info.ggml_type));
            }
        }
        println!(
            "read {dequantized} tensor(s) as f32 ({total_values} values, {non_finite} non-finite), {} tensor(s) as raw bytes only",
            raw_only.len()
        );
        if !raw_only.is_empty() {
            println!("raw-only types (not dequantizable yet):");
            for item in &raw_only {
                println!("  {item}");
            }
        }
        println!("check passed");
    }

    Ok(())
}

fn main() -> ExitCode {
    let args = parse_args();
    match run(&args) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("error: {error}");
            ExitCode::FAILURE
        }
    }
}
