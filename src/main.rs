use std::env;
use std::fs;
use std::io;
use std::process;

use swan::driver::{check_source, run_source};
use swan::lsp::run_stdio_lsp;

fn print_usage() {
    eprintln!("Swan 0.0.1");
    eprintln!("Usage:");
    eprintln!("  swan run <file.swan>    Type-check and execute a Swan program");
    eprintln!("  swan check <file.swan>  Lex, parse, resolve, and type-check a Swan program");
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
    let path = &args[2];

    let source = match fs::read_to_string(path) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("error: failed to read `{}`: {}", path, e);
            process::exit(1);
        }
    };

    let result = match cmd {
        "check" => check_source(path, &source),
        "run" => {
            let mut stdout = io::stdout().lock();
            run_source(path, &source, &mut stdout)
        }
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
