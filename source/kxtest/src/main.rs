//! kxtest: the W3C test-suite runner of Kohaku XSLT (the unit tests are `cargo test`). "kxtest census <suite root>"
//! counts a W3C test suite's cases by dependency and lists the files the parser rejects; "kxtest qt3parse <qt3tests
//! root> <out.tsv>" parses every XPath 3.1 expression of qt3tests and sorts the outcomes; "kxtest qt3run" runs
//! qt3tests and judges every case, "kxtest qt3compare" compares two runs; "kxtest normtest <TestNorm.pl>" checks
//! Unicode normalization against NormalizationTest.txt; "kxtest xsdrun" runs the XML Schema test suite.
#![forbid(unsafe_code)]

use std::process::ExitCode;

use kxtest::qt3run::{Qt3RunOptions, compare_qt3, run_qt3};

const USAGE: &str = "usage: kxtest census <suite root> | qt3parse <qt3tests root> <out.tsv>\n       | qt3run <qt3tests root> <out.tsv> [--prefix p] [--set s] [--case c] | qt3compare <before.tsv> <after.tsv>\n       | normtest <TestNorm.pl> | x30run <xslt30-test root> <out.tsv> [--set s] [--case c] | x30compare <before.tsv> <after.tsv>\n       | xsdrun <xsdtests root> <out.tsv> [--suite f] [--version 1.0|1.1] [--choose token] [--set s] [--group g]";

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args_os().map(|a| a.to_string_lossy().into_owned()).collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    match args.as_slice() {
        [_, "census", root] => ExitCode::from(kxtest::catalog::run_census(root)),
        [_, "qt3parse", root, out] => ExitCode::from(kxtest::qt3::run_qt3_parse(root, out)),
        [_, "qt3run", root, out, rest @ ..] => {
            let mut options = Qt3RunOptions::default();
            for pair in rest.chunks(2) {
                match pair {
                    ["--prefix", p] => options.prefix = (*p).to_owned(),
                    ["--set", s] => options.set = (*s).to_owned(),
                    ["--case", c] => options.test_case = (*c).to_owned(),
                    _ => {}
                }
            }
            println!("ICU: {}", kx_win::icu::description());
            ExitCode::from(run_qt3(root, out, &options))
        }
        [_, "qt3compare", before, after] => ExitCode::from(compare_qt3(before, after)),
        [_, "normtest", path] => ExitCode::from(kxtest::normtest::run_normtest(path)),
        [_, "x30run", root, out, rest @ ..] => {
            let mut options = kxtest::x30run::X30RunOptions::default();
            for pair in rest.chunks(2) {
                match pair {
                    ["--set", s] => options.set = (*s).to_owned(),
                    ["--case", c] => options.test_case = (*c).to_owned(),
                    _ => {}
                }
            }
            println!("ICU: {}", kx_win::icu::description());
            ExitCode::from(kxtest::x30run::run_x30(root, out, &options))
        }
        [_, "x30compare", before, after] => ExitCode::from(compare_qt3(before, after)),
        [_, "xsdrun", root, out, rest @ ..] => {
            let mut options = kxtest::xsdrun::XsdRunOptions::default();
            for pair in rest.chunks(2) {
                match pair {
                    ["--suite", f] => options.suite = (*f).to_owned(),
                    ["--version", v] => options.version = (*v).to_owned(),
                    ["--choose", t] => options.choose.push((*t).to_owned()),
                    ["--set", s] => options.set = (*s).to_owned(),
                    ["--group", g] => options.group = (*g).to_owned(),
                    _ => {}
                }
            }
            ExitCode::from(kxtest::xsdrun::run_xsd(root, out, &options, &mut kxtest::xsdrun::NoValidator))
        }
        _ => {
            eprintln!("{}\n{USAGE}", kx::version());
            ExitCode::from(2)
        }
    }
}
