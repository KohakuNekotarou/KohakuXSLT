//! The C entry points of Kohaku XSLT (`source/include/kx/kx_c.h`), which the InDesign plug-ins call. Strings
//! are UTF-8. A panic inside the library is caught at the entry point and reported as a failure: nothing unwinds
//! into the caller, and the default panic message (written to a console the plug-in does not have) is switched off.
//! The unsafe code is the boundary itself: reading the caller's pointers and handing strings back.
//!
//! The library's Rust code allocates through kx-alloc, which counts what each thread holds: a job is stopped for
//! what it holds as well as for what it makes (kx::xpath::Limits::held).

use std::ffi::{CStr, CString, c_char, c_int};
use std::panic::{self, AssertUnwindSafe};
use std::sync::{Arc, Once, OnceLock};

use kx::api::Host;

mod job;

pub use job::*;

fn quiet_panics() {
    static QUIET: Once = Once::new();
    QUIET.call_once(|| panic::set_hook(Box::new(|_| {})));
}

/// Runs work; a panic in it gives fallback instead.
pub(crate) fn guarded<T>(fallback: T, work: impl FnOnce() -> T) -> T {
    quiet_panics();
    panic::catch_unwind(AssertUnwindSafe(work)).unwrap_or(fallback)
}

/// A string for the caller to own (kx_free_string gives it back); an interior NUL ends it.
pub(crate) fn give(text: &str) -> *mut c_char {
    let end = text.find('\0').unwrap_or(text.len());
    CString::new(&text[..end]).map_or(std::ptr::null_mut(), CString::into_raw)
}

/// Stores `text` in `*target` when target is not null.
///
/// # Safety
/// target must be null or point to a writable `char*`.
unsafe fn put(target: *mut *mut c_char, text: &str) {
    if !target.is_null() {
        // SAFETY: the caller passes a valid pointer to a char* or null (checked above).
        unsafe { *target = give(text) };
    }
}

/// A caller's NUL-terminated UTF-8 string.
///
/// # Safety
/// p must be null or point to a NUL-terminated string that stays valid during the call.
pub(crate) unsafe fn text_arg<'a>(p: *const c_char, what: &str) -> Result<&'a str, String> {
    if p.is_null() {
        return Err(format!("{what} is NULL"));
    }
    // SAFETY: p is not null and, by the contract above, NUL-terminated.
    unsafe { CStr::from_ptr(p) }.to_str().map_err(|_| format!("{what} is not UTF-8"))
}

/// Runs `work` for an entry point that reports through `error`: 1 when it returned Ok, 0 (with the message in
/// `*error`) when it returned Err or panicked.
///
/// # Safety
/// error must be null or point to a writable `char*`.
pub(crate) unsafe fn reported(error: *mut *mut c_char, work: impl FnOnce() -> Result<(), String>) -> c_int {
    let outcome = guarded(Err("an internal error of Kohaku XSLT stopped the work".to_owned()), work);
    match outcome {
        Ok(()) => 1,
        Err(message) => {
            // SAFETY: passed on from the caller's contract.
            unsafe { put(error, &message) };
            0
        }
    }
}

pub(crate) fn host() -> Host {
    Host { decoder: Some(Arc::new(|name: &str, bytes: &[u8]| kx_win::decode_code_page(name, bytes))) }
}

/// The library's name and version, "Kohaku XSLT <major>.<minor>.<patch>". The library owns the string.
#[unsafe(no_mangle)]
pub extern "C" fn kx_version() -> *const c_char {
    static VERSION: OnceLock<CString> = OnceLock::new();
    VERSION.get_or_init(|| CString::new(kx::version()).unwrap_or_default()).as_ptr()
}

/// Gives back a string the library returned (null is fine).
///
/// # Safety
/// s must be null or a string this library returned and not yet given back.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn kx_free_string(s: *mut c_char) {
    if !s.is_null() {
        // SAFETY: by the contract above, s came from CString::into_raw in `give` and is given back once.
        drop(unsafe { CString::from_raw(s) });
    }
}

/// Reads an XML file and writes it back out as UTF-8 XML.
///
/// # Safety
/// The paths must be null or NUL-terminated; error must be null or point to a writable `char*`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn kx_copy_xml_file(in_path: *const c_char, out_path: *const c_char, error: *mut *mut c_char) -> c_int {
    // SAFETY: passed on from the caller's contract.
    unsafe {
        reported(error, || {
            let input = text_arg(in_path, "the input path")?;
            let output = text_arg(out_path, "the output path")?;
            kx::api::copy_xml_file(input, output, &host())
        })
    }
}

/// Parses an XML file.
///
/// # Safety
/// path must be null or NUL-terminated; error must be null or point to a writable `char*`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn kx_check_xml_file(path: *const c_char, error: *mut *mut c_char) -> c_int {
    // SAFETY: passed on from the caller's contract.
    unsafe { reported(error, || kx::api::check_xml_file(text_arg(path, "the path")?, &host())) }
}

/// kx_copy_xml_file in memory.
///
/// # Safety
/// bytes must point to length readable bytes (or be null with length 0); base_uri must be null or NUL-terminated;
/// out and error must each be null or point to a writable `char*`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn kx_copy_xml(bytes: *const c_char, length: usize, base_uri: *const c_char, out: *mut *mut c_char, error: *mut *mut c_char) -> c_int {
    // SAFETY: passed on from the caller's contract.
    unsafe {
        reported(error, || {
            let input: &[u8] = if bytes.is_null() || length == 0 {
                &[]
            } else {
                // SAFETY: bytes points to length readable bytes, by the contract above.
                std::slice::from_raw_parts(bytes.cast::<u8>(), length)
            };
            let base = if base_uri.is_null() { "" } else { text_arg(base_uri, "the base URI")? };
            let xml = kx::api::copy_xml(input, base, &host())?;
            put(out, &xml);
            Ok(())
        })
    }
}

/// The path to write the secondary result at uri to, when the principal result goes to principal_path
/// (kx::host::secondary_result_path), for the caller to give back; null with *error set when it is not to be
/// written there.
///
/// # Safety
/// principal_path and uri must be null or NUL-terminated; error must be null or point to a writable `char*`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn kx_secondary_path(principal_path: *const c_char, uri: *const c_char, error: *mut *mut c_char) -> *mut c_char {
    let mut path = std::ptr::null_mut();
    // SAFETY: passed on from the caller's contract.
    unsafe {
        reported(error, || {
            let principal = text_arg(principal_path, "the principal result's path")?;
            let uri = text_arg(uri, "the secondary result's URI")?;
            let found = kx::host::secondary_result_path(std::path::Path::new(principal), uri)?;
            path = give(&found.to_string_lossy());
            Ok(())
        });
    }
    path
}

/// For tests of the boundary: panics inside the library and returns -1, as every entry point does on a panic.
#[unsafe(no_mangle)]
pub extern "C" fn kx_selftest_panic() -> c_int {
    guarded(-1, || {
        let empty: Vec<c_int> = Vec::new();
        empty[usize::from(empty.is_empty())]
    })
}

#[cfg(test)]
mod tests {
    use std::ffi::{CStr, CString, c_char};

    use super::{kx_free_string, kx_secondary_path};

    /// kx_secondary_path's answer: Ok(path) or Err(error), the strings given back.
    fn secondary(principal: Option<&str>, uri: Option<&str>) -> Result<String, String> {
        let principal = principal.map(|p| CString::new(p).unwrap());
        let uri = uri.map(|u| CString::new(u).unwrap());
        let mut error: *mut c_char = std::ptr::null_mut();
        // SAFETY: the strings are NUL-terminated or null, error points to a char*, and what comes back is given back.
        unsafe {
            let path = kx_secondary_path(principal.as_ref().map_or(std::ptr::null(), |p| p.as_ptr()), uri.as_ref().map_or(std::ptr::null(), |u| u.as_ptr()), &raw mut error);
            let take = |s: *mut c_char| (!s.is_null()).then(|| CStr::from_ptr(s).to_string_lossy().into_owned());
            let (path_text, error_text) = (take(path), take(error));
            kx_free_string(path);
            kx_free_string(error);
            match (path_text, error_text) {
                (Some(path), None) => Ok(path),
                (None, Some(error)) => Err(error),
                other => panic!("a path and an error together, or neither: {other:?}"),
            }
        }
    }

    #[test]
    fn a_secondary_result_has_a_path_only_under_the_principal_results_folder() {
        assert_eq!(secondary(Some("C:/w/out/main.xml"), Some("file:///C:/w/out/sub/b%20c.xml")), Ok(r"C:\w\out\sub\b c.xml".to_owned()));
        let refused = secondary(Some("C:/w/out/main.xml"), Some("file:///C:/w/out/../a.xml")).unwrap_err();
        assert!(refused.contains("is not written"), "{refused}");
        assert!(secondary(Some("C:/w/out/main.xml"), Some("http://e.x/a.xml")).is_err());
        assert!(secondary(None, Some("file:///C:/w/out/a.xml")).unwrap_err().contains("NULL"));
        assert!(secondary(Some("C:/w/out/main.xml"), None).unwrap_err().contains("NULL"));
    }
}
