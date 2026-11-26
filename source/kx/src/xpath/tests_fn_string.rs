//! The tests of the string functions (F&O 3.1 sections 5.2-5.5) and of the QName functions (section 10) - M1c Task 6.
//! The expectations are the specification's examples where it gives them.

use super::test_helpers::{EvalSetup, run, run_on, run_with};

const DOC: &str = r#"<r xmlns:p="urn:p"><a id="1"><b>x</b><b>y</b></a><a id="2"><c/><p:b/></a><!--k--><?pi d?></r>"#;

fn on_doc(expression: &str) -> String {
    run_with(expression, &EvalSetup { xml: DOC.to_owned(), namespaces: vec![("p".into(), "urn:p".into())], ..EvalSetup::default() })
}

#[test]
fn fn_string_basics() {
    assert_eq!(run("concat('a')"), "XPST0017");
    assert_eq!(run("concat('a', (), 1)"), "string \"a1\"");
    assert_eq!(run("concat('un', 'grateful')"), "string \"ungrateful\"");
    assert_eq!(run("concat('Thy ', (), 'old ', \"groans\", \"\", ' ring', ' yet', ' in', ' my', ' ancient',' ears.')"), "string \"Thy old groans ring yet in my ancient ears.\"");
    assert_eq!(run("concat('Ciao!', ())"), "string \"Ciao!\"");
    assert_eq!(run("concat(01, 02, 03, 04, true())"), "string \"1234true\"");
    assert_eq!(run("concat((1, 2), 'a')"), "XPTY0004");
    assert_eq!(run("string-join((1, 2, 3), ', ')"), "string \"1, 2, 3\"");
    assert_eq!(run("string-join(1 to 9)"), "string \"123456789\"");
    assert_eq!(run("string-join(('Now', 'is', 'the', 'time', '...'), ' ')"), "string \"Now is the time ...\"");
    assert_eq!(run("string-join((), 'separator')"), "string \"\"");
    assert_eq!(run("normalize-space(' a  b ')"), "string \"a b\"");
    assert_eq!(run("normalize-space(' The wealthy curled darlings of our nation. ')"), "string \"The wealthy curled darlings of our nation.\"");
    assert_eq!(run("normalize-space(())"), "string \"\"");
    assert_eq!(run("normalize-space('\t x\n\ry ')"), "string \"x y\"");
    assert_eq!(run_on("<a> x  y </a>", "normalize-space()"), "string \"x y\"");
    assert_eq!(run("normalize-space()"), "XPDY0002");
    assert_eq!(run("translate('bar', 'abc', 'ABC')"), "string \"BAr\"");
    assert_eq!(run("translate('--aaa--', 'abc-', 'ABC')"), "string \"AAA\"");
    assert_eq!(run("translate('abcdabc', 'abc', 'AB')"), "string \"ABdAB\"");
    assert_eq!(run("translate('aba', 'aa', 'xy')"), "string \"xbx\""); // the first occurrence decides
    assert_eq!(run("translate((), 'a', 'b')"), "string \"\"");
    assert_eq!(run("upper-case('a')"), "string \"A\"");
    assert_eq!(run("lower-case('A')"), "string \"a\"");
}

#[test]
fn fn_normalize_unicode() {
    // F&O 3.1 section 5.4.6 and qt3 fn/normalize-unicode.xml.
    assert_eq!(run("normalize-unicode('Nothing to normalize.')"), "string \"Nothing to normalize.\"");
    assert_eq!(run("normalize-unicode(())"), "string \"\"");
    assert_eq!(run("normalize-unicode((), 'NFC')"), "string \"\"");
    assert_eq!(run("normalize-unicode('A\u{30A}') eq '\u{C5}'"), "boolean true");
    assert_eq!(run("normalize-unicode('A\u{30A}', 'nFc') eq '\u{C5}'"), "boolean true");
    assert_eq!(run("normalize-unicode('A\u{30A}', ' NFC ') eq '\u{C5}'"), "boolean true");
    assert_eq!(run("normalize-unicode('\u{C5}') eq normalize-unicode('\u{212B}')"), "boolean true");
    assert_eq!(run("normalize-unicode('\u{C5}', '') eq normalize-unicode('\u{212B}', '')"), "boolean false");
    assert_eq!(run("normalize-unicode('\u{C5}', 'NFD') eq 'A\u{30A}'"), "boolean true");
    assert_eq!(run("normalize-unicode('\u{FB01}', 'NFKC')"), "string \"fi\"");
    assert_eq!(run("normalize-unicode('\u{FB01}', 'nfkd')"), "string \"fi\"");
    assert_eq!(run("string-to-codepoints(normalize-unicode(codepoints-to-string(2494), 'FULLY-NORMALIZED'))"), "integer 32, integer 2494");
    assert_eq!(run("string-to-codepoints(normalize-unicode('e\u{302}\u{FDD0}e\u{302}\u{FDD0}e\u{302}'))"), "integer 234, integer 64976, integer 234, integer 64976, integer 234");
    assert_eq!(run("normalize-unicode('\u{E8}', 'chancesareyoudonotsupportthis123ifyoudowaoo')"), "FOCH0003");
    assert_eq!(run("normalize-unicode('', ())"), "XPTY0004");
    assert_eq!(run("normalize-unicode(12)"), "XPTY0004");
    assert_eq!(run("normalize-unicode('a', 'NFC', 'x')"), "XPST0017");
}

#[test]
fn case_mappings() {
    // F&O 3.1 sections 5.4.7 and 5.4.8; qt3tests fn/upper-case.xml and fn/lower-case.xml.
    println!("Unicode version of the case mappings: {:?}", char::UNICODE_VERSION);
    for (expression, expected) in [
        ("upper-case('ABc!D')", "string \"ABC!D\""),
        ("lower-case('ABc!D')", "string \"abc!d\""),
        ("upper-case(())", "string \"\""),
        ("lower-case(())", "string \"\""),
        ("string-to-codepoints(upper-case(codepoints-to-string(223)))", "integer 83, integer 83"),
        ("string-to-codepoints(upper-case(codepoints-to-string(459)))", "integer 458"),
        ("string-to-codepoints(upper-case(codepoints-to-string(64279)))", "integer 1348, integer 1341"),
        ("string-to-codepoints(lower-case(codepoints-to-string(304)))", "integer 105, integer 775"),
        ("string-to-codepoints(lower-case(codepoints-to-string(459)))", "integer 460"),
        ("lower-case('\u{391}\u{3A3}')", "string \"\u{3B1}\u{3C2}\""),
        ("lower-case('\u{391}\u{3A3}\u{391}')", "string \"\u{3B1}\u{3C3}\u{3B1}\""),
        ("upper-case(lower-case('AbcDH'))", "string \"ABCDH\""),
        ("upper-case()", "XPST0017"),
        ("lower-case('a', 'b')", "XPST0017"),
    ] {
        assert_eq!(run(expression), expected, "{expression}");
    }
    let started = std::time::Instant::now();
    assert_eq!(run("string-length(upper-case(string-join((1 to 1000000) ! '\u{DF}')))"), "integer 2000000");
    assert!(started.elapsed() < std::time::Duration::from_secs(10), "{:?}", started.elapsed());
}

#[test]
fn fn_string_matching_and_comparing() {
    assert_eq!(run("contains('abc', '')"), "boolean true");
    assert_eq!(run("contains('', 'a')"), "boolean false");
    assert_eq!(run("contains((), ())"), "boolean true");
    assert_eq!(run("contains('tattoo', 'tt')"), "boolean true");
    assert_eq!(run("contains('tattoo', 'TT')"), "boolean false");
    assert_eq!(run("starts-with('tattoo', 'tat')"), "boolean true");
    assert_eq!(run("starts-with('tattoo', 'att')"), "boolean false");
    assert_eq!(run("starts-with((), ())"), "boolean true");
    assert_eq!(run("ends-with('tattoo', 'tattoo')"), "boolean true");
    assert_eq!(run("ends-with('tattoo', 'atto')"), "boolean false");
    assert_eq!(run("ends-with((), ())"), "boolean true");
    assert_eq!(run("substring-before('tattoo', 'attoo')"), "string \"t\"");
    assert_eq!(run("substring-before('tattoo', 'tatto')"), "string \"\"");
    assert_eq!(run("substring-before('abc', 'x')"), "string \"\"");
    assert_eq!(run("substring-before('abc', '')"), "string \"\"");
    assert_eq!(run("substring-before((), ())"), "string \"\"");
    assert_eq!(run("substring-after('tattoo', 'tat')"), "string \"too\"");
    assert_eq!(run("substring-after('tattoo', 'tattoo')"), "string \"\"");
    assert_eq!(run("substring-after('abc', '')"), "string \"abc\"");
    assert_eq!(run("substring-after('abc', 'x')"), "string \"\"");
    assert_eq!(run("substring-after((), ())"), "string \"\"");
    assert_eq!(run("contains(xs:anyURI('http://a/b'), '/b')"), "boolean true");
    assert_eq!(run("contains(1, '1')"), "XPTY0004");
    assert_eq!(run("compare('abc', 'abd')"), "integer -1");
    assert_eq!(run("compare('abc', 'abc')"), "integer 0");
    assert_eq!(run("compare('b', 'a')"), "integer 1");
    assert_eq!(run("compare((), 'a')"), "()");
    assert_eq!(run("compare('a', 'b', 'http://example.com/c')"), "FOCH0002");
    assert_eq!(run("compare('a', 'b', 'http://www.w3.org/2005/xpath-functions/collation/codepoint')"), "integer -1");
    assert_eq!(run("contains('a', 'b', 'http://example.com/c')"), "FOCH0002");
    assert_eq!(run("starts-with('a', 'a', 'http://www.w3.org/2005/xpath-functions/collation/codepoint')"), "boolean true");
    assert_eq!(run("substring-after('a', 'a', 'http://example.com/c')"), "FOCH0002");
    assert_eq!(run("codepoint-equal('abcd', 'abcd')"), "boolean true");
    assert_eq!(run("codepoint-equal('abcd', 'abcd ')"), "boolean false");
    assert_eq!(run("codepoint-equal('', '')"), "boolean true");
    assert_eq!(run("codepoint-equal('', ())"), "()");
    assert_eq!(run("codepoint-equal((), ())"), "()");
    assert_eq!(run("contains-token('red green blue ', 'red')"), "boolean true");
    assert_eq!(run("contains-token(('red', 'green', 'blue'), ' red ')"), "boolean true");
    assert_eq!(run("contains-token('red, green, blue', 'red')"), "boolean false");
    assert_eq!(run("contains-token((), 'red')"), "boolean false");
    assert_eq!(run("contains-token('a b', ' ')"), "boolean false");
    assert_eq!(run("contains-token('a\tb\nc', 'c')"), "boolean true");
    assert_eq!(run("contains-token('a b', 'a b')"), "boolean false");
    assert_eq!(run("contains-token('a', 'a', 'http://example.com/c')"), "FOCH0002");
}

#[test]
fn fn_relative_collation_uris() {
    // F&O 3.1 section 5.3.5: a relative collation URI is resolved against the static base URI (qt3
    // fn-substring-after-23 and fn-substring-before-23).
    let base = EvalSetup { base_uri: "http://www.w3.org/2005/xpath-functions/".into(), ..EvalSetup::default() };
    assert_eq!(run_with("substring-after('banana', 'a', 'collation/codepoint')", &base), "string \"nana\"");
    assert_eq!(run_with("substring-before('banana', 'n', 'collation/codepoint')", &base), "string \"ba\"");
    assert_eq!(run_with("compare('a', 'b', 'collation/codepoint')", &base), "integer -1");
    assert_eq!(run_with("contains-token('a b', 'b', 'collation/codepoint')", &base), "boolean true");
    assert_eq!(run_with("distinct-values(('a', 'a'), 'collation/codepoint')", &base), "string \"a\"");
    assert_eq!(run_with("deep-equal(1, 1, 'collation/codepoint')", &base), "boolean true");
    assert_eq!(run_with("compare('a', 'b', 'collation/other')", &base), "FOCH0002");
    let deeper = EvalSetup { base_uri: "http://www.w3.org/2005/xpath-functions/x/y".into(), ..EvalSetup::default() };
    assert_eq!(run_with("compare('a', 'b', '../collation/codepoint')", &deeper), "integer -1");
    // Without a static base URI a relative one cannot be resolved.
    assert_eq!(run("compare('a', 'b', 'collation/codepoint')"), "FOCH0002");
}

#[test]
fn fn_substring_rules() {
    // F&O 3.1 section 5.4.3, the examples.
    assert_eq!(run("substring('motor car', 6)"), "string \" car\"");
    assert_eq!(run("substring('metadata', 4, 3)"), "string \"ada\"");
    assert_eq!(run("substring('12345', 1.5, 2.6)"), "string \"234\"");
    assert_eq!(run("substring('12345', 0, 3)"), "string \"12\"");
    assert_eq!(run("substring('12345', 5, -3)"), "string \"\"");
    assert_eq!(run("substring('12345', -3, 5)"), "string \"1\"");
    assert_eq!(run("substring('12345', 0 div 0E0, 3)"), "string \"\"");
    assert_eq!(run("substring('12345', 1, 0 div 0E0)"), "string \"\"");
    assert_eq!(run("substring((), 1, 3)"), "string \"\"");
    assert_eq!(run("substring('12345', -42, 1 div 0E0)"), "string \"12345\"");
    assert_eq!(run("substring('12345', -1 div 0E0, 1 div 0E0)"), "string \"\"");
    // And from the rules.
    assert_eq!(run("substring('12345', 1, 1 div 0E0)"), "string \"12345\"");
    assert_eq!(run("substring('12345', 2.5)"), "string \"345\""); // fn:round(2.5) is 3
    assert_eq!(run("substring('12345', 6)"), "string \"\"");
    assert_eq!(run("substring('12345', 1e300, 1e300)"), "string \"\"");
}

#[test]
fn fn_string_code_points() {
    // Positions and lengths count code points: Japanese, a character outside the BMP.
    assert_eq!(run("string-length('\u{65E5}\u{672C}')"), "integer 2");
    assert_eq!(run("substring('\u{65E5}\u{672C}\u{8A9E}', 2)"), "string \"\u{672C}\u{8A9E}\"");
    assert_eq!(run("string-length('\u{1F600}')"), "integer 1");
    assert_eq!(run("substring('a\u{1F600}b', 2, 1)"), "string \"\u{1F600}\"");
    assert_eq!(run("string-length(())"), "integer 0");
    assert_eq!(run("string-length('Harp not on that string, madam; that is past.')"), "integer 45");
    assert_eq!(run_on("<a>\u{65E5}\u{672C}</a>", "string-length()"), "integer 2");
    assert_eq!(run("1234 ! string-length()"), "integer 4");
    assert_eq!(run("string-length()"), "XPDY0002");
    assert_eq!(run("string-to-codepoints('Th\u{E9}r\u{E8}se')"), "integer 84, integer 104, integer 233, integer 114, integer 232, integer 115, integer 101");
    assert_eq!(run("string-to-codepoints('\u{1F600}')"), "integer 128512");
    assert_eq!(run("string-to-codepoints('')"), "()");
    assert_eq!(run("codepoints-to-string((2309, 2358, 2378, 2325))"), "string \"\u{905}\u{936}\u{94A}\u{915}\"");
    assert_eq!(run("codepoints-to-string((66, 65, 67, 72))"), "string \"BACH\"");
    assert_eq!(run("codepoints-to-string(())"), "string \"\"");
    assert_eq!(run("codepoints-to-string(128512)"), "string \"\u{1F600}\"");
    assert_eq!(run("codepoints-to-string(0)"), "FOCH0001");
    assert_eq!(run("codepoints-to-string(55296)"), "FOCH0001"); // a surrogate
    assert_eq!(run("codepoints-to-string(65534)"), "FOCH0001"); // U+FFFE is not an XML character
    assert_eq!(run("codepoints-to-string(1114112)"), "FOCH0001"); // past U+10FFFF
    assert_eq!(run("codepoints-to-string(-1)"), "FOCH0001");
    assert_eq!(run("codepoints-to-string(99999999999999999999)"), "FOCH0001");
    assert_eq!(run("translate('\u{3042}\u{3044}', '\u{3042}', '\u{30A2}')"), "string \"\u{30A2}\u{3044}\"");
    assert_eq!(run("contains('\u{65E5}\u{672C}\u{8A9E}', '\u{672C}')"), "boolean true");
    assert_eq!(run("substring-after('\u{65E5}\u{672C}\u{8A9E}', '\u{65E5}')"), "string \"\u{672C}\u{8A9E}\"");
    assert_eq!(run("substring-before('\u{65E5}\u{672C}\u{8A9E}', '\u{8A9E}')"), "string \"\u{65E5}\u{672C}\"");
    // Code point order, not UTF-16 order (where a surrogate pair sorts below U+FFFD).
    assert_eq!(run("compare('\u{1F600}', '\u{FFFD}')"), "integer 1");
}

#[test]
fn fn_qnames() {
    assert_eq!(run("QName('http://www.example.com/example', 'person')"), "QName {http://www.example.com/example}person");
    assert_eq!(run("QName('http://www.example.com/example', 'ht:person')"), "QName {http://www.example.com/example}ht:person");
    assert_eq!(run("QName('', 'x')"), "QName {}x");
    assert_eq!(run("QName('', 'p:x')"), "FOCA0002");
    assert_eq!(run("QName((), 'p:x')"), "FOCA0002");
    assert_eq!(run("QName('u', '1x')"), "FOCA0002");
    assert_eq!(run("QName('u', 'a:b:c')"), "FOCA0002");
    assert_eq!(run("QName('u', ':x')"), "FOCA0002");
    assert_eq!(run("QName('', ' ')"), "FOCA0002");
    assert_eq!(run("prefix-from-QName(QName('u', 'p:l'))"), "NCName \"p\"");
    assert_eq!(run("prefix-from-QName(QName('u', 'l'))"), "()");
    assert_eq!(run("prefix-from-QName(())"), "()");
    assert_eq!(run("local-name-from-QName(QName('u', 'p:l'))"), "NCName \"l\"");
    assert_eq!(run("local-name-from-QName(QName('http://www.example.com/example', 'person'))"), "NCName \"person\"");
    assert_eq!(run("namespace-uri-from-QName(QName('u', 'l'))"), "anyURI \"u\"");
    assert_eq!(run("namespace-uri-from-QName(QName('', 'l'))"), "anyURI \"\"");
    assert_eq!(run("namespace-uri-from-QName(())"), "()");
    assert_eq!(run("local-name-from-QName('p:l')"), "XPTY0004"); // a string is not converted to a QName
    // In the prefix codes' order: xml is always in scope.
    assert_eq!(on_doc("in-scope-prefixes(/r)"), "NCName \"xml\", NCName \"p\"");
    assert_eq!(on_doc("namespace-uri-for-prefix('p', /r)"), "anyURI \"urn:p\"");
    assert_eq!(on_doc("namespace-uri-for-prefix('xml', /r)"), "anyURI \"http://www.w3.org/XML/1998/namespace\"");
    assert_eq!(on_doc("namespace-uri-for-prefix('zz', /r)"), "()");
    assert_eq!(on_doc("namespace-uri-for-prefix('', /r)"), "()");
    assert_eq!(on_doc("resolve-QName('p:x', /r)"), "QName {urn:p}p:x");
    assert_eq!(on_doc("resolve-QName('x', /r)"), "QName {}x");
    assert_eq!(on_doc("resolve-QName('zz:x', /r)"), "FONS0004");
    assert_eq!(on_doc("resolve-QName('1x', /r)"), "FOCA0002");
    assert_eq!(on_doc("resolve-QName((), /r)"), "()");
    assert_eq!(on_doc("resolve-QName('x', /)"), "XPTY0004"); // a document node is not an element
    assert_eq!(on_doc("in-scope-prefixes(/)"), "XPTY0004");
    // F&O 3.1 section 10.2.5's element: a default namespace, undeclared on the child.
    let e = r#"<z:a xmlns="http://example.org/one" xmlns:z="http://example.org/two"><b xmlns=""/></z:a>"#;
    assert_eq!(run_on(e, "namespace-uri-for-prefix('z', /*)"), "anyURI \"http://example.org/two\"");
    assert_eq!(run_on(e, "namespace-uri-for-prefix('', /*)"), "anyURI \"http://example.org/one\"");
    assert_eq!(run_on(e, "namespace-uri-for-prefix((), /*)"), "anyURI \"http://example.org/one\"");
    assert_eq!(run_on(e, "namespace-uri-for-prefix('', /*/*)"), "()");
    assert_eq!(run_on(e, "in-scope-prefixes(/*)"), "string \"\", NCName \"xml\", NCName \"z\"");
    assert_eq!(run_on(e, "in-scope-prefixes(/*/*)"), "NCName \"xml\", NCName \"z\"");
    assert_eq!(run_on(e, "resolve-QName('n', /*)"), "QName {http://example.org/one}n");
    assert_eq!(run_on(e, "resolve-QName('n', /*/*)"), "QName {}n");
}
