use std::io::{self, BufReader, Write};

use nx_mcp::{HttpStudio, McpServer, SERVER_NAME, SERVER_VERSION, run_stdio};

const DEFAULT_URL: &str = "http://127.0.0.1:4180";

fn print_help() {
    let mut out = io::stdout().lock();
    let _ = writeln!(
        out,
        "{SERVER_NAME} {SERVER_VERSION} — NX Studio MCP bridge (stdio)\\n\\n\
Usage:\\n  nx-mcp [--url http://127.0.0.1:4180]\\n\\n\
Environment:\\n  NX_STUDIO_URL   Studio base URL (default {DEFAULT_URL})\\n\\n\
The server speaks MCP JSON-RPC over stdin/stdout (newline-delimited).\\n\
Start nx-studio-server first, then point your MCP client at this binary.\\n\
See crates/nx_mcp/README.md for client configuration and the tool list."
    );
}

fn main() {
    let mut args = std::env::args().skip(1);
    let mut url = std::env::var("NX_STUDIO_URL").unwrap_or_else(|_| DEFAULT_URL.to_string());
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--help" | "-h" => {
                print_help();
                return;
            }
            "--version" | "-V" => {
                println!("{SERVER_NAME} {SERVER_VERSION}");
                return;
            }
            "--url" => match args.next() {
                Some(value) => url = value,
                None => {
                    eprintln!("nx-mcp: --url requires a value");
                    std::process::exit(2);
                }
            },
            other => {
                eprintln!("nx-mcp: unknown argument `{other}` (try --help)");
                std::process::exit(2);
            }
        }
    }
    let studio = match HttpStudio::new(&url) {
        Ok(studio) => studio,
        Err(error) => {
            eprintln!("nx-mcp: {error}");
            std::process::exit(2);
        }
    };
    eprintln!("nx-mcp {SERVER_VERSION}: MCP stdio bridge -> {url}");
    let mut server = McpServer::new(studio);
    let stdin = io::stdin();
    let stdout = io::stdout();
    if let Err(error) = run_stdio(&mut server, BufReader::new(stdin.lock()), stdout.lock()) {
        eprintln!("nx-mcp: stdio error: {error}");
        std::process::exit(1);
    }
}
