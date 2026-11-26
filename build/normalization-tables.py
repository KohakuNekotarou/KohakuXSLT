r"""Writes source/kx/src/unicode/normalization_tables.rs: what Unicode normalization (UAX #15) needs of the Unicode
Character Database 16.0.0 - the Canonical_Combining_Class of every code point, the decomposition mappings expanded
in full (canonical, and compatibility where it differs), the canonical compositions (the two-character canonical
mappings of the characters that are not Full_Composition_Exclusion) and the composing characters' second halves.
Read from the unicore folder of Perl (Git for Windows has one at
C:\Program Files\Git\usr\share\perl5\core_perl\unicore), the same copy build/unicode-tables.py reads: Decomposition.pl,
CombiningClass.pl and lib/CompEx/Y.pl (made by Perl's mktables from UnicodeData.txt and DerivedNormalizationProps.txt),
and Blocks.txt for the database's copyright line.

    py -X utf8 -I build/normalization-tables.py <unicore folder> source/kx/src/unicode/normalization_tables.rs

Stops, writing nothing, when a file is not in the form this script knows.
"""
import os
import re
import sys

EXPECTED_VERSION = "16.0.0"
LAST_CODE_POINT = 0x10FFFF
# The Hangul syllables are decomposed and composed by arithmetic (the Unicode Standard section 3.12), not listed.
HANGUL_FIRST, HANGUL_LAST = 0xAC00, 0xD7A3
# The longest full decomposition (U+FDFA under compatibility decomposes to 18 characters).
MAX_EXPANSION = 18
COPYRIGHT_SIGN, REGISTERED_SIGN = chr(0xA9), chr(0xAE)


def fail(message):
    sys.exit(f"normalization-tables.py: {message}")


def read(path):
    try:
        with open(path, encoding="utf-8") as f:
            return f.read()
    except OSError as e:
        fail(f"cannot read {path}: {e}")


def body(path):
    text = read(path)
    m = re.search(r"\nreturn <<'END';\n(.*?)\nEND\n", text, re.S)
    if not m:
        fail(f"{path}: no table between return <<'END'; and END")
    return text, m.group(1).split("\n")


def read_decompositions(path):
    """{code point: (is compatibility, [code points])}: the single-level mappings (a line with a last code point gives
    each code point of the range the same mapping)."""
    _, lines = body(path)
    out = {}
    for line in lines:
        m = re.fullmatch(r"([0-9A-F]+)\t([0-9A-F]*)\t(<[A-Za-z]+> )?([0-9A-F]+(?: [0-9A-F]+)*)", line)
        if not m:
            fail(f"{path}: a line not in the form <first> TAB [<last>] TAB [<tag> ]<code points>: {line!r}")
        first = int(m.group(1), 16)
        last = int(m.group(2), 16) if m.group(2) else first
        mapping = [int(x, 16) for x in m.group(4).split(" ")]
        compat = m.group(3) is not None
        if not compat and len(mapping) > 2:
            fail(f"{path}: the canonical mapping of {first:04X} has more than two characters")
        for cp in range(first, last + 1):
            if cp in out or cp > LAST_CODE_POINT:
                fail(f"{path}: {cp:04X} is there twice or outside the code space")
            if HANGUL_FIRST <= cp <= HANGUL_LAST:
                fail(f"{path}: lists the Hangul syllable {cp:04X}, which this script expects to be computed")
            out[cp] = (compat, mapping)
    return out


def read_combining_classes(path):
    """[(first, last, class)] in code point order, class 1..254 (0 is every code point not listed)."""
    text, lines = body(path)
    if "{'ToCombiningClass'}{'missing'} = '0';" not in text:
        fail(f"{path}: the value of unlisted code points is not 0")
    out = []
    for line in lines:
        m = re.fullmatch(r"([0-9A-F]+)\t([0-9A-F]*)\t([0-9]+)", line)
        if not m:
            fail(f"{path}: a line not in the form <first> TAB [<last>] TAB <class>: {line!r}")
        first = int(m.group(1), 16)
        last = int(m.group(2), 16) if m.group(2) else first
        cls = int(m.group(3))
        if not (0 < cls < 255) or (out and out[-1][1] >= first) or not (first <= last <= LAST_CODE_POINT):
            fail(f"{path}: {line!r} is out of order, overlaps, or has a class outside 1..254")
        if out and out[-1][2] == cls and out[-1][1] + 1 == first:
            out[-1] = (out[-1][0], last, cls)
        else:
            out.append((first, last, cls))
    return out


def read_exclusions(path):
    """The set of Full_Composition_Exclusion code points, from an inversion list (V<n> then n decimal numbers)."""
    _, lines = body(path)
    if not lines or not re.fullmatch(r"V([0-9]+)", lines[0]):
        fail(f"{path}: no V<count> line first")
    count = int(lines[0][1:])
    numbers = []
    for line in lines[1:]:
        if not re.fullmatch(r"[0-9]+", line):
            fail(f"{path}: a line that is not a decimal number: {line!r}")
        numbers.append(int(line))
    if len(numbers) != count or count % 2 or numbers != sorted(set(numbers)):
        fail(f"{path}: the inversion list is not {count} increasing numbers, an even count")
    out = set()
    for i in range(0, count, 2):
        out.update(range(numbers[i], numbers[i + 1]))
    return out


def expand(cp, mappings, compat):
    """The full decomposition of cp: canonical mappings applied until none applies (compatibility ones too when
    compat)."""
    out, stack = [], [cp]
    while stack:
        c = stack.pop()
        entry = mappings.get(c)
        if entry is not None and (compat or not entry[0]):
            stack.extend(reversed(entry[1]))
        else:
            out.append(c)
    if len(out) > MAX_EXPANSION:
        fail(f"{cp:04X} decomposes to {len(out)} characters, more than {MAX_EXPANSION}")
    return out


def copyright_of(path):
    lines = [line[2:].strip() for line in read(path).split("\n")[:6] if line.startswith("# " + COPYRIGHT_SIGN)]
    if len(lines) != 1:
        fail(f"{path}: no copyright line in the header")
    out = lines[0].replace(COPYRIGHT_SIGN, "(c)").replace(REGISTERED_SIGN, "(R)")
    if not out.isascii():
        fail(f"the copyright line {lines[0]!r} has characters this script does not spell in ASCII")
    return out


def hex_list(cps):
    return ", ".join(f"0x{c:04X}" for c in cps)


def main():
    if len(sys.argv) != 3:
        fail("usage: normalization-tables.py <unicore folder> <output .rs>")
    folder, output = sys.argv[1], sys.argv[2]
    version = read(os.path.join(folder, "version")).strip()
    if version != EXPECTED_VERSION:
        fail(f"the database is version {version}, not {EXPECTED_VERSION}")
    mappings = read_decompositions(os.path.join(folder, "Decomposition.pl"))
    classes = read_combining_classes(os.path.join(folder, "CombiningClass.pl"))
    exclusions = read_exclusions(os.path.join(folder, "lib", "CompEx", "Y.pl"))
    notice = copyright_of(os.path.join(folder, "Blocks.txt"))
    canonical, compatibility = [], []
    for cp in sorted(mappings):
        full_canonical = expand(cp, mappings, False)
        full_compat = expand(cp, mappings, True)
        if full_canonical != [cp]:
            canonical.append((cp, full_canonical))
        if full_compat != full_canonical:
            compatibility.append((cp, full_compat))
    compositions = sorted(
        (m[0], m[1], cp) for cp, (compat, m) in mappings.items() if not compat and len(m) == 2 and cp not in exclusions)
    if len({(a, b) for a, b, _ in compositions}) != len(compositions):
        fail("two characters compose from the same pair")
    seconds = sorted({b for _, b, _ in compositions})
    out = [
        f"//! The Unicode Character Database {version} as Unicode normalization (UAX #15) needs it: the canonical",
        "//! combining classes, the decomposition mappings expanded in full, the canonical compositions and their",
        "//! second characters (with the characters of a non-zero class, the composing characters). The Hangul",
        "//! syllables are computed, not listed. Generated by build/normalization-tables.py from Perl's copy of the",
        "//! database (unicore: Decomposition.pl, CombiningClass.pl, lib/CompEx/Y.pl); do not edit by hand.",
        "//!",
        f"//! Unicode Character Database: {notice}",
        "//! For terms of use and license, see https://www.unicode.org/terms_of_use.html",
        "",
        f'pub const UNICODE_VERSION: &str = "{version}";',
        "",
        "/// (first, last, class): the code points whose canonical combining class is not 0, in code point order.",
        "pub const CCC: &[(u32, u32, u8)] = &[",
    ]
    out += [f"    (0x{a:04X}, 0x{b:04X}, {c})," for a, b, c in classes]
    out += [
        "];",
        "",
        "/// (code point, its full canonical decomposition), in code point order.",
        "pub const CANONICAL: &[(u32, &[u32])] = &[",
    ]
    out += [f"    (0x{cp:04X}, &[{hex_list(d)}])," for cp, d in canonical]
    out += [
        "];",
        "",
        "/// (code point, its full compatibility decomposition) where that is not its canonical one, in code point order.",
        "pub const COMPATIBILITY: &[(u32, &[u32])] = &[",
    ]
    out += [f"    (0x{cp:04X}, &[{hex_list(d)}])," for cp, d in compatibility]
    out += [
        "];",
        "",
        "/// (first, second, composite): the canonical compositions (primary composites), in (first, second) order.",
        "pub const COMPOSITIONS: &[(u32, u32, u32)] = &[",
    ]
    out += [f"    (0x{a:04X}, 0x{b:04X}, 0x{c:04X})," for a, b, c in compositions]
    out += [
        "];",
        "",
        "/// The second characters of the canonical compositions, in code point order.",
        "pub const COMPOSING_SECONDS: &[u32] = &[",
    ]
    out += [f"    0x{c:04X}," for c in seconds]
    out += ["];", ""]
    text = "\n".join(out)
    if not text.isascii():
        fail("the output is not ASCII")
    with open(output, "w", encoding="ascii", newline="\n") as f:
        f.write(text)
    print(f"{output}: Unicode {version}, {len(classes)} combining class ranges, {len(canonical)} canonical and "
          f"{len(compatibility)} compatibility decompositions, {len(compositions)} compositions, "
          f"{len(seconds)} composing seconds, {len(exclusions)} exclusions")


main()
