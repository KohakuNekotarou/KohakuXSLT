//! The C entry points of Kohaku XSLT (`source/include/kx/kx_c.h`), which the InDesign plug-ins call. Strings are
//! UTF-8. A panic inside the library is caught at the entry point and reported as a failure: nothing unwinds into
//! the caller, and the default panic message (written to a console the plug-in does not have) is switched off.

use std::ffi::{CString, c_char, c_int};
use std::panic::{self, AssertUnwindSafe};
use std::sync::{Once, OnceLock};

/// Runs work; a panic in it gives fallback instead.
fn guarded<T>(fallback: T, work: impl FnOnce() -> T) -> T {
    static QUIET: Once = Once::new();
    QUIET.call_once(|| panic::set_hook(Box::new(|_| {})));
    panic::catch_unwind(AssertUnwindSafe(work)).unwrap_or(fallback)
}

/// The library's name and version, "Kohaku XSLT <major>.<minor>.<patch>". The library owns the string.
#[unsafe(no_mangle)]
pub extern "C" fn kx_version() -> *const c_char {
    static VERSION: OnceLock<CString> = OnceLock::new();
    VERSION.get_or_init(|| CString::new(kx::version()).unwrap_or_default()).as_ptr()
}

/// For tests of the boundary: panics inside the library and returns -1, as every entry point does on a panic.
#[unsafe(no_mangle)]
pub extern "C" fn kx_selftest_panic() -> c_int {
    guarded(-1, || {
        let empty: Vec<c_int> = Vec::new();
        empty[usize::from(empty.is_empty())]
    })
}
