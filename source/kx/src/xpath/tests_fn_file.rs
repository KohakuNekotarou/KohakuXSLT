//! The EXPath File 1.0 functions that read (file:), and arch:from-files: files in a folder of the test's own, read
//! under it as a read root, with no read roots, and with nothing to read. The EXPath test set (expath-file) runs
//! through kxtest's qt3run; most of its cases write files, which this version does not.

use std::path::{MAIN_SEPARATOR_STR, Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};

use super::context::Limits;
use super::expath::{ARCH_NAMESPACE, BIN_NAMESPACE, FILE_NAMESPACE};
use super::resources::{FileAccess, Resources};
use super::test_helpers::{EvalSetup, run_with};
use crate::host::file_uri_of;

/// A folder of the test's own: a.txt, sub/b.bin, sub/deeper/c.txt.
fn folder() -> PathBuf {
    static NEXT: AtomicU32 = AtomicU32::new(0);
    let dir = std::env::temp_dir().join(format!("kx-file-{}-{}", std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed)));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("sub").join("deeper")).unwrap();
    std::fs::write(dir.join("a.txt"), "one\ntwo\r\nthree\n").unwrap();
    std::fs::write(dir.join("sub").join("b.bin"), [0u8, 1, 2, 255]).unwrap();
    std::fs::write(dir.join("sub").join("deeper").join("c.txt"), "c").unwrap();
    dir
}

fn setup(dir: &Path, file: Option<FileAccess>) -> EvalSetup {
    EvalSetup {
        namespaces: vec![("file".into(), FILE_NAMESPACE.into()), ("arch".into(), ARCH_NAMESPACE.into()), ("bin".into(), BIN_NAMESPACE.into())],
        base_uri: format!("{}/q.xq", file_uri_of(dir)),
        resources: Some(Arc::new(Resources { file, ..Resources::files() })),
        ..EvalSetup::default()
    }
}

fn rooted(dir: &Path) -> FileAccess {
    FileAccess { read_roots: Some(vec![dir.to_path_buf()]), ..FileAccess::default() }
}

/// "a/b" with the system's separator.
fn native(path: &str) -> String {
    path.replace('/', MAIN_SEPARATOR_STR)
}

fn strings(values: &[&str]) -> String {
    values.iter().map(|v| format!("string \"{}\"", native(v))).collect::<Vec<_>>().join(", ")
}

fn check(setup: &EvalSetup, cases: &[(&str, String)]) {
    for (expression, expected) in cases {
        assert_eq!(run_with(expression, setup), *expected, "{expression}");
    }
}

#[test]
fn reads_under_a_read_root() {
    let dir = folder();
    let s = setup(&dir, Some(rooted(&dir)));
    check(&s, &[
        ("file:exists('a.txt')", "boolean true".into()),
        ("file:exists('nothing.txt')", "boolean false".into()),
        ("file:is-dir('sub'), file:is-file('sub'), file:is-file('sub/b.bin')", "boolean true, boolean false, boolean true".into()),
        ("file:size('a.txt'), file:size('sub')", "integer 15, integer 0".into()),
        ("year-from-dateTime(file:last-modified('a.txt')) ge 2020", "boolean true".into()),
        ("file:read-text('a.txt')", "string \"one\ntwo\r\nthree\n\"".into()),
        ("file:read-text-lines('a.txt')", "string \"one\", string \"two\", string \"three\"".into()),
        ("string(xs:hexBinary(file:read-binary('a.txt', 4, 3)))", "string \"74776F\"".into()),
        ("string(xs:hexBinary(file:read-binary('sub/b.bin', 2)))", "string \"02FF\"".into()),
        ("file:read-binary('a.txt', 10, 10)", "out-of-range".into()),
        ("file:read-binary('a.txt', -1)", "out-of-range".into()),
        ("file:read-binary('sub')", "is-dir".into()),
        ("file:read-text('nothing.txt')", "not-found".into()),
        ("file:size('nothing.txt')", "not-found".into()),
        ("file:read-text('a.txt', 'NOT-AN-ENCODING')", "unknown-encoding".into()),
        ("file:read-text('sub/b.bin')", "io-error".into()),
        ("file:list('.')", strings(&["a.txt", "sub/"])),
        ("file:list('.', true())", strings(&["a.txt", "sub/", "sub/b.bin", "sub/deeper/", "sub/deeper/c.txt"])),
        ("file:list('.', true(), '*.txt')", strings(&["a.txt", "sub/deeper/c.txt"])),
        ("file:list('.', false(), '?.*')", strings(&["a.txt"])),
        ("file:list('a.txt')", "no-dir".into()),
        ("count(file:children('sub')), ends-with(file:children('sub')[2], file:dir-separator())", "integer 2, boolean true".into()),
        ("file:name('sub/b.bin'), file:name('sub/'), file:name('/'), file:name('.')", "string \"b.bin\", string \"sub\", string \"\", string \".\"".into()),
        ("ends-with(file:current-dir(), file:dir-separator()), file:current-dir() = file:resolve-path('.')", "boolean true, boolean true".into()),
        ("file:current-dir() = file:base-dir()", "boolean true".into()),
        ("ends-with(file:parent('sub/b.bin'), concat('sub', file:dir-separator()))", "boolean true".into()),
        ("ends-with(file:path-to-native('sub/./deeper//c.txt'), concat('deeper', file:dir-separator(), 'c.txt'))", "boolean true".into()),
        ("ends-with(file:path-to-uri('sub/a b.txt'), '/sub/a%20b.txt'), starts-with(file:path-to-uri('x'), 'file:/')", "boolean true, boolean true".into()),
        ("file:path-to-native('nothing.txt')", "not-found".into()),
        ("file:exists(file:path-to-uri('a.txt'))", "boolean true".into()),
        // Outside the read root, as written or by "..".
        ("file:exists('..')", "io-error".into()),
        ("file:read-text('../a.txt')", "io-error".into()),
        ("file:read-text('http://example.com/a.txt')", "invalid-path".into()),
        ("file:temp-dir()", "io-error".into()),
        ("file:write-text('x.txt', 'x')", "KXNI0001".into()),
        ("file:delete('a.txt')", "KXNI0001".into()),
        // arch:from-files: a file by its path, a folder by its path and the paths under it.
        ("arch:entry-names(arch:from-files(('a.txt', 'sub')))", "string \"a.txt\", string \"sub/b.bin\", string \"sub/deeper/\", string \"sub/deeper/c.txt\"".into()),
        ("arch:extract-text(arch:from-files('./a.txt'), 'a.txt')", "string \"one\ntwo\r\nthree\n\"".into()),
        ("arch:from-files('nothing.txt')", "not-found".into()),
        ("arch:from-files('..')", "io-error".into()),
    ]);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn with_no_read_roots_files_are_read_but_no_folder_listed() {
    let dir = folder();
    let s = setup(&dir, Some(FileAccess::default()));
    check(&s, &[
        ("file:read-text-lines('a.txt')[2]", "string \"two\"".into()),
        ("file:exists('sub/deeper/c.txt')", "boolean true".into()),
        ("file:list('sub')", "io-error".into()),
        ("file:children('sub')", "io-error".into()),
        ("arch:from-files('sub')", "io-error".into()),
    ]);
    let current = FileAccess { current_dir: Some(dir.join("sub")), temp_dir: Some(dir.join("sub").join("deeper")), ..FileAccess::default() };
    check(&setup(&dir, Some(current)), &[
        ("string(xs:hexBinary(file:read-binary('b.bin')))", "string \"000102FF\"".into()),
        ("ends-with(file:temp-dir(), concat('deeper', file:dir-separator()))", "boolean true".into()),
    ]);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn with_nothing_to_read_only_paths_are_worked_out() {
    let dir = folder();
    let s = EvalSetup { resources: Some(Arc::new(Resources::none())), ..setup(&dir, None) };
    check(&s, &[
        ("file:exists('a.txt')", "io-error".into()),
        ("file:read-text('a.txt')", "io-error".into()),
        ("file:name('sub/b.bin')", "string \"b.bin\"".into()),
        ("ends-with(file:resolve-path('sub/b.bin'), 'b.bin')", "boolean true".into()),
    ]);
    let no_base = EvalSetup { base_uri: String::new(), ..s };
    check(&no_base, &[("file:current-dir()", "io-error".into()), ("file:base-dir()", "()".into()), ("file:resolve-path('x')", "invalid-path".into())]);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn what_is_read_counts_against_the_byte_limit() {
    let dir = folder();
    std::fs::write(dir.join("big.bin"), vec![7u8; 6000]).unwrap();
    let s = EvalSetup { limits: Limits { max_bytes: 4096, ..Limits::default() }, ..setup(&dir, Some(rooted(&dir))) };
    check(&s, &[
        ("bin:length(file:read-binary('big.bin', 0, 3000))", "integer 3000".into()),
        ("file:read-binary('big.bin')", "KXLM0003".into()),
    ]);
    let small = FileAccess { max_bytes: 100, ..rooted(&dir) };
    check(&setup(&dir, Some(small)), &[("file:read-binary('big.bin', 0, 101)", "io-error".into())]);
    let _ = std::fs::remove_dir_all(&dir);
}

#[cfg(unix)]
#[test]
fn a_link_out_of_the_read_root_is_not_followed() {
    let outside = folder();
    let dir = folder();
    std::os::unix::fs::symlink(outside.join("a.txt"), dir.join("out.txt")).unwrap();
    std::os::unix::fs::symlink(outside.join("sub"), dir.join("out")).unwrap();
    let s = setup(&dir, Some(rooted(&dir)));
    check(&s, &[
        ("file:read-text('out.txt')", "io-error".into()),
        ("file:list('out')", "io-error".into()),
        ("file:list('.', true())", strings(&["a.txt", "out/", "out.txt", "sub/", "sub/b.bin", "sub/deeper/", "sub/deeper/c.txt"])),
    ]);
    let _ = std::fs::remove_dir_all(&dir);
    let _ = std::fs::remove_dir_all(&outside);
}
