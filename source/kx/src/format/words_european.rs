//! Numbers in words in German, Italian and French: cardinals, and ordinals with the variation asked of them (a
//! German ending, an Italian or French gender). All in lower case - the numbering gives the words their case - and
//! each written scale by scale: a loop over the scales a u64 reaches, nothing recursive.
//!
//! The variation is the string in the parentheses of fn:format-integer's format modifier, or xsl:number's ordinal
//! attribute: an ending after a hyphen ("-er", "-a"), or the name of one of CLDR's rule sets
//! ("%spellout-ordinal-feminine"); one that is not known asks for nothing.

const POWERS: [u64; 5] = [1_000_000_000_000_000_000, 1_000_000_000_000_000, 1_000_000_000_000, 1_000_000_000, 1_000_000];

/// How the last number word of a group is written in German.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Tail {
    /// As the number's end: "eins".
    Last,
    /// Before another word: "ein".
    Joined,
    /// As an ordinal's stem: "erst", "zwanzigst".
    Ordinal,
}

const DE_UNITS: [&str; 20] = [
    "null", "eins", "zwei", "drei", "vier", "f\u{FC}nf", "sechs", "sieben", "acht", "neun", "zehn", "elf", "zw\u{F6}lf", "dreizehn", "vierzehn", "f\u{FC}nfzehn", "sechzehn", "siebzehn",
    "achtzehn", "neunzehn",
];

const DE_TENS: [&str; 10] = ["", "", "zwanzig", "drei\u{DF}ig", "vierzig", "f\u{FC}nfzig", "sechzig", "siebzig", "achtzig", "neunzig"];

/// The scales from a million up, largest first: one of them, and more.
const DE_SCALES: [(&str, &str); 5] = [("trillion", "trillionen"), ("billiarde", "billiarden"), ("billion", "billionen"), ("milliarde", "milliarden"), ("million", "millionen")];

/// 1 to 99.
fn de_below_hundred(n: u64, tail: Tail, out: &mut String) {
    if n < 20 {
        match (tail, n) {
            (Tail::Ordinal, 1) => out.push_str("erst"),
            (Tail::Ordinal, 3) => out.push_str("dritt"),
            (Tail::Ordinal, 7) => out.push_str("siebt"),
            (Tail::Ordinal, 8) => out.push_str("acht"),
            (Tail::Ordinal, _) => {
                out.push_str(DE_UNITS[n as usize]);
                out.push('t');
            }
            (Tail::Joined, 1) => out.push_str("ein"),
            _ => out.push_str(DE_UNITS[n as usize]),
        }
        return;
    }
    if !n.is_multiple_of(10) {
        out.push_str(if n % 10 == 1 { "ein" } else { DE_UNITS[(n % 10) as usize] });
        out.push_str("und");
    }
    out.push_str(DE_TENS[(n / 10) as usize]);
    if tail == Tail::Ordinal {
        out.push_str("st");
    }
}

/// 1 to 999.
fn de_below_thousand(n: u64, tail: Tail, out: &mut String) {
    if n >= 100 {
        de_below_hundred(n / 100, Tail::Joined, out);
        out.push_str("hundert");
    }
    match n % 100 {
        0 if tail == Tail::Ordinal => out.push_str("st"),
        0 => {}
        rest => de_below_hundred(rest, tail, out),
    }
}

/// 1 to 999,999.
fn de_below_million(n: u64, tail: Tail, out: &mut String) {
    if n >= 1000 {
        de_below_thousand(n / 1000, Tail::Joined, out);
        out.push_str("tausend");
    }
    match n % 1000 {
        0 if tail == Tail::Ordinal => out.push_str("st"),
        0 => {}
        rest => de_below_thousand(rest, tail, out),
    }
}

/// n in German words, or the stem of its ordinal: the millions and above are words of their own ("zwei millionen
/// einhundert"), and the ordinal of a round number of them one word with its count ("zweimillionst").
fn german(n: u64, ordinal: bool) -> String {
    if n == 0 {
        return if ordinal { "nullt" } else { "null" }.to_owned();
    }
    let mut out = String::new();
    let mut rest = n;
    for (power, (one, many)) in POWERS.into_iter().zip(DE_SCALES) {
        let count = rest / power;
        if count == 0 {
            continue;
        }
        rest %= power;
        if !out.is_empty() {
            out.push(' ');
        }
        if ordinal && rest == 0 {
            de_below_thousand(count, Tail::Joined, &mut out);
            out.push_str(one.trim_end_matches('e'));
            out.push_str("st");
        } else if count == 1 {
            out.push_str("eine ");
            out.push_str(one);
        } else {
            de_below_thousand(count, Tail::Joined, &mut out);
            out.push(' ');
            out.push_str(many);
        }
    }
    if rest > 0 {
        if !out.is_empty() {
            out.push(' ');
        }
        de_below_million(rest, if ordinal { Tail::Ordinal } else { Tail::Last }, &mut out);
    }
    out
}

/// n in German words: "null", "einundzwanzig", "einhunderteins", "eintausend", "eine million".
pub fn german_cardinal(n: u64) -> String {
    german(n, false)
}

/// n as a German ordinal in words, with the ending variation asks for - "-e" (what none asks for), "-er", "-es",
/// "-en", "-em", or CLDR's %spellout-ordinal and its -r, -s, -n and -m: "erste", "zwanzigster", "einhundertstes".
pub fn german_ordinal(n: u64, variation: &str) -> String {
    let mut out = german(n, true);
    out.push_str(match variation {
        "-er" | "%spellout-ordinal-r" => "er",
        "-es" | "%spellout-ordinal-s" => "es",
        "-en" | "%spellout-ordinal-n" => "en",
        "-em" | "%spellout-ordinal-m" => "em",
        _ => "e",
    });
    out
}

const IT_UNITS: [&str; 20] = [
    "zero", "uno", "due", "tre", "quattro", "cinque", "sei", "sette", "otto", "nove", "dieci", "undici", "dodici", "tredici", "quattordici", "quindici", "sedici", "diciassette",
    "diciotto", "diciannove",
];

const IT_TENS: [&str; 10] = ["", "", "venti", "trenta", "quaranta", "cinquanta", "sessanta", "settanta", "ottanta", "novanta"];

const IT_SCALES: [(&str, &str); 5] = [("trilione", "trilioni"), ("biliardo", "biliardi"), ("bilione", "bilioni"), ("miliardo", "miliardi"), ("milione", "milioni")];

/// The stems of the ordinals of 0 to 10.
const IT_ORDINALS: [&str; 11] = ["zeresim", "prim", "second", "terz", "quart", "quint", "sest", "settim", "ottav", "non", "decim"];

/// 1 to 99: the tens lose their vowel before uno and otto.
fn it_below_hundred(n: u64, out: &mut String) {
    if n < 20 {
        out.push_str(IT_UNITS[n as usize]);
        return;
    }
    let (tens, unit) = (IT_TENS[(n / 10) as usize], n % 10);
    out.push_str(if unit == 1 || unit == 8 { &tens[..tens.len() - 1] } else { tens });
    if unit > 0 {
        out.push_str(IT_UNITS[unit as usize]);
    }
}

/// 1 to 999: cento loses its vowel before otto and ottanta.
fn it_below_thousand(n: u64, out: &mut String) {
    if n < 100 {
        return it_below_hundred(n, out);
    }
    if n >= 200 {
        out.push_str(IT_UNITS[(n / 100) as usize]);
    }
    let rest = n % 100;
    out.push_str(if rest == 8 || (80..90).contains(&rest) { "cent" } else { "cento" });
    if rest > 0 {
        it_below_hundred(rest, out);
    }
}

/// 1 to 999,999, one word: a tre that ends a longer number takes its accent.
fn it_below_million(n: u64, out: &mut String) {
    match n / 1000 {
        0 => {}
        1 => out.push_str("mille"),
        thousands => {
            it_below_thousand(thousands, out);
            out.push_str("mila");
        }
    }
    if !n.is_multiple_of(1000) {
        it_below_thousand(n % 1000, out);
    }
    if n > 3 && n % 10 == 3 && n % 100 != 13 {
        out.pop();
        out.push('\u{E9}');
    }
}

/// n in Italian words: "zero", "ventuno", "ventitr\u{E9}", "centotto", "duemila", "un milione".
pub fn italian_cardinal(n: u64) -> String {
    if n == 0 {
        return IT_UNITS[0].to_owned();
    }
    let mut out = String::new();
    let mut rest = n;
    for (power, (one, many)) in POWERS.into_iter().zip(IT_SCALES) {
        let count = rest / power;
        if count == 0 {
            continue;
        }
        rest %= power;
        if !out.is_empty() {
            out.push(' ');
        }
        if count == 1 {
            out.push_str("un ");
            out.push_str(one);
        } else {
            it_below_million(count, &mut out);
            out.push(' ');
            out.push_str(many);
        }
    }
    if rest > 0 {
        if !out.is_empty() {
            out.push(' ');
        }
        it_below_million(rest, &mut out);
    }
    out
}

/// Whether variation asks for the feminine: "-a", the feminine ordinal indicator, or CLDR's rule set.
pub(super) fn italian_feminine(variation: &str) -> bool {
    matches!(variation, "-a" | "-\u{AA}" | "%spellout-ordinal-feminine")
}

/// The stem of the ordinal of n (11 or more): the cardinal's last word without its vowel and with "esim" - tre and
/// sei keep theirs, mila becomes mille - and a round number of millions one word with its count ("duemilionesim").
fn it_ordinal_stem(n: u64) -> String {
    let cardinal = italian_cardinal(n);
    let (head, last) = cardinal.split_at(cardinal.rfind(' ').map_or(0, |i| i + 1));
    let mut out;
    if let Some((one, _)) = IT_SCALES.iter().find(|(one, many)| last == *one || last == *many) {
        let (before, count) = head.trim_end().rsplit_once(' ').map_or(("", head.trim_end()), |(before, count)| (before, count));
        out = String::from(before);
        if !before.is_empty() {
            out.push(' ');
        }
        if count != "un" {
            out.push_str(&count.replace('\u{E9}', "e"));
        }
        out.push_str(&one[..one.len() - 1]);
    } else {
        out = String::from(head);
        if let Some(stem) = last.strip_suffix('\u{E9}') {
            out.push_str(stem);
            out.push('e');
        } else if last.ends_with("sei") {
            out.push_str(last);
        } else if let Some(stem) = last.strip_suffix("mila") {
            out.push_str(stem);
            out.push_str("mill");
        } else {
            out.push_str(&last[..last.len() - 1]);
        }
    }
    out.push_str("esim");
    out
}

/// n as an Italian ordinal in words, with the last vowel variation asks for - "-o" (what none asks for), "-a",
/// "-i", "-e", or CLDR's %spellout-ordinal-masculine and -feminine: "primo", "quinta", "ventitreesimo".
pub fn italian_ordinal(n: u64, variation: &str) -> String {
    let mut out = match usize::try_from(n).ok().and_then(|i| IT_ORDINALS.get(i)) {
        Some(stem) => (*stem).to_owned(),
        None => it_ordinal_stem(n),
    };
    out.push(match variation {
        "-i" => 'i',
        "-e" => 'e',
        v if italian_feminine(v) => 'a',
        _ => 'o',
    });
    out
}

const FR_UNITS: [&str; 17] = ["z\u{E9}ro", "un", "deux", "trois", "quatre", "cinq", "six", "sept", "huit", "neuf", "dix", "onze", "douze", "treize", "quatorze", "quinze", "seize"];

const FR_TENS: [&str; 7] = ["", "dix", "vingt", "trente", "quarante", "cinquante", "soixante"];

const FR_SCALES: [&str; 5] = ["trillion", "billiard", "billion", "milliard", "million"];

/// 1 to 19.
fn fr_below_twenty(n: u64, out: &mut String) {
    if n > 16 {
        out.push_str("dix-");
        out.push_str(FR_UNITS[(n - 10) as usize]);
    } else {
        out.push_str(FR_UNITS[n as usize]);
    }
}

/// 1 to 99, its words joined by hyphens: seventy and ninety are sixty and eighty with ten to nineteen. plural says
/// whether quatre-vingts and a round number of cents take their s: they do unless mille follows.
fn fr_below_hundred(n: u64, plural: bool, out: &mut String) {
    if n < 20 {
        return fr_below_twenty(n, out);
    }
    let (tens, rest) = match n {
        70..=79 => (60, n - 60),
        80..=99 => (80, n - 80),
        _ => (n / 10 * 10, n % 10),
    };
    out.push_str(if tens == 80 { "quatre-vingt" } else { FR_TENS[(tens / 10) as usize] });
    match rest {
        0 if tens == 80 && plural => out.push('s'),
        0 => {}
        1 | 11 if tens != 80 => {
            out.push_str("-et-");
            fr_below_twenty(rest, out);
        }
        _ => {
            out.push('-');
            fr_below_twenty(rest, out);
        }
    }
}

/// 1 to 999.
fn fr_below_thousand(n: u64, plural: bool, out: &mut String) {
    if n < 100 {
        return fr_below_hundred(n, plural, out);
    }
    if n >= 200 {
        out.push_str(FR_UNITS[(n / 100) as usize]);
        out.push(' ');
    }
    out.push_str("cent");
    match n % 100 {
        0 if n >= 200 && plural => out.push('s'),
        0 => {}
        rest => {
            out.push(' ');
            fr_below_hundred(rest, plural, out);
        }
    }
}

/// 1 to 999,999.
fn fr_below_million(n: u64, out: &mut String) {
    match n / 1000 {
        0 => {}
        1 => out.push_str("mille"),
        thousands => {
            fr_below_thousand(thousands, false, out);
            out.push_str(" mille");
        }
    }
    if !n.is_multiple_of(1000) {
        if n >= 1000 {
            out.push(' ');
        }
        fr_below_thousand(n % 1000, true, out);
    }
}

/// n in French words, as France writes them: "z\u{E9}ro", "vingt-et-un", "soixante-dix", "quatre-vingts", "deux cents",
/// "deux cent un", "mille", "un million".
pub fn french_cardinal(n: u64) -> String {
    if n == 0 {
        return FR_UNITS[0].to_owned();
    }
    let mut out = String::new();
    let mut rest = n;
    for (power, name) in POWERS.into_iter().zip(FR_SCALES) {
        let count = rest / power;
        if count == 0 {
            continue;
        }
        rest %= power;
        if !out.is_empty() {
            out.push(' ');
        }
        fr_below_thousand(count, true, &mut out);
        out.push(' ');
        out.push_str(name);
        if count > 1 {
            out.push('s');
        }
    }
    if rest > 0 {
        if !out.is_empty() {
            out.push(' ');
        }
        fr_below_million(rest, &mut out);
    }
    out
}

/// Whether variation asks for the feminine: "-e", "-re", or CLDR's rule set.
pub(super) fn french_feminine(variation: &str) -> bool {
    matches!(variation, "-e" | "-re" | "%spellout-ordinal-feminine")
}

/// n as a French ordinal in words: "premier" (the feminine "premi\u{E8}re" when variation asks for it), and from two on
/// the cardinal with its last word made ordinal - "deuxi\u{E8}me", "cinqui\u{E8}me", "neuvi\u{E8}me", "vingt-et-uni\u{E8}me",
/// "quatre-vingti\u{E8}me", "milli\u{E8}me" - a round number of millions with its count ("deux-millioni\u{E8}me").
pub fn french_ordinal(n: u64, variation: &str) -> String {
    if n == 1 {
        return if french_feminine(variation) { "premi\u{E8}re" } else { "premier" }.to_owned();
    }
    let cardinal = french_cardinal(n);
    let (head, last) = cardinal.split_at(cardinal.rfind([' ', '-']).map_or(0, |i| i + 1));
    let mut out;
    if let Some(name) = FR_SCALES.iter().find(|name| last.strip_suffix('s').unwrap_or(last) == **name) {
        let count = head.trim_end();
        out = String::new();
        if count != "un" {
            out.push_str(count);
            out.push('-');
        }
        out.push_str(name);
    } else {
        out = String::from(head);
        out.push_str(match last {
            "cinq" => "cinqu",
            "neuf" => "neuv",
            "cents" => "cent",
            "vingts" => "vingt",
            word => word.strip_suffix('e').unwrap_or(word),
        });
    }
    out.push_str("i\u{E8}me");
    out
}
