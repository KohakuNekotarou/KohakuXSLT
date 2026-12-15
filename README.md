# Kohaku XSLT (KX)

An XSLT 3.0 processor written from scratch, so that Adobe InDesign can use XSLT 3.0 (InDesign's own XSLT
engine is XSLT 1.0 only). It is written in Rust without unsafe code and without other crates, so that the XML
and stylesheets it reads cannot corrupt the memory of InDesign, in whose process it runs. The InDesign
plug-ins that use it are C++, as the InDesign SDK requires; they call the processor through a small C
interface.

Targets: XSLT 3.0, XPath 3.1, XDM 3.1, Functions and Operators 3.1, Serialization 3.1 - the basic
XSLT processor with the serialization, XPath 3.1 and higher-order functions features. Planned later:
streaming and schema awareness. Not planned: XQuery. Also: ISO Schematron validation with the XSLT query
bindings (xslt, xslt2, xslt3), the report in SVRL (`kxrun schematron`).

## Layout

- `source/kx/` - the processor (`#![forbid(unsafe_code)]`).
- `source/kx-win/` - the only code that calls the Windows API (legacy encodings).
- `source/kx-capi/` - the C entry points (`kohaku_xslt.lib`), and `cpp/capi_test.cpp`, which calls them the
  way a plug-in does.
- `source/include/kx/` - what a plug-in includes: `kx_c.h`, the C interface, and `kx.h`, C++ functions inline
  over it.
- `source/kxtest/` - the W3C test-suite runner; `source/kxrun/` - the command-line tool.
- `build/build.ps1` - builds and tests everything.

The C++ processor this replaced is kept under the tag `cpp-m1c-t4`. The Rust one reached
it before the C++ was removed: every C++ test is a Rust test with the same expectations, and `kxtest qt3run`
gives the same verdicts and details on the whole of w3c/qt3tests.

## Build

Windows, Rust 1.100.0 (`rust-toolchain.toml`), and Visual Studio with the MSVC 14.42 toolset (the one the
InDesign SDK builds plug-ins with) for the C++ side:

    powershell -NoProfile -ExecutionPolicy Bypass -File build/build.ps1

It runs `cargo build --release` and `cargo test --release`, then builds `capi_test.cpp` with MSVC 14.42
(/MD /EHsc /vmg) against `kohaku_xslt.lib` and runs it. The W3C test suites
(https://github.com/w3c/qt3tests and https://github.com/w3c/xslt30-test), and the Schematron one
(https://github.com/rkottmann/schxslt-testsuite, `kxtest schrun`), are fetched separately, never into this
repository.

## License

MIT - see `LICENSE`. The Unicode tables (`source/kx/src/regex/unicode_tables.rs` and
`source/kx/src/unicode/normalization_tables.rs`) are generated from the Unicode Character Database, whose licence
is in `LICENSE-UNICODE`.

Use it at your own risk.
