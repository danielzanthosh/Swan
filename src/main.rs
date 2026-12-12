use std::env;
use std::fs;
use std::io;
use std::path::Path;
use std::process;

use swan::driver::{check_file, run_file};
use swan::fmt::format_source;
use swan::lsp::run_stdio_lsp;

fn print_usage() {
    eprintln!("Swan 0.1.0");
    eprintln!("Usage:");
    eprintln!("  swan run <file.swan>    Type-check and execute a Swan program");
    eprintln!("  swan check <file.swan>  Lex, parse, resolve, type-check, and ownership-check");
    eprintln!("  swan fmt <file.swan>    Format a Swan source file in-place");
    eprintln!("  swan lsp                Start the Swan Language Server over stdio");
}

fn main() {
    let args: Vec<String> = env::args().collect();
    if args.len() == 2 && args[1] == "lsp" {
        if let Err(e) = run_stdio_lsp() {
            eprintln!("lsp error: {}", e);
            process::exit(1);
        }
        return;
    }

    if args.len() != 3 {
        print_usage();
        process::exit(2);
    }

    let cmd = args[1].as_str();
    let path = Path::new(&args[2]);

    let result = match cmd {
        "check" => check_file(path),
        "run" => {
            let mut stdout = io::stdout().lock();
            run_file(path, &mut stdout)
        }
        "fmt" => match fs::read_to_string(path) {
            Ok(src) => {
                let formatted = format_source(&src);
                fs::write(path, formatted)
                    .map_err(|e| format!("error: failed to write `{}`: {}\n", path.display(), e))
            }
            Err(e) => Err(format!("error: failed to read `{}`: {}\n", path.display(), e)),
        },
        _ => {
            print_usage();
            process::exit(2);
        }
    };

    if let Err(err_msg) = result {
        eprint!("{}", err_msg);
        process::exit(1);
    }
}
