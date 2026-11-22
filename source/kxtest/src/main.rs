//! kxtest: the W3C test-suite runner of Kohaku XSLT (the unit tests are `cargo test`). "kxtest census <suite
//! root>" counts a W3C test suite's cases by dependency and lists the files the parser rejects.
#![forbid(unsafe_code)]

use std::process::ExitCode;

const USAGE: &str = "usage: kxtest census <suite root>";

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args_os().map(|a| a.to_string_lossy().into_owned()).collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    match args.as_slice() {
        [_, "census", root] => ExitCode::from(kxtest::catalog::run_census(root)),
        _ => {
            eprintln!("{}\n{USAGE}", kx::version());
            ExitCode::from(2)
        }
    }
}
