//! InDesign's ICU (International Components for Unicode) for the Unicode Collation Algorithm: the icuuc<N>.dll and
//! icuin<N>.dll InDesign installs (77 in InDesign 2026), loaded at run time - not shipped with Kohaku XSLT - from the
//! folder of the program that runs (InDesign itself, for a plug-in: the copies it has loaded already), from the
//! folder KX_ICU_DIR names, or from the newest "Adobe InDesign <year>" folder under Program Files. The functions are
//! ICU's C API, their forms as the SDK's external/icu/include/unicode headers (ucol.h, usearch.h, uloc.h, uchar.h,
//! uversion.h) declare them, exported with the version in the name (ucol_open_77); without every one of them there is
//! no ICU, and the UCA falls back (kx::collation). One call at a time uses a collator (a Mutex); strings go to ICU as
//! UTF-8 to compare and as UTF-16 for keys and searches, and a match's UTF-16 positions come back as byte offsets.

use std::cmp::Ordering;
use std::ffi::{CStr, CString, c_char, c_void};
use std::ops::Range;
use std::os::windows::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};

use kx::collation::Collator;
use kx::collation::uca::{Alternate, CaseFirst, MaxVariable, ReorderCode, Strength, UcaProvider, UcaRequest};
use kx::unicode::{Form, normalize};

type Module = *mut c_void;
const LOAD_WITH_ALTERED_SEARCH_PATH: u32 = 0x0000_0008;

#[link(name = "kernel32")]
unsafe extern "system" {
    fn LoadLibraryExW(file_name: *const u16, file: *mut c_void, flags: u32) -> Module;
    fn GetProcAddress(module: Module, name: *const c_char) -> *mut c_void;
}

/// UErrorCode (utypes.h): above 0 a failure, below 0 a warning.
type ErrorCode = i32;

// UColAttribute and UColAttributeValue (ucol.h).
const FRENCH_COLLATION: i32 = 0;
const ALTERNATE_HANDLING: i32 = 1;
const CASE_FIRST: i32 = 2;
const CASE_LEVEL: i32 = 3;
const NORMALIZATION_MODE: i32 = 4;
const STRENGTH: i32 = 5;
const NUMERIC_COLLATION: i32 = 7;
const PRIMARY: i32 = 0;
const SECONDARY: i32 = 1;
const TERTIARY: i32 = 2;
const QUATERNARY: i32 = 3;
const IDENTICAL: i32 = 15;
const ON: i32 = 17;
const SHIFTED: i32 = 20;
const NON_IGNORABLE: i32 = 21;
const LOWER_FIRST: i32 = 24;
const UPPER_FIRST: i32 = 25;
// UColReorderCode (ucol.h).
const REORDER_CODE_SPACE: i32 = 0x1000;
const REORDER_CODE_PUNCTUATION: i32 = 0x1001;
const REORDER_CODE_SYMBOL: i32 = 0x1002;
const REORDER_CODE_CURRENCY: i32 = 0x1003;
const REORDER_CODE_DIGIT: i32 = 0x1004;
/// UProperty UCHAR_SCRIPT (uchar.h).
const UCHAR_SCRIPT: i32 = 0x100A;
/// usearch.h.
const USEARCH_DONE: i32 = -1;
/// ULOC_FULLNAME_CAPACITY (uloc.h).
const LOCALE_CAPACITY: usize = 157;

// The functions' forms (U_EXPORT2 is the C calling convention). UVersionInfo is four bytes.
type GetVersion = unsafe extern "C" fn(*mut u8);
type ForLanguageTag = unsafe extern "C" fn(*const c_char, *mut c_char, i32, *mut i32, *mut ErrorCode) -> i32;
type GetPropertyValueEnum = unsafe extern "C" fn(i32, *const c_char) -> i32;
type Open = unsafe extern "C" fn(*const c_char, *mut ErrorCode) -> *mut c_void;
type Close = unsafe extern "C" fn(*mut c_void);
type SetAttribute = unsafe extern "C" fn(*mut c_void, i32, i32, *mut ErrorCode);
type SetMaxVariable = unsafe extern "C" fn(*mut c_void, i32, *mut ErrorCode);
type SetReorderCodes = unsafe extern "C" fn(*mut c_void, *const i32, i32, *mut ErrorCode);
type StrcollUtf8 = unsafe extern "C" fn(*const c_void, *const c_char, i32, *const c_char, i32, *mut ErrorCode) -> i32;
type GetSortKey = unsafe extern "C" fn(*const c_void, *const u16, i32, *mut u8, i32) -> i32;
type GetUcaVersion = unsafe extern "C" fn(*const c_void, *mut u8);
type SearchOpen = unsafe extern "C" fn(*const u16, i32, *const u16, i32, *const c_void, *mut c_void, *mut ErrorCode) -> *mut c_void;
type SearchStep = unsafe extern "C" fn(*mut c_void, *mut ErrorCode) -> i32;
type SearchMatchedLength = unsafe extern "C" fn(*const c_void) -> i32;
type GetSampleString = unsafe extern "C" fn(i32, *mut u16, i32, *mut ErrorCode) -> i32;

struct Functions {
    u_get_version: GetVersion,
    u_get_unicode_version: GetVersion,
    uloc_for_language_tag: ForLanguageTag,
    u_get_property_value_enum: GetPropertyValueEnum,
    uscript_get_sample_string: GetSampleString,
    ucol_open: Open,
    ucol_close: Close,
    ucol_set_attribute: SetAttribute,
    ucol_set_max_variable: SetMaxVariable,
    ucol_set_reorder_codes: SetReorderCodes,
    ucol_strcoll_utf8: StrcollUtf8,
    ucol_get_sort_key: GetSortKey,
    ucol_get_uca_version: GetUcaVersion,
    usearch_open_from_collator: SearchOpen,
    usearch_first: SearchStep,
    usearch_next: SearchStep,
    usearch_last: SearchStep,
    usearch_previous: SearchStep,
    usearch_get_matched_length: SearchMatchedLength,
    usearch_close: Close,
}

/// The address of ICU's export name_<version>.
fn symbol(module: Module, name: &str, version: u32) -> Option<*mut c_void> {
    let name = CString::new(format!("{name}_{version}")).ok()?;
    // SAFETY: module is a loaded DLL's handle, never freed; name is a NUL-terminated ASCII string.
    let address = unsafe { GetProcAddress(module, name.as_ptr()) };
    (!address.is_null()).then_some(address)
}

macro_rules! resolve {
    ($module:expr, $version:expr, $name:literal, $form:ty) => {{
        let address = symbol($module, $name, $version)?;
        // SAFETY: address is ICU's export of that name, a C function whose declaration in the header is $form.
        unsafe { std::mem::transmute::<*mut c_void, $form>(address) }
    }};
}

/// The DLL at path (absolute), its dependencies looked for in its folder; one already loaded is the same handle.
fn load_library(path: &Path) -> Option<Module> {
    let wide: Vec<u16> = path.as_os_str().encode_wide().chain(std::iter::once(0)).collect();
    // SAFETY: wide is a NUL-terminated UTF-16 path; no file handle is passed.
    let module = unsafe { LoadLibraryExW(wide.as_ptr(), std::ptr::null_mut(), LOAD_WITH_ALTERED_SEARCH_PATH) };
    (!module.is_null()).then_some(module)
}

/// The largest N for which folder holds both icuin<N>.dll and icuuc<N>.dll.
fn icu_version_in(folder: &Path) -> Option<u32> {
    let mut best = None;
    for entry in std::fs::read_dir(folder).ok()?.flatten() {
        let name = entry.file_name().to_string_lossy().to_ascii_lowercase();
        if let Some(digits) = name.strip_prefix("icuin").and_then(|r| r.strip_suffix(".dll"))
            && (1..=3).contains(&digits.len())
            && digits.bytes().all(|b| b.is_ascii_digit())
            && let Ok(n) = digits.parse::<u32>()
            && folder.join(format!("icuuc{n}.dll")).is_file()
        {
            best = best.max(Some(n));
        }
    }
    best
}

struct Icu {
    f: Functions,
    folder: PathBuf,
    version: [u8; 4],
    unicode: [u8; 4],
}

/// A UCollator, closed when dropped.
struct RawCollator {
    icu: Arc<Icu>,
    ptr: *mut c_void,
}

// SAFETY: a UCollator is not tied to the thread that opened it; IcuCollator lets one call at a time use it (a Mutex).
unsafe impl Send for RawCollator {}

impl Drop for RawCollator {
    fn drop(&mut self) {
        // SAFETY: ptr came from ucol_open and is closed once, here.
        unsafe { (self.icu.f.ucol_close)(self.ptr) }
    }
}

/// The UTF-16 units of s, and for each unit the byte offset of its character in s (usize::MAX for the second half of a
/// surrogate pair), with s.len() after the last.
fn utf16_with_offsets(s: &str) -> (Vec<u16>, Vec<usize>) {
    let mut units = Vec::with_capacity(s.len());
    let mut offsets = Vec::with_capacity(s.len() + 1);
    for (at, c) in s.char_indices() {
        let mut buffer = [0u16; 2];
        for (k, unit) in c.encode_utf16(&mut buffer).iter().enumerate() {
            units.push(*unit);
            offsets.push(if k == 0 { at } else { usize::MAX });
        }
    }
    offsets.push(s.len());
    (units, offsets)
}

/// A UStringSearch, closed when dropped.
struct Search<'c> {
    icu: &'c Icu,
    ptr: *mut c_void,
}

impl Drop for Search<'_> {
    fn drop(&mut self) {
        // SAFETY: ptr came from usearch_openFromCollator and is closed once, here.
        unsafe { (self.icu.f.usearch_close)(self.ptr) }
    }
}

impl RawCollator {
    fn open(icu: &Arc<Icu>, locale: &CStr) -> Result<Self, ErrorCode> {
        let mut status: ErrorCode = 0;
        // SAFETY: locale is NUL-terminated; status is writable.
        let ptr = unsafe { (icu.f.ucol_open)(locale.as_ptr(), &mut status) };
        if ptr.is_null() {
            return Err(status.max(1));
        }
        let raw = Self { icu: icu.clone(), ptr };
        if status > 0 { Err(status) } else { Ok(raw) }
    }

    fn checked(status: ErrorCode) -> Result<(), ErrorCode> {
        if status > 0 { Err(status) } else { Ok(()) }
    }

    fn set_attribute(&mut self, attribute: i32, value: i32) -> Result<(), ErrorCode> {
        let mut status = 0;
        // SAFETY: ptr is an open collator nothing else uses now (it is being set up); status is writable.
        unsafe { (self.icu.f.ucol_set_attribute)(self.ptr, attribute, value, &mut status) };
        Self::checked(status)
    }

    fn set_max_variable(&mut self, group: i32) -> Result<(), ErrorCode> {
        let mut status = 0;
        // SAFETY: as set_attribute.
        unsafe { (self.icu.f.ucol_set_max_variable)(self.ptr, group, &mut status) };
        Self::checked(status)
    }

    fn set_reorder_codes(&mut self, codes: &[i32]) -> Result<(), ErrorCode> {
        let length = i32::try_from(codes.len()).map_err(|_| 1)?;
        let mut status = 0;
        // SAFETY: as set_attribute; codes points to length readable int32_t values, which ICU copies.
        unsafe { (self.icu.f.ucol_set_reorder_codes)(self.ptr, codes.as_ptr(), length, &mut status) };
        Self::checked(status)
    }

    fn uca_version(&self) -> [u8; 4] {
        let mut version = [0u8; 4];
        // SAFETY: ptr is an open collator; version has the four bytes of a UVersionInfo.
        unsafe { (self.icu.f.ucol_get_uca_version)(self.ptr, version.as_mut_ptr()) };
        version
    }

    /// ICU's order of a and b (in code point order should ICU fail, or a string be over 2 GB).
    fn compare(&self, a: &str, b: &str) -> Ordering {
        let (Ok(la), Ok(lb)) = (i32::try_from(a.len()), i32::try_from(b.len())) else {
            return a.cmp(b);
        };
        let mut status = 0;
        // SAFETY: ptr is an open collator, used under the lock; a and b point to la and lb bytes of UTF-8.
        let result = unsafe { (self.icu.f.ucol_strcoll_utf8)(self.ptr, a.as_ptr().cast(), la, b.as_ptr().cast(), lb, &mut status) };
        if status > 0 {
            return a.cmp(b);
        }
        result.cmp(&0)
    }

    /// ICU's sort key of s, without its terminating zero (the UTF-8 octets should ICU fail).
    fn sort_key(&self, s: &str) -> Vec<u8> {
        let units: Vec<u16> = s.encode_utf16().collect();
        let Ok(length) = i32::try_from(units.len()) else {
            return s.as_bytes().to_vec();
        };
        // SAFETY: ptr is an open collator, used under the lock; units holds length UTF-16 units; a null result with
        // length 0 asks for the size only.
        let size = unsafe { (self.icu.f.ucol_get_sort_key)(self.ptr, units.as_ptr(), length, std::ptr::null_mut(), 0) };
        let Ok(capacity) = usize::try_from(size) else {
            return s.as_bytes().to_vec();
        };
        let mut key = vec![0u8; capacity];
        // SAFETY: as above, key holds size writable bytes.
        let written = unsafe { (self.icu.f.ucol_get_sort_key)(self.ptr, units.as_ptr(), length, key.as_mut_ptr(), size) };
        let written = usize::try_from(written).unwrap_or(0).min(capacity);
        key.truncate(written.saturating_sub(1));
        key
    }

    /// The byte range of the first (from_end: the last) match of pattern in text that accept takes.
    fn search(&self, text: &str, pattern: &str, from_end: bool, accept: impl Fn(&Range<usize>) -> bool) -> Option<Range<usize>> {
        let (units, offsets) = utf16_with_offsets(text);
        let wanted: Vec<u16> = pattern.encode_utf16().collect();
        let (Ok(text_length), Ok(pattern_length)) = (i32::try_from(units.len()), i32::try_from(wanted.len())) else {
            return None;
        };
        let f = &self.icu.f;
        let mut status = 0;
        // SAFETY: wanted and units hold pattern_length and text_length UTF-16 units and outlive the search, which
        // is closed (Search's drop) before they are; ptr is an open collator, used under the lock; no break iterator.
        let ptr = unsafe { (f.usearch_open_from_collator)(wanted.as_ptr(), pattern_length, units.as_ptr(), text_length, self.ptr, std::ptr::null_mut(), &mut status) };
        if ptr.is_null() {
            return None;
        }
        let search = Search { icu: &self.icu, ptr };
        if status > 0 {
            return None;
        }
        let (start, step) = if from_end { (f.usearch_last, f.usearch_previous) } else { (f.usearch_first, f.usearch_next) };
        // SAFETY (this and the calls below): search.ptr is the open search; status is writable.
        let mut index = unsafe { start(search.ptr, &mut status) };
        // Every step moves on; the count only guards against a search that would not.
        for _ in 0..=units.len() {
            if index == USEARCH_DONE || status > 0 {
                return None;
            }
            let length = unsafe { (f.usearch_get_matched_length)(search.ptr) };
            let range = usize::try_from(index).ok().zip(usize::try_from(length).ok()).and_then(|(s, l)| {
                let (begin, end) = (*offsets.get(s)?, *offsets.get(s.checked_add(l)?)?);
                (begin != usize::MAX && end != usize::MAX && begin <= end).then_some(begin..end)
            });
            if let Some(range) = range
                && accept(&range)
            {
                return Some(range);
            }
            index = unsafe { step(search.ptr, &mut status) };
        }
        None
    }
}

/// A collator of ICU's, as kx::collation uses one.
struct IcuCollator {
    raw: Mutex<RawCollator>,
    /// Blanked at the identical level: ICU compares at the tertiary level, then the NFD code points decide.
    identical_tiebreak: bool,
    /// The identical strength: a match ICU finds is taken only if it compares equal to the pattern.
    verify: bool,
    /// Not numeric: ICU's search matches collation elements, which a numeric collation's digits are not.
    units: bool,
}

impl IcuCollator {
    fn lock(&self) -> MutexGuard<'_, RawCollator> {
        // A panic while the lock was held leaves ICU's collator as it was.
        self.raw.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    fn compare_with(&self, raw: &RawCollator, a: &str, b: &str) -> Ordering {
        let order = raw.compare(a, b);
        if order == Ordering::Equal && self.identical_tiebreak { normalize(a, Form::Nfd).cmp(&normalize(b, Form::Nfd)) } else { order }
    }
}

impl Collator for IcuCollator {
    fn compare(&self, a: &str, b: &str) -> Ordering {
        let raw = self.lock();
        self.compare_with(&raw, a, b)
    }

    fn key(&self, s: &str) -> Vec<u8> {
        let mut key = self.lock().sort_key(s);
        if self.identical_tiebreak {
            // ICU's keys hold no zero byte; UTF-8's byte order is code point order.
            key.push(0);
            key.extend_from_slice(normalize(s, Form::Nfd).as_bytes());
        }
        key
    }

    fn has_units(&self) -> bool {
        self.units
    }

    fn find(&self, text: &str, pattern: &str, from_end: bool) -> Option<Range<usize>> {
        let raw = self.lock();
        raw.search(text, pattern, from_end, |range| !self.verify || self.compare_with(&raw, &text[range.clone()], pattern) == Ordering::Equal)
    }
}

/// InDesign's ICU as the UCA of kx::collation.
pub struct IcuProvider {
    icu: Arc<Icu>,
    uca: [u8; 4],
    /// "16.0.0".
    pub(crate) uca_version: String,
}

/// Whether the version a URI asks for is this UCA's: its dot-separated numbers the first of the UCA's.
fn version_matches(requested: &str, uca: [u8; 4]) -> bool {
    let parts: Vec<&str> = requested.split('.').collect();
    parts.len() <= 4 && parts.iter().zip(uca).all(|(p, v)| !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit()) && p.parse::<u8>() == Ok(v))
}

/// Err(what) without fallback; with it, what is left out.
fn refuse(fallback: bool, what: String) -> Result<(), String> {
    if fallback { Ok(()) } else { Err(what) }
}

impl IcuProvider {
    /// ICU's locale ID for a BCP 47 language tag (uloc_forLanguageTag), when ICU reads all of it.
    fn locale_of(&self, lang: &str) -> Option<CString> {
        let tag = CString::new(lang).ok()?;
        let mut buffer = [0 as c_char; LOCALE_CAPACITY + 1];
        let (mut parsed, mut status) = (0i32, 0);
        // SAFETY: tag is NUL-terminated; buffer has room for LOCALE_CAPACITY characters and a terminator.
        let length = unsafe { (self.icu.f.uloc_for_language_tag)(tag.as_ptr(), buffer.as_mut_ptr(), LOCALE_CAPACITY as i32, &mut parsed, &mut status) };
        if status > 0 || length <= 0 || usize::try_from(parsed).ok() != Some(lang.len()) {
            return None;
        }
        let bytes: Vec<u8> = buffer[..usize::try_from(length).ok()?.min(LOCALE_CAPACITY)].iter().map(|&c| c as u8).collect();
        CString::new(bytes).ok()
    }

    /// A character of the group a reorder code names: the special groups' from the root collation, a script's from
    /// ICU (uscript_getSampleString).
    fn sample_of(&self, code: i32) -> Option<String> {
        let special = match code {
            REORDER_CODE_SPACE => Some(" "),
            REORDER_CODE_PUNCTUATION => Some("."),
            REORDER_CODE_SYMBOL => Some("+"),
            REORDER_CODE_CURRENCY => Some("$"),
            REORDER_CODE_DIGIT => Some("1"),
            _ => None,
        };
        if let Some(s) = special {
            return Some(s.to_owned());
        }
        let mut buffer = [0u16; 8];
        let mut status = 0;
        // SAFETY: buffer holds 8 writable UTF-16 units, the capacity given.
        let length = unsafe { (self.icu.f.uscript_get_sample_string)(code, buffer.as_mut_ptr(), buffer.len() as i32, &mut status) };
        let length = usize::try_from(length).ok().filter(|&l| status <= 0 && l > 0 && l <= buffer.len())?;
        String::from_utf16(&buffer[..length]).ok()
    }

    /// Whether ICU orders the groups as codes asks - each group's character before the next one's - in a collator
    /// of locale with these reorder codes and no other setting (ICU takes some orders without an error and keeps
    /// its own: digit before currency, Latn after digit, measured with ICU 77).
    fn reorder_holds(&self, locale: &CStr, codes: &[i32]) -> bool {
        let Ok(mut check) = RawCollator::open(&self.icu, locale) else {
            return false;
        };
        if check.set_reorder_codes(codes).is_err() {
            return false;
        }
        codes.windows(2).all(|pair| match (self.sample_of(pair[0]), self.sample_of(pair[1])) {
            (Some(a), Some(b)) => check.compare(&a, &b) == Ordering::Less,
            _ => true,
        })
    }

    /// ICU's reorder codes, when it knows every script code.
    fn reorder_codes(&self, codes: &[ReorderCode]) -> Option<Vec<i32>> {
        codes
            .iter()
            .map(|code| match code {
                ReorderCode::Space => Some(REORDER_CODE_SPACE),
                ReorderCode::Punct => Some(REORDER_CODE_PUNCTUATION),
                ReorderCode::Symbol => Some(REORDER_CODE_SYMBOL),
                ReorderCode::Currency => Some(REORDER_CODE_CURRENCY),
                ReorderCode::Digit => Some(REORDER_CODE_DIGIT),
                ReorderCode::Script(name) => {
                    let name = CString::new(name.as_str()).ok()?;
                    // SAFETY: name is NUL-terminated.
                    let script = unsafe { (self.icu.f.u_get_property_value_enum)(UCHAR_SCRIPT, name.as_ptr()) };
                    (script >= 0).then_some(script)
                }
            })
            .collect()
    }
}

impl UcaProvider for IcuProvider {
    fn open(&self, r: &UcaRequest) -> Result<Arc<dyn Collator>, String> {
        if let Some(v) = &r.version
            && !version_matches(v, self.uca)
        {
            refuse(r.fallback, format!("UCA version {v} (this ICU has {})", self.uca_version))?;
        }
        let locale = match &r.lang {
            Some(lang) => match self.locale_of(lang) {
                Some(locale) => locale,
                None => {
                    refuse(r.fallback, format!("the language {lang}"))?;
                    CString::default()
                }
            },
            None => CString::default(),
        };
        // A language without a tailoring of its own is the root collation (ICU's warning is no failure).
        let mut raw = RawCollator::open(&self.icu, &locale).map_err(|status| format!("ICU could not open a collator (error {status})"))?;
        let (strength, identical_tiebreak) = match (r.alternate, r.strength) {
            // UTS #10's blanked: shifted at most at the tertiary level (blanked has no fourth), the identical
            // level after it.
            (Alternate::Blanked, Strength::Quaternary) => (TERTIARY, false),
            (Alternate::Blanked, Strength::Identical) => (TERTIARY, true),
            (_, Strength::Primary) => (PRIMARY, false),
            (_, Strength::Secondary) => (SECONDARY, false),
            (_, Strength::Tertiary) => (TERTIARY, false),
            (_, Strength::Quaternary) => (QUATERNARY, false),
            (_, Strength::Identical) => (IDENTICAL, false),
        };
        let mut settings = vec![(STRENGTH, strength, "strength"), (ALTERNATE_HANDLING, if r.alternate == Alternate::NonIgnorable { NON_IGNORABLE } else { SHIFTED }, "alternate")];
        // Given only when asked for, so that a tailoring that has them (backwards in fr-CA) keeps them.
        for (on, attribute, name) in [(r.backwards, FRENCH_COLLATION, "backwards"), (r.normalization, NORMALIZATION_MODE, "normalization"), (r.case_level, CASE_LEVEL, "caseLevel"), (r.numeric, NUMERIC_COLLATION, "numeric")] {
            if on {
                settings.push((attribute, ON, name));
            }
        }
        if let Some(first) = r.case_first {
            settings.push((CASE_FIRST, if first == CaseFirst::Upper { UPPER_FIRST } else { LOWER_FIRST }, "caseFirst"));
        }
        for (attribute, value, name) in settings {
            if raw.set_attribute(attribute, value).is_err() {
                refuse(r.fallback, format!("{name} in this ICU"))?;
            }
        }
        let group = match r.max_variable {
            MaxVariable::Space => REORDER_CODE_SPACE,
            MaxVariable::Punct => REORDER_CODE_PUNCTUATION,
            MaxVariable::Symbol => REORDER_CODE_SYMBOL,
            MaxVariable::Currency => REORDER_CODE_CURRENCY,
        };
        if raw.set_max_variable(group).is_err() {
            refuse(r.fallback, "maxVariable in this ICU".to_owned())?;
        }
        if !r.reorder.is_empty() {
            match self.reorder_codes(&r.reorder) {
                Some(codes) => {
                    if raw.set_reorder_codes(&codes).is_err() {
                        refuse(r.fallback, "the reorder codes in this ICU".to_owned())?;
                    } else if !r.fallback && !self.reorder_holds(&locale, &codes) {
                        refuse(false, "that reorder, which this ICU does not keep (it leaves digit before currency, and Latn after digit)".to_owned())?;
                    }
                }
                None => refuse(r.fallback, "a reorder code this ICU does not know".to_owned())?,
            }
        }
        Ok(Arc::new(IcuCollator { raw: Mutex::new(raw), identical_tiebreak, verify: r.strength == Strength::Identical, units: !r.numeric }))
    }

    fn description(&self) -> String {
        let (v, u) = (self.icu.version, self.icu.unicode);
        format!("ICU {}.{} (Unicode {}.{}, UCA {}) from {}", v[0], v[1], u[0], u[1], self.uca_version, self.icu.folder.display())
    }
}

/// InDesign's ICU in folder, when the folder has all of it.
fn load(folder: &Path) -> Option<Arc<IcuProvider>> {
    let folder = std::path::absolute(folder).ok()?;
    let n = icu_version_in(&folder)?;
    let uc = load_library(&folder.join(format!("icuuc{n}.dll")))?;
    let i18n = load_library(&folder.join(format!("icuin{n}.dll")))?;
    let f = Functions {
        u_get_version: resolve!(uc, n, "u_getVersion", GetVersion),
        u_get_unicode_version: resolve!(uc, n, "u_getUnicodeVersion", GetVersion),
        uloc_for_language_tag: resolve!(uc, n, "uloc_forLanguageTag", ForLanguageTag),
        u_get_property_value_enum: resolve!(uc, n, "u_getPropertyValueEnum", GetPropertyValueEnum),
        uscript_get_sample_string: resolve!(uc, n, "uscript_getSampleString", GetSampleString),
        ucol_open: resolve!(i18n, n, "ucol_open", Open),
        ucol_close: resolve!(i18n, n, "ucol_close", Close),
        ucol_set_attribute: resolve!(i18n, n, "ucol_setAttribute", SetAttribute),
        ucol_set_max_variable: resolve!(i18n, n, "ucol_setMaxVariable", SetMaxVariable),
        ucol_set_reorder_codes: resolve!(i18n, n, "ucol_setReorderCodes", SetReorderCodes),
        ucol_strcoll_utf8: resolve!(i18n, n, "ucol_strcollUTF8", StrcollUtf8),
        ucol_get_sort_key: resolve!(i18n, n, "ucol_getSortKey", GetSortKey),
        ucol_get_uca_version: resolve!(i18n, n, "ucol_getUCAVersion", GetUcaVersion),
        usearch_open_from_collator: resolve!(i18n, n, "usearch_openFromCollator", SearchOpen),
        usearch_first: resolve!(i18n, n, "usearch_first", SearchStep),
        usearch_next: resolve!(i18n, n, "usearch_next", SearchStep),
        usearch_last: resolve!(i18n, n, "usearch_last", SearchStep),
        usearch_previous: resolve!(i18n, n, "usearch_previous", SearchStep),
        usearch_get_matched_length: resolve!(i18n, n, "usearch_getMatchedLength", SearchMatchedLength),
        usearch_close: resolve!(i18n, n, "usearch_close", Close),
    };
    let (mut version, mut unicode) = ([0u8; 4], [0u8; 4]);
    // SAFETY: each array has the four bytes of a UVersionInfo.
    unsafe {
        (f.u_get_version)(version.as_mut_ptr());
        (f.u_get_unicode_version)(unicode.as_mut_ptr());
    }
    if u32::from(version[0]) != n {
        return None;
    }
    let icu = Arc::new(Icu { f, folder, version, unicode });
    let uca = RawCollator::open(&icu, c"").ok()?.uca_version();
    Some(Arc::new(IcuProvider { icu, uca, uca_version: format!("{}.{}.{}", uca[0], uca[1], uca[2]) }))
}

/// Where InDesign's ICU is looked for, in order: the running program's folder, KX_ICU_DIR, and the "Adobe InDesign
/// <year>" folders under Program Files, the newest first.
pub fn icu_folders() -> Vec<PathBuf> {
    let mut out = Vec::new();
    if let Ok(exe) = std::env::current_exe()
        && let Some(folder) = exe.parent()
    {
        out.push(folder.to_path_buf());
    }
    if let Some(folder) = std::env::var_os("KX_ICU_DIR") {
        out.push(PathBuf::from(folder));
    }
    if let Some(program_files) = std::env::var_os("ProgramFiles") {
        let adobe = Path::new(&program_files).join("Adobe");
        let mut years: Vec<(u32, PathBuf)> = std::fs::read_dir(&adobe)
            .into_iter()
            .flatten()
            .flatten()
            .filter_map(|entry| {
                let name = entry.file_name().into_string().ok()?;
                let year = name.strip_prefix("Adobe InDesign ")?;
                if year.len() != 4 || !year.bytes().all(|b| b.is_ascii_digit()) {
                    return None;
                }
                Some((year.parse().ok()?, entry.path()))
            })
            .collect();
        years.sort_by_key(|y| std::cmp::Reverse(y.0));
        out.extend(years.into_iter().map(|(_, path)| path));
    }
    out
}

pub(crate) fn icu_provider() -> Option<Arc<IcuProvider>> {
    static PROVIDER: OnceLock<Option<Arc<IcuProvider>>> = OnceLock::new();
    PROVIDER.get_or_init(|| icu_folders().iter().find_map(|folder| load(folder))).clone()
}

/// InDesign's ICU as the UCA of kx::collation (looked for once); None when there is none.
pub fn uca_provider() -> Option<Arc<dyn UcaProvider>> {
    icu_provider().map(|p| p as Arc<dyn UcaProvider>)
}

/// The ICU in folder, when it has all of it.
pub fn load_from(folder: &Path) -> Option<Arc<dyn UcaProvider>> {
    load(folder).map(|p| p as Arc<dyn UcaProvider>)
}

/// Which ICU the UCA comes from, or where none was found - for the tools to say.
pub fn description() -> String {
    match icu_provider() {
        Some(p) => p.description(),
        None => format!("no ICU (looked in {})", icu_folders().iter().map(|f| f.display().to_string()).collect::<Vec<_>>().join("; ")),
    }
}

#[cfg(test)]
mod tests {
    use std::cmp::Ordering::{Equal, Greater, Less};
    use std::path::Path;
    use std::sync::Arc;

    use kx::collation::Collator;
    use kx::collation::uca::{Alternate, CaseFirst, MaxVariable, ReorderCode, Strength, UcaProvider, UcaRequest};

    use super::{icu_folders, icu_provider, load_from};

    fn provider() -> Arc<super::IcuProvider> {
        icu_provider().unwrap_or_else(|| panic!("InDesign's ICU was not found in {:?}", icu_folders()))
    }

    fn req(f: impl FnOnce(&mut UcaRequest)) -> UcaRequest {
        let mut r = UcaRequest { lang: Some("en".into()), ..UcaRequest::default() };
        f(&mut r);
        r
    }

    fn open(r: UcaRequest) -> Arc<dyn Collator> {
        provider().open(&r).expect("the collator opens")
    }

    fn sorted<'a>(c: &dyn Collator, words: &[&'a str]) -> Vec<&'a str> {
        let mut v = words.to_vec();
        v.sort_by(|a, b| c.compare(a, b));
        v
    }

    #[test]
    fn loads_indesigns_icu() {
        let p = provider();
        assert!(p.description().starts_with("ICU 77."), "{}", p.description());
        assert!(!p.uca_version.is_empty());
        assert!(load_from(Path::new(r"C:\Windows")).is_none());
        assert!(load_from(Path::new(r"C:\no such folder")).is_none());
    }

    #[test]
    fn compares_as_the_uca_and_its_parameters_say() {
        assert_eq!(open(req(|r| r.strength = Strength::Primary)).compare("database", "DATABASE"), Equal);
        let secondary = open(req(|r| r.strength = Strength::Secondary));
        assert_eq!((secondary.compare("database", "d\u{E2}tabase"), secondary.compare("database", "DATABASE")), (Less, Equal));
        let de = open(req(|r| {
            r.lang = Some("de".into());
            r.strength = Strength::Primary;
        }));
        assert_eq!(de.compare("Strasse", "Stra\u{DF}e"), Equal);
        let ja = open(req(|r| r.lang = Some("ja".into())));
        assert_eq!((ja.compare("\u{3042}", "\u{30A2}"), ja.compare("\u{304B}", "\u{304C}")), (Equal, Less));
        let quaternary = open(req(|r| {
            r.strength = Strength::Quaternary;
            r.alternate = Alternate::Shifted;
        }));
        assert_eq!(quaternary.compare("data-base", "database"), Less);
        let shifted = open(req(|r| {
            r.alternate = Alternate::Shifted;
            r.max_variable = MaxVariable::Space;
        }));
        assert_eq!(shifted.compare("data base", "database"), Equal);
        assert_eq!(open(req(|r| r.numeric = true)).compare("chap2", "chap12"), Less);
        assert_eq!(open(req(|_| {})).compare("chap2", "chap12"), Greater);
        assert_eq!(open(req(|r| r.case_first = Some(CaseFirst::Upper))).compare("ABC", "abc"), Less);
        assert_eq!(open(req(|r| r.case_first = Some(CaseFirst::Lower))).compare("abc", "ABC"), Less);
        assert_eq!(open(req(|_| {})).compare("\u{3B1}", "a"), Greater);
        assert_eq!(open(req(|r| r.reorder = vec![ReorderCode::Script("Grek".into()), ReorderCode::Script("Latn".into())])).compare("\u{3B1}", "a"), Less);
        assert_eq!(open(req(|r| r.reorder = vec![ReorderCode::Digit, ReorderCode::Script("Latn".into())])).compare("1", "a"), Less);
        // ICU takes some orders without an error and keeps its own (digit before currency, Latn after digit): those
        // are refused without fallback, the others kept.
        let reorder = |fallback, codes: Vec<ReorderCode>| req(move |r| {
            r.fallback = fallback;
            r.reorder = codes;
        });
        let latn = || ReorderCode::Script("Latn".into());
        assert!(provider().open(&reorder(false, vec![latn(), ReorderCode::Digit])).is_err());
        assert!(provider().open(&reorder(true, vec![latn(), ReorderCode::Digit])).is_ok());
        assert!(provider().open(&reorder(false, vec![ReorderCode::Digit, ReorderCode::Currency])).is_err());
        let latin_before_space = provider().open(&reorder(false, vec![latn(), ReorderCode::Space])).expect("an order ICU keeps");
        assert_eq!(latin_before_space.compare("a", " "), Less);
        let digit_before_punct = provider().open(&reorder(false, vec![ReorderCode::Digit, ReorderCode::Punct])).expect("an order ICU keeps");
        assert_eq!(digit_before_punct.compare("1", "."), Less);
        let words = ["c\u{F4}t\u{E9}", "cot\u{E9}", "c\u{F4}te", "cote"];
        assert_eq!(sorted(&*open(req(|_| {})), &words), ["cote", "cot\u{E9}", "c\u{F4}te", "c\u{F4}t\u{E9}"]);
        assert_eq!(sorted(&*open(req(|r| r.backwards = true)), &words), ["cote", "c\u{F4}te", "cot\u{E9}", "c\u{F4}t\u{E9}"]);
    }

    #[test]
    fn blanked_ignores_variable_characters_but_at_the_identical_level() {
        let primary = open(req(|r| {
            r.alternate = Alternate::Blanked;
            r.strength = Strength::Primary;
        }));
        assert_eq!(primary.find("abcd***e---f*--*ghi", "def", false), Some(3..12));
        assert_eq!(primary.find("a*b*c*d*e*f*g*h*i*", "*b*c*", false), Some(2..5));
        assert_eq!(primary.find("abcdefghi", "-d-e-f-", false), Some(3..6));
        assert_eq!(open(req(|r| r.alternate = Alternate::Blanked)).compare("a-b", "ab"), Equal);
        let quaternary = open(req(|r| {
            r.alternate = Alternate::Blanked;
            r.strength = Strength::Quaternary;
        }));
        assert_eq!(quaternary.compare("a-b", "ab"), Equal); // blanked has no fourth level
        let identical = open(req(|r| {
            r.alternate = Alternate::Blanked;
            r.strength = Strength::Identical;
        }));
        assert_ne!(identical.compare("a-b", "ab"), Equal);
        assert_eq!(identical.compare("a-b", "a-b"), Equal);
        assert_eq!(identical.compare("A\u{30A}", "\u{C5}"), Equal); // the identical level compares NFD
        assert_ne!(identical.key("a-b"), identical.key("ab"));
        assert_eq!(identical.key("A\u{30A}"), identical.key("\u{C5}"));
        assert_eq!(identical.find("xa-by", "ab", false), None);
        assert_eq!(identical.find("xa-by", "a-b", false), Some(1..4));
    }

    #[test]
    fn finds_byte_ranges_past_supplementary_characters() {
        // Review Focus 3.
        let c = open(req(|r| r.strength = Strength::Primary));
        assert_eq!(c.find("\u{1F600}ab", "b", false), Some(5..6));
        let text = "\u{1F600}x\u{1F600}y";
        let m = c.find(text, "y", false).expect("a match");
        assert_eq!(&text[..m.start], "\u{1F600}x\u{1F600}");
        assert_eq!(c.find("abab", "ab", true), Some(2..4));
        assert_eq!(c.find("ab\u{1F600}", "\u{1F600}", true), Some(2..6));
        assert_eq!(c.find("abc", "d", false), None);
        assert_eq!(open(req(|r| r.strength = Strength::Identical)).find("a\u{1}b", "ab", false), None);
        assert!(open(req(|_| {})).find("a\u{1}b", "ab", false).is_some());
    }

    #[test]
    fn keys_order_as_compare_does() {
        let primary = open(req(|r| r.strength = Strength::Primary));
        assert_eq!(primary.key("abc"), primary.key("ABC"));
        let tertiary = open(req(|_| {}));
        let words = ["b", "A", "a", "B", "c", "\u{E1}", "", "ab"];
        let mut by_key = words.to_vec();
        by_key.sort_by_key(|w| tertiary.key(w));
        assert_eq!(by_key, sorted(&*tertiary, &words));
    }

    #[test]
    fn what_it_cannot_do_fails_only_without_fallback() {
        let p = provider();
        assert!(p.open(&req(|r| { r.fallback = false; r.version = Some("96.5".into()) })).is_err());
        assert!(p.open(&req(|r| { r.fallback = false; r.version = Some(p.uca_version.clone()) })).is_ok());
        let major = p.uca_version.split('.').next().unwrap_or("").to_owned();
        assert!(p.open(&req(|r| { r.fallback = false; r.version = Some(major) })).is_ok());
        assert!(p.open(&req(|r| { r.fallback = false; r.reorder = vec![ReorderCode::Script("Zzzx".into())] })).is_err());
        let left_out = p.open(&req(|r| r.reorder = vec![ReorderCode::Script("Zzzx".into()), ReorderCode::Digit])).expect("reorder left out");
        assert_eq!(left_out.compare("a", "b"), Less);
    }

    #[test]
    fn one_collator_on_many_threads() {
        let c = open(req(|r| r.strength = Strength::Secondary));
        let threads: Vec<_> = (0..8)
            .map(|_| {
                let c = c.clone();
                std::thread::spawn(move || (0..1000).all(|i| c.compare(&format!("Data{i}"), &format!("data{i}")) == Equal && c.find("xxDATAxx", "data", false) == Some(2..6)))
            })
            .collect();
        assert!(threads.into_iter().all(|t| t.join().unwrap_or(false)));
    }
}
