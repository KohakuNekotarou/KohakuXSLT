//! Reading regular expressions (M2b Task 2): the flags (F&O 3.1 section 5.6.2), the grammar of XSD 1.1 appendix G
//! with F&O's additions (5.6.1) and what is refused (FORX0001, FORX0002). The cases are the specifications' and
//! the W3C test suite's (fn-matches, fn-matches.re).

use super::charset::CharSet;
use super::syntax::{Flags, Node, Parsed, parse};

fn parsed(pattern: &str, flags: &str) -> Result<Parsed, String> {
    let flags = Flags::parse(flags).map_err(|e| e.code)?;
    parse(pattern, &flags).map_err(|e| e.code)
}

/// "ok", or the code of the error reading raised.
fn code(pattern: &str, flags: &str) -> String {
    match parsed(pattern, flags) {
        Ok(_) => "ok".into(),
        Err(code) => code,
    }
}

fn tree(pattern: &str, flags: &str) -> Node {
    parsed(pattern, flags).unwrap_or_else(|e| panic!("{pattern}: {e}")).root
}

fn set_of(node: Node) -> CharSet {
    match node {
        Node::Set(set) => set,
        Node::Char(c) => CharSet::single(c),
        other => panic!("not a set: {other:?}"),
    }
}

#[test]
fn syntax_flags() {
    for flags in ["", "smixq", "ss", "q", "iq"] {
        assert!(Flags::parse(flags).is_ok(), "{flags:?}");
    }
    for flags in ["p", " ", "X", "M", "w", "s m"] {
        assert_eq!(Flags::parse(flags).map(|_| ()).map_err(|e| e.code), Err("FORX0001".to_owned()), "{flags:?}");
    }
    let all = Flags::parse("smixq").unwrap();
    assert!(all.dot_all && all.multi_line && all.case_insensitive && all.extended && all.literal);
    assert_eq!(Flags::parse("").unwrap(), Flags::default());
}

#[test]
fn syntax_accepts() {
    for pattern in [
        "",
        "a|b",
        "a|",
        "|",
        "()",
        "(|a)",
        "(?:ab)+?",
        "a{2}",
        "a{2,}",
        "a{2,3}?",
        "a{007,7}",
        "[a-z-[aeiou]]",
        "[^^]",
        "[a^]",
        "[a-k-z]",
        "[a-]",
        "[-a]",
        "[--]",
        "[a--[b]]",
        r"[\p{L}-[a]]",
        r"\p{IsBasicLatin}",
        r"\p{IsLatin-1Supplement}",
        r"\P{Nd}",
        r"\i\c\d\w\s\S\I\C\D\W",
        r"\$",
        "^$",
        r"(a)\1",
        "a{0}",
        "^*",
        r"[a-\}]",
        "[a-a-x-x]",
        "[^a-d-b-c]",
        "[a-c-1-4x-z-7-9]",
        r"[\--a]",
        r"\n\r\t\\\|\.\?\*\+\(\)\{\}\-\[\]\^",
        r"[\n\r\t\\\|\.\-\^\?\*\+\{\}\[\]\(\)]",
    ] {
        assert_eq!(code(pattern, ""), "ok", "{pattern}");
    }
}

#[test]
fn syntax_refuses() {
    for pattern in [
        "[^]",
        "[]",
        r"[a-\b]",
        "[a--]",
        "[--z]",
        "[z-a]",
        r"[a-\\]",
        r"[a-\[]",
        r"[a-\-]",
        "[-[a]]",
        r"\0",
        r"\3",
        r"(asd)[\1]",
        r"(asd)[asd\0]",
        r"^((#)abc\1)$",
        r"(a)(b)(c)(d)(e)(f)(g)(h)(i)(j)(k)(l)((m)(n)(o)(p)(q)\13)$",
        "a**",
        "a???",
        "a{2}{3}",
        "*a",
        "a|*b",
        "a{2,1}",
        "a{",
        "a{1",
        "a{x}",
        "a{,2}",
        "}",
        "]",
        "(?i)a",
        "(?=a)",
        "(",
        ")",
        "a)",
        "[a",
        r"[\d-z-[a]",
        r"\P{L",
        r"\pL",
        r"\p{}",
        r"\p{Is}",
        r"\p{Lx}",
        r"\p{Cs}",
        r"\p{IsBadBlockName}",
        r"\p{Is Latin}",
        "[a-z-[b]c]",
        r"\b",
        r"\a",
        "\\",
    ] {
        assert_eq!(code(pattern, ""), "FORX0002", "{pattern}");
    }
}

#[test]
fn syntax_back_references() {
    // \11 with one group: the back-reference \1, then the character 1.
    let p = parsed(r"^(#)abc\11$", "").unwrap();
    assert_eq!(p.groups, 1);
    let Node::Concat(items) = &p.root else { panic!("{:?}", p.root) };
    assert_eq!(items[5..], [Node::BackRef(1), Node::Char('1'), Node::End]);
    let eleven = format!("{}\\11", "(a)".repeat(11));
    let Node::Concat(items) = tree(&eleven, "") else { panic!() };
    assert_eq!(items.last(), Some(&Node::BackRef(11)));
    let Node::Concat(items) = tree(r"(a)\10", "") else { panic!() };
    assert_eq!(items[1..], [Node::BackRef(1), Node::Char('0')]);
}

#[test]
fn syntax_extended() {
    assert_eq!(tree("hello world", "x"), tree("helloworld", ""));
    assert_eq!(tree(" he ll o\t\n\rw orld ", "x"), tree("helloworld", ""));
    assert_eq!(tree("hello[ ]world", "x"), tree("hello[ ]world", ""));
    assert_eq!(tree(r"hello\ sworld", "x"), tree(r"hello\sworld", ""));
    assert_eq!(tree(r"\p{ IsBasicLatin}+", "x"), tree(r"\p{IsBasicLatin}+", ""));
    assert_eq!(tree(r"\p{ I s B a s i c L a t i n }+", "x"), tree(r"\p{IsBasicLatin}+", ""));
    assert_eq!(tree("[ a-[ a]]", "x"), tree("[ a-[ a]]", ""));
    assert_eq!(tree(".*", "q"), Node::Concat(vec![Node::Char('.'), Node::Char('*')]));
    assert_eq!(tree("a b", "qx"), Node::Concat(vec![Node::Char('a'), Node::Char(' '), Node::Char('b')]));
    assert_eq!(code("(", "q"), "ok");
}

#[test]
fn syntax_case_insensitive() {
    let k = set_of(tree("k", "i"));
    assert!(k.contains('k') && k.contains('K') && k.contains('\u{212A}'));
    assert_eq!(tree("1", "i"), Node::Char('1'));
    let class = set_of(tree("[A-Z-[IO]]", "i"));
    assert!(class.contains('a') && class.contains('B') && !class.contains('i') && !class.contains('o') && !class.contains('\u{131}'));
    assert!(!set_of(tree("[^Q]", "i")).contains('q'));
    assert!(!set_of(tree(r"\p{Lu}", "i")).contains('m') && set_of(tree(r"\P{Lu}", "i")).contains('m'));
    assert!(!set_of(tree(r"[\p{Lu}]", "i")).contains('m'));
    let dot = set_of(tree(".", ""));
    assert!(!dot.contains('\n') && !dot.contains('\r') && dot.contains('a'));
    assert!(set_of(tree(".", "s")).contains('\n'));
}

#[test]
fn syntax_groups() {
    let p = parsed("A(BC(?:D(EF(GH[()]))))", "").unwrap();
    assert_eq!(p.groups, 3);
    assert_eq!(p.last_descendant[1..], [3, 3, 3]);
    let p = parsed("(a)(b(c))", "").unwrap();
    assert_eq!(p.last_descendant[1..], [1, 3, 3]);
    assert_eq!(parsed("a", "").unwrap().groups, 0);
}

/// n groups, one inside another, around "a"; and n character classes, one subtracted inside another.
fn nested(n: usize) -> (String, String) {
    let groups = format!("{}a{}", "(".repeat(n), ")".repeat(n));
    let classes = format!("{}[b]{}", "[a-".repeat(n - 1), "]".repeat(n - 1));
    (groups, classes)
}

#[test]
fn syntax_limits() {
    let (groups, classes) = nested(256);
    assert_eq!((code(&groups, ""), code(&classes, "")), ("ok".into(), "ok".into()));
    let (groups, classes) = nested(257);
    assert_eq!((code(&groups, ""), code(&classes, "")), ("FORX0002".into(), "FORX0002".into()));
    assert_eq!(code(&"a".repeat(100_000), ""), "ok");
    let Node::Repeat { min, max, .. } = tree("a{99999999999999999999999999}", "") else { panic!() };
    assert_eq!((min, max), (u64::MAX, u64::MAX));
    assert_eq!(code("a{99999999999999999999999999,9}", ""), "FORX0002");
    assert_eq!(code("a{18446744073709551616,18446744073709551615}", ""), "FORX0002");
    assert_eq!(code("a{18446744073709551615,18446744073709551616}", ""), "ok");
}

#[test]
fn syntax_class_memory() {
    // A class holding \w holds as many ranges as \w; 20,000 classes of different text would hold millions of them:
    // past the limit, KXLM0005 rather than memory without end.
    assert!(super::charset::word_chars().ranges().len() > 400);
    let distinct: String = (0..20_000u32).filter_map(|i| char::from_u32(0x4E00 + i)).map(|c| format!("[\\w{c}]")).collect();
    assert_eq!(code(&distinct, ""), "KXLM0005");
    // The same escape or class again costs no more.
    assert_eq!(code(&r"\w".repeat(20_000), ""), "ok");
    assert_eq!(code(&r"[\w-]".repeat(20_000), ""), "ok");
    assert_eq!(code(&r"\p{L}\P{L}".repeat(20_000), "i"), "ok");
}

#[test]
#[cfg_attr(debug_assertions, ignore = "the stack a level costs is measured in the release build")]
fn syntax_nesting_on_a_small_stack() {
    let (groups, classes) = nested(256);
    let read = std::thread::Builder::new().stack_size(512 * 1024).spawn(move || (code(&groups, ""), code(&classes, ""))).unwrap();
    assert_eq!(read.join().unwrap(), ("ok".into(), "ok".into()));
}
