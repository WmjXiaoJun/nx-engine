//! `nx_image_diff <a.png> <b.png> [--threshold N] [--out diff.png] [--json]`

use std::path::PathBuf;
use std::process::ExitCode;

use nx_image_diff::diff_png_files;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut positional: Vec<String> = Vec::new();
    let mut threshold: u8 = 0;
    let mut out: Option<PathBuf> = None;
    let mut json = false;
    let mut index = 0;
    while index < args.len() {
        match args[index].as_str() {
            "--threshold" => {
                index += 1;
                match args.get(index).and_then(|value| value.parse::<u8>().ok()) {
                    Some(value) => threshold = value,
                    None => {
                        eprintln!("--threshold expects an integer 0..=255");
                        return ExitCode::from(2);
                    }
                }
            }
            "--out" => {
                index += 1;
                out = args.get(index).map(PathBuf::from);
            }
            "--json" => json = true,
            other if other.starts_with("--") => {
                eprintln!("unknown option: {other}");
                return ExitCode::from(2);
            }
            other => positional.push(other.to_string()),
        }
        index += 1;
    }
    if positional.len() != 2 {
        eprintln!("usage: nx_image_diff <a.png> <b.png> [--threshold N] [--out diff.png] [--json]");
        return ExitCode::from(2);
    }
    match diff_png_files(
        PathBuf::from(&positional[0]).as_path(),
        PathBuf::from(&positional[1]).as_path(),
        threshold,
        out.as_deref(),
    ) {
        Ok(diff) => {
            if json {
                println!("{}", serde_json::to_string_pretty(&diff).unwrap());
            } else {
                println!(
                    "{}x{}: {} / {} pixels changed ({:.3}%), mean abs error {:.4}, max abs error {}, bbox {:?}",
                    diff.width,
                    diff.height,
                    diff.changed_pixels,
                    diff.total_pixels,
                    diff.changed_ratio * 100.0,
                    diff.mean_abs_error,
                    diff.max_abs_error,
                    diff.bbox
                );
                if let Some(out) = &out {
                    println!("diff image: {}", out.display());
                }
            }
            ExitCode::SUCCESS
        }
        Err(error) => {
            if json {
                println!(
                    "{}",
                    serde_json::json!({"ok": false, "error": error.to_string()})
                );
            } else {
                eprintln!("{error}");
            }
            ExitCode::from(3)
        }
    }
}
