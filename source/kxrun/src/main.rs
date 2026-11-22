//! kxrun: the command-line front of Kohaku XSLT. Arguments and output are UTF-8.
//!   kxrun version    the library's name and version
#![forbid(unsafe_code)]

use std::process::ExitCode;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.iter().map(String::as_str).collect::<Vec<_>>().as_slice() {
        ["version"] => {
            println!("{}", kx::version());
            ExitCode::SUCCESS
        }
        _ => {
            eprintln!("usage: kxrun version");
            ExitCode::from(2)
        }
    }
}
