//! kxtest: the W3C test-suite runner of Kohaku XSLT (the unit tests are `cargo test`).
#![forbid(unsafe_code)]

use std::process::ExitCode;

fn main() -> ExitCode {
    eprintln!("{}: usage: kxtest <command> ... (the commands come with the suite readers)", kx::version());
    ExitCode::from(2)
}
