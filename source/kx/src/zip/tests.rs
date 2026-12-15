use std::borrow::Cow;
use std::convert::Infallible;

use super::{Content, DosTime, Failure, NewEntry, ReadOptions, ZipError, check_name, crc32, deflate, gzip, inflate, open, write};

fn hex(text: &str) -> Vec<u8> {
    (0..text.len()).step_by(2).map(|i| u8::from_str_radix(&text[i..i + 2], 16).expect("hex")).collect()
}

fn no_progress() -> impl FnMut(usize) -> Result<(), Infallible> {
    |_| Ok(())
}

fn zip_error<T>(r: Result<T, Failure<Infallible>>) -> ZipError {
    match r {
        Err(Failure::Zip(z)) => z,
        Err(Failure::Stopped(never)) => match never {},
        Ok(_) => panic!("it should fail"),
    }
}

/// An archive Python's zipfile wrote: "mimetype" stored, "OEBPS/text.xml" deflated, a UTF-8 name deflated.
const PYTHON_ZIP: &str = "504b0304140000000000000021006f61ab2c1400000014000000080000006d696d65747970656170706c69636174696f6e2f657075622b7a6970504b0304140000000800af6db1506928bb6d1b0000005f0200000e0000004f454250532f746578742e786d6cb349b4cb48cdc9c95728cf2fca495118658fb2a9c5b6d14fb40300504b030414000008080083182252e5520ba80c000000090000000a000000e697a5e69cac2e7478747b367de9b3396b5eac9a0700504b01021403140000000000000021006f61ab2c14000000140000000800000000000000000000008001000000006d696d6574797065504b01021403140000000800af6db1506928bb6d1b0000005f0200000e000000000000000000000080013a0000004f454250532f746578742e786d6c504b0102140314000008080083182252e5520ba80c000000090000000a0000000000000000000000800181000000e697a5e69cac2e747874504b05060000000003000300aa000000b50000000000";

#[test]
fn reads_an_archive_another_program_wrote() {
    let bytes = hex(PYTHON_ZIP);
    let a = open(&bytes, &ReadOptions::default()).expect("it opens");
    let names: Vec<&str> = a.entries.iter().map(|e| e.name.as_str()).collect();
    assert_eq!(names, ["mimetype", "OEBPS/text.xml", "\u{65E5}\u{672C}.txt"]);
    assert_eq!(a.entries[0].method, 0);
    assert_eq!(a.entries[1].method, 8);
    assert_eq!(a.entries[1].modified.fields(), (2020, 5, 17, 13, 45, 30));
    assert_eq!(a.extract(0, 100, &mut no_progress()).expect("stored"), b"application/epub+zip");
    let text = a.extract(1, 1000, &mut no_progress()).expect("deflated");
    assert_eq!(text.len(), 607);
    assert!(text.starts_with(b"<a>hello world hello"));
    assert_eq!(a.extract(2, 100, &mut no_progress()).expect("deflated"), "\u{65E5}\u{672C}\u{8A9E}".as_bytes());
    assert_eq!(a.find("OEBPS/text.xml"), Some(1));
    assert_eq!(a.find("nothing"), None);
}

#[test]
fn inflates_what_zlib_compressed() {
    let data = inflate(&hex("4b4c4a4e44450a19a93939f9c82400"), 100, &mut no_progress()).expect("it inflates");
    assert_eq!(data, b"abcabcabcabcabcabc hello hello hello");
}

fn samples() -> Vec<Vec<u8>> {
    let mut seed = 12345u32;
    let mut random = || {
        seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12345);
        (seed >> 16) as u8
    };
    let noise: Vec<u8> = (0..70_000).map(|_| random()).collect();
    let words: Vec<u8> = (0..200_000).map(|i| b"the quick brown fox jumps over the lazy dog "[i % 44] ^ u8::from(i % 997 == 0)).collect();
    let skewed: Vec<u8> = (0..50_000).map(|i| if i % 7 == 0 { random() % 4 } else { b'a' }).collect();
    vec![Vec::new(), b"a".to_vec(), b"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa".to_vec(), noise, words, skewed, vec![0u8; 300_000]]
}

#[test]
fn deflate_and_inflate_round_trip() {
    for data in samples() {
        let packed = deflate(&data);
        let unpacked = inflate(&packed, data.len(), &mut no_progress()).unwrap_or_else(|_| panic!("{} bytes come back", data.len()));
        assert_eq!(unpacked, data, "{} bytes", data.len());
        // The same input makes the same bytes.
        assert_eq!(deflate(&data), packed);
    }
    let words = &samples()[4];
    assert!(deflate(words).len() < words.len() / 20, "repetitive text compresses well");
    let noise = &samples()[3];
    assert!(deflate(noise).len() <= noise.len() + 64, "noise is stored, a few bytes added");
}

#[test]
fn inflate_keeps_to_its_limit_and_asks_to_go_on() {
    let packed = deflate(&[0u8; 300_000]);
    assert_eq!(zip_error(inflate(&packed, 299_999, &mut no_progress())).code, "too-large");
    let mut calls = 0;
    let stopped = inflate(&packed, 300_000, &mut |_| {
        calls += 1;
        if calls == 2 { Err("stop") } else { Ok(()) }
    });
    assert!(matches!(stopped, Err(Failure::Stopped("stop"))));
}

#[test]
fn inflate_refuses_damaged_data() {
    for damaged in [&[][..], &[0x07][..], &[0x01, 0x05, 0x00, 0x05, 0x00][..], &[0x03, 0x00][..]] {
        let e = inflate(damaged, 100, &mut no_progress());
        assert!(matches!(e, Err(Failure::Zip(ref z)) if z.code == "read-error") || e.as_ref().is_ok_and(Vec::is_empty), "{damaged:?}");
    }
    // A reference back before the start of the data.
    let e = zip_error(inflate(&hex("030200"), 100, &mut no_progress()));
    assert_eq!(e.code, "read-error");
}

fn entry(name: &str, data: &[u8], compress: bool) -> NewEntry<'static> {
    NewEntry { name: name.to_owned(), content: Content::Data { bytes: Cow::Owned(data.to_vec()), compress }, modified: DosTime::EARLIEST }
}

#[test]
fn writes_what_it_reads() {
    let text = b"<doc>text text text text text text text text</doc>".repeat(20);
    let bytes = write(vec![entry("mimetype", b"application/epub+zip", false), entry("META-INF/", b"", false), entry("META-INF/c.xml", &text, true), entry("\u{65E5}.txt", b"x", true)]).expect("it writes");
    // mimetype first and stored, at the very start, as EPUB requires.
    assert_eq!(&bytes[30..38], b"mimetype");
    assert_eq!(&bytes[38..58], b"application/epub+zip");
    let a = open(&bytes, &ReadOptions::default()).expect("it opens");
    let names: Vec<&str> = a.entries.iter().map(|e| e.name.as_str()).collect();
    assert_eq!(names, ["mimetype", "META-INF/", "META-INF/c.xml", "\u{65E5}.txt"]);
    assert!(a.entries[1].is_dir);
    assert_eq!(a.entries[2].method, 8);
    assert_eq!(a.entries[3].method, 0, "one byte is not worth compressing");
    assert_eq!(a.extract(2, text.len(), &mut no_progress()).expect("it opens"), text);
    assert_eq!(a.entries[0].modified, DosTime::EARLIEST);
    // Copying an entry's compressed bytes as they are.
    let raw = a.raw_data(2).to_vec();
    let e = &a.entries[2];
    let again = write(vec![NewEntry { name: "c.xml".into(), content: Content::Raw { method: e.method, crc: e.crc, size: e.size, compressed: &raw }, modified: e.modified }]).expect("it writes");
    let b = open(&again, &ReadOptions::default()).expect("it opens");
    assert_eq!(b.extract(0, text.len(), &mut no_progress()).expect("it opens"), text);
}

#[test]
fn the_same_entries_make_the_same_bytes() {
    let make = || write(vec![entry("a.xml", &b"<a/>".repeat(100), true), entry("b.bin", &[1, 2, 3], false)]).expect("it writes");
    assert_eq!(make(), make());
}

#[test]
fn names_a_new_entry_may_not_have() {
    for name in ["", "/a", "C:/a", "a\\b", "../a", "a/../b", "a//b", "./a", "a\u{0}b"] {
        assert_eq!(check_name(name).expect_err(name).code, "bad-name", "{name}");
    }
    for name in ["a", "a/b.xml", "dir/", "a.b/c..d"] {
        assert!(check_name(name).is_ok(), "{name}");
    }
    assert_eq!(write(vec![entry("A.xml", b"", false), entry("a.xml", b"", false)]).err().map(|e| e.code), Some("bad-name"));
}

#[test]
fn many_entries_take_zip64() {
    let entries: Vec<NewEntry<'_>> = (0..70_000).map(|i| entry(&format!("{i}"), b"", false)).collect();
    let bytes = write(entries).expect("it writes");
    let a = open(&bytes, &ReadOptions::default()).expect("it opens");
    assert_eq!(a.entries.len(), 70_000);
    assert_eq!(a.entries[69_999].name, "69999");
    let few = ReadOptions { max_entries: 1000, name_decoder: None };
    assert_eq!(open(&bytes, &few).err().map(|e| e.code), Some("too-large"));
}

fn sample_archive() -> Vec<u8> {
    write(vec![entry("a.txt", &b"aaaa".repeat(1000), true), entry("b.txt", b"bbbb", false)]).expect("it writes")
}

#[test]
fn refuses_damaged_archives() {
    let good = sample_archive();
    assert_eq!(open(b"PK", &ReadOptions::default()).err().map(|e| e.code), Some("read-error"));
    assert_eq!(open(&good[..good.len() - 1], &ReadOptions::default()).err().map(|e| e.code), Some("read-error"));
    assert_eq!(open(&good[10..], &ReadOptions::default()).err().map(|e| e.code), Some("read-error"));
    let cd = good.len() - 22;
    let cd_start = u32::from_le_bytes([good[cd + 16], good[cd + 17], good[cd + 18], good[cd + 19]]) as usize;
    // A central directory entry pointing its local header somewhere else.
    let mut moved = good.clone();
    moved[cd_start + 42] = 3;
    assert_eq!(open(&moved, &ReadOptions::default()).err().map(|e| e.code), Some("read-error"));
    // A size that runs past the central directory.
    let mut long = good.clone();
    long[cd_start + 20..cd_start + 24].copy_from_slice(&0x7FFF_FFFFu32.to_le_bytes());
    assert_eq!(open(&long, &ReadOptions::default()).err().map(|e| e.code), Some("read-error"));
}

#[test]
fn checks_what_an_entry_opens_to() {
    let good = sample_archive();
    let cd = good.len() - 22;
    let cd_start = u32::from_le_bytes([good[cd + 16], good[cd + 17], good[cd + 18], good[cd + 19]]) as usize;
    let opened = |bytes: &[u8], limit: usize| {
        let a = open(bytes, &ReadOptions::default()).expect("it opens");
        zip_error(a.extract(0, limit, &mut no_progress())).code
    };
    assert_eq!(opened(&good, 3999), "too-large");
    let mut crc = good.clone();
    crc[cd_start + 16] ^= 1;
    assert_eq!(opened(&crc, 4000), "entry-data-mismatch");
    let mut small = good.clone();
    small[cd_start + 24..cd_start + 28].copy_from_slice(&100u32.to_le_bytes());
    assert_eq!(opened(&small, 4000), "entry-data-mismatch");
    let mut big = good.clone();
    big[cd_start + 24..cd_start + 28].copy_from_slice(&5000u32.to_le_bytes());
    assert_eq!(opened(&big, 6000), "entry-data-mismatch");
    let mut encrypted = good.clone();
    encrypted[cd_start + 8] |= 1;
    assert_eq!(opened(&encrypted, 4000), "unsupported");
    let mut method = good.clone();
    method[cd_start + 10] = 12;
    assert_eq!(opened(&method, 4000), "unsupported");
}

#[test]
fn entries_may_not_share_their_data() {
    let good = sample_archive();
    let cd = good.len() - 22;
    let cd_start = u32::from_le_bytes([good[cd + 16], good[cd + 17], good[cd + 18], good[cd + 19]]) as usize;
    // The second central directory entry pointed at the first entry's local header.
    let second = cd_start + 46 + 5;
    let mut shared = good.clone();
    shared[second + 42..second + 46].copy_from_slice(&0u32.to_le_bytes());
    assert_eq!(open(&shared, &ReadOptions::default()).err().map(|e| e.code), Some("read-error"));
}

#[test]
fn names_in_other_code_pages() {
    // A name not marked UTF-8: code page 437 unless the caller decodes it.
    let mut bytes = write(vec![entry("x\u{E9}.txt", b"", false)]).expect("it writes");
    // Rewrite the name's bytes to CP437 0x82 (e acute) and drop the UTF-8 flag (both headers).
    let cd = bytes.len() - 22;
    let cd_start = u32::from_le_bytes([bytes[cd + 16], bytes[cd + 17], bytes[cd + 18], bytes[cd + 19]]) as usize;
    for (flags, name) in [(6, 30), (cd_start + 8, cd_start + 46)] {
        bytes[flags + 1] = 0;
        bytes[name + 1] = 0x82;
        bytes[name + 2] = b'?';
    }
    let a = open(&bytes, &ReadOptions::default()).expect("it opens");
    assert_eq!(a.entries[0].name, "x\u{E9}?.txt");
    let decoder = |raw: &[u8]| Some(format!("{} bytes", raw.len()));
    let b = open(&bytes, &ReadOptions { max_entries: 10, name_decoder: Some(&decoder) }).expect("it opens");
    assert_eq!(b.entries[0].name, "7 bytes");
    assert_eq!(crc32(b"a"), 0xE8B7_BE43);
}

#[test]
fn dos_times() {
    let t = DosTime::new(2024, 2, 29, 23, 59, 59).expect("in range");
    assert_eq!(t.fields(), (2024, 2, 29, 23, 59, 58));
    assert_eq!(DosTime::EARLIEST.fields(), (1980, 1, 1, 0, 0, 0));
    assert!(DosTime::new(1979, 12, 31, 0, 0, 0).is_none());
    assert!(DosTime::new(2108, 1, 1, 0, 0, 0).is_none());
}

/// Two members Python's gzip wrote: "a.txt" (time 1000000000) and one with no name and no time.
const PYTHON_GZIP: &str = "1f8b080800ca9a3b02ff612e74787400cb48cdc9c95748afca2ce0cac0ca04003aa768cc210000001f8b08000000000002ff2b4e4dcecf4b010069111fb606000000";

#[test]
fn reads_gzip_another_program_wrote() {
    let bytes = hex(PYTHON_GZIP);
    assert!(gzip::is_gzip(&bytes));
    let members = gzip::read(&bytes, 1000, &mut no_progress()).expect("it reads");
    assert_eq!(members.len(), 2);
    assert_eq!(members[0].name.as_deref(), Some("a.txt"));
    assert_eq!(members[0].modified, 1_000_000_000);
    assert_eq!(members[0].data, b"hello gzip\n".repeat(3));
    assert_eq!(members[1].name, None);
    assert_eq!(members[1].modified, 0);
    assert_eq!(members[1].data, b"second");
}

#[test]
fn gzip_writes_what_it_reads() {
    let data = b"some text, some text, some text".to_vec();
    let written = gzip::write(&[
        gzip::NewMember { name: Some("caf\u{E9}.txt".into()), modified: 0, data: &data },
        gzip::NewMember { name: None, modified: 86400, data: b"" },
    ])
    .expect("it writes");
    let members = gzip::read(&written, 1000, &mut no_progress()).expect("it reads");
    assert_eq!(members[0].name.as_deref(), Some("caf\u{E9}.txt"));
    assert_eq!(members[0].data, data);
    assert_eq!((members[1].name.as_deref(), members[1].modified, members[1].data.len()), (None, 86400, 0));
    assert_eq!(gzip::write(&[gzip::NewMember { name: Some("\u{65E5}".into()), modified: 0, data: b"" }]).map_err(|e| e.code), Err("bad-name"));
}

#[test]
fn gzip_refuses_damaged_data_and_keeps_to_its_limit() {
    let bytes = hex(PYTHON_GZIP);
    assert_eq!(zip_error(gzip::read(&bytes, 20, &mut no_progress())).code, "too-large");
    assert_eq!(zip_error(gzip::read(&[], 20, &mut no_progress())).code, "read-error");
    for cut in [3, 12, 30, bytes.len() - 1] {
        assert_eq!(zip_error(gzip::read(&bytes[..cut], 1000, &mut no_progress())).code, "read-error", "cut at {cut}");
    }
    let mut wrong_crc = bytes.clone();
    wrong_crc[33] ^= 1;
    assert_eq!(zip_error(gzip::read(&wrong_crc, 1000, &mut no_progress())).code, "entry-data-mismatch");
    let mut trailing = bytes.clone();
    trailing.push(0);
    assert_eq!(zip_error(gzip::read(&trailing, 1000, &mut no_progress())).code, "read-error");
    let mut extra_past_end = hex("1f8b0804000000000000ffff");
    extra_past_end.push(0);
    assert_eq!(zip_error(gzip::read(&extra_past_end, 1000, &mut no_progress())).code, "read-error");
}

/// An archive with two entries of one name (written as "a.txt" and "b.txt", the second renamed in its local
/// header and in the directory).
fn archive_with_a_name_twice() -> Vec<u8> {
    let mut bytes = write(vec![entry("a.txt", b"first", false), entry("b.txt", b"second", false)]).expect("it writes");
    let mut at = 0;
    while let Some(p) = bytes[at..].windows(5).position(|w| w == b"b.txt") {
        bytes[at + p] = b'a';
        at += p + 5;
    }
    bytes
}

#[test]
fn of_two_entries_with_one_name_the_later_is_found() {
    let bytes = archive_with_a_name_twice();
    let a = open(&bytes, &ReadOptions::default()).expect("it opens");
    assert_eq!(a.entries.len(), 2);
    let i = a.find("a.txt").expect("found");
    assert_eq!(i, 1);
    assert_eq!(a.extract(i, 100, &mut no_progress()).ok(), Some(b"second".to_vec()));
}
