# Kohaku XSLT (KX)

An XSLT 3.0 processor written from scratch in C++17, so that Adobe InDesign can use XSLT 3.0
(InDesign's own XSLT engine is XSLT 1.0 only). It is a static library with no dependency on the
InDesign SDK and no third-party code; the InDesign side lives in the KohakuTest (KT) plug-in, which
only connects the two.

Targets: XSLT 3.0, XPath 3.1, XDM 3.1, Functions and Operators 3.1, Serialization 3.1 - the basic
XSLT processor with the serialization, XPath 3.1 and higher-order functions features. Not planned:
streaming, schema awareness, XQuery.

Design: `docs/superpowers/specs/2026-11-18-xslt3-processor-design.md` in the SDK folder.

## Layout

- `source/include/kx/` - the public entry points (`kx.h`) a host includes.
- `source/core/`, `source/xml/`, `source/tree/`, `source/serialize/`, `source/api/` - the library.
- `source/host/` - the only place that calls the Windows API (file names, code-page decoding).
- `tests/` - the unit tests and the W3C test-suite tools, built into `kxtest.exe`.
- `tools/` - `kxrun.exe`, the command-line tool.
- `build/` - Visual Studio 2022 projects and `build.ps1`.

## Build

Windows, Visual Studio 2022 (v143), Release x64:

    powershell -NoProfile -ExecutionPolicy Bypass -File build/build.ps1

It builds `KohakuXSLT.lib`, `kxtest.exe` and `kxrun.exe` and runs the unit tests.
The W3C test suites (`w3c/qt3tests`, `w3c/xslt30-test`) are fetched next to the SDK
(`work/xslt3/suites/`), never into this repository.
