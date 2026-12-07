//! Sorting (XSLT 3.0 section 13) - M3c Task 1. The expectations are the specification's and xslt30-test's (sort).

use std::cmp::Ordering;
use std::sync::Arc;

use super::test_helpers::{XSL, run_xsl, run_xsl_dc, run_xsl_messages};
use crate::collation::{Collations, Collator};

fn sheet(body: &str) -> String {
    format!("<xsl:stylesheet version='3.0' xmlns:xsl='{XSL}' xmlns:f='urn:f' xmlns:xs='http://www.w3.org/2001/XMLSchema' exclude-result-prefixes='f xs'>{body}</xsl:stylesheet>")
}

const SOURCE: &str = "<doc><e n='3' s='b'/><e n='1' s='a'/><e n='2' s='c'/><e n='1' s='d'/></doc>";

/// The @s of doc/e of source in the order the sort key specification sorts gives.
fn each_in(source: &str, sorts: &str) -> String {
    run_xsl(&sheet(&format!("<xsl:template match='/'><xsl:for-each select='doc/e'>{sorts}<xsl:value-of select='@s'/></xsl:for-each></xsl:template>")), Some(source))
}

fn each(sorts: &str) -> String {
    each_in(SOURCE, sorts)
}

/// The items of select sorted by sorts, joined by spaces (xsl:perform-sort).
fn sorted(select: &str, sorts: &str) -> String {
    run_xsl(&sheet(&format!("<xsl:template name='xsl:initial-template'><xsl:variable name='r' as='item()*'><xsl:perform-sort select=\"{select}\">{sorts}</xsl:perform-sort></xsl:variable><xsl:value-of select='$r'/></xsl:template>")), None)
}

#[test]
fn numbers_orders_and_ties() {
    // Section 13.1.1: by the first key, then the next; equal keys keep their order, descending too.
    assert_eq!(each("<xsl:sort select='@n' data-type='number'/>"), "adcb");
    assert_eq!(each("<xsl:sort select='@n' data-type='number' order='descending'/>"), "bcad");
    assert_eq!(each("<xsl:sort select='@n' data-type='number'/><xsl:sort select='@s' order='descending'/>"), "dacb");
    assert_eq!(each("<xsl:sort select='@n' order=' descending '/>"), "bcad");
    // Without data-type an untyped attribute sorts as a string; data-type='number' as a double.
    let tens = "<doc><e n='10' s='t'/><e n='9' s='n'/><e n='x' s='x'/></doc>";
    assert_eq!(each_in(tens, "<xsl:sort select='@n'/>"), "tnx");
    assert_eq!(each_in(tens, "<xsl:sort select='@n' data-type='number'/>"), "xnt");
    assert_eq!(each_in(tens, "<xsl:sort select='number(@n)'/>"), "xnt");
    // No select and no content: the item itself (select=".").
    assert_eq!(sorted("3, 1, 2", "<xsl:sort/>"), "1 2 3");
    // The content makes the key.
    assert_eq!(each("<xsl:sort><xsl:sequence select='-xs:integer(@n)'/></xsl:sort>"), "bcad");
}

#[test]
fn empty_keys_nan_and_promotion() {
    // Section 13.1.2: the empty sort key values first, then NaN (NaN values equal to each other), then the rest.
    assert_eq!(sorted("3, (), xs:double('NaN'), 1", "<xsl:sort/>"), "NaN 1 3");
    let holes = "<doc><e n='2' s='a'/><e s='b'/><e n='5' s='c'/><e s='d'/></doc>";
    assert_eq!(each_in(holes, "<xsl:sort select='@n'/>"), "bdac");
    assert_eq!(each_in(holes, "<xsl:sort select='@n' order='descending'/>"), "cabd");
    assert_eq!(each_in(holes, "<xsl:sort select='xs:double(@n)'/><xsl:sort select='@s' order='descending'/>"), "dbac");
    assert_eq!(sorted("xs:float('NaN'), 1, xs:double('NaN'), 0", "<xsl:sort/>"), "NaN NaN 0 1");
    // data-type='number' converts with fn:number (an empty key is NaN, so it ties with the NaNs); 'text' with
    // fn:string.
    assert_eq!(each_in("<doc><e s='a' n='2'/><e s='b'/><e s='c' n='q'/><e s='d' n='1'/></doc>", "<xsl:sort select='@n' data-type='number'/>"), "bcda");
    assert_eq!(sorted("10, 9, 100", "<xsl:sort data-type='text'/>"), "10 100 9");
    // Decimals and doubles together compare as doubles (one lt for all the values): these three are equal, and keep
    // their order.
    assert_eq!(sorted("xs:decimal('0.30000000000000001'), 0.3e0, xs:decimal('0.3')", "<xsl:sort/>"), "0.30000000000000001 0.3 0.3");
    // Mixed strings and anyURIs and untyped values compare as strings.
    assert_eq!(sorted("xs:anyURI('b'), 'c', xs:untypedAtomic('a')", "<xsl:sort/>"), "a b c");
}

#[test]
fn sort_key_errors() {
    // XTDE1030: two ordinary values lt cannot compare (xslt30-test sort-080).
    assert_eq!(sorted("1, 'a'", "<xsl:sort/>"), "XTDE1030");
    assert_eq!(sorted("xs:date('2011-12-31'), xs:untypedAtomic('2017-01-05')", "<xsl:sort/>"), "XTDE1030");
    assert_eq!(sorted("xs:QName('xs:a'), xs:QName('xs:b')", "<xsl:sort/>"), "XTDE1030");
    assert_eq!(sorted("xs:gYear('2001'), xs:gYear('2002')", "<xsl:sort/>"), "XTDE1030");
    // One value of a type without an order is no pair.
    assert_eq!(sorted("xs:QName('xs:a'), ()", "<xsl:sort/>"), "xs:a");
    // XTTE1020: more than one item in a sort key value.
    assert_eq!(sorted("1, 2", "<xsl:sort select='(., .)'/>"), "XTTE1020");
    assert_eq!(sorted("1, 2", "<xsl:sort select='(., .)' data-type='text'/>"), "XTTE1020");
}

#[test]
fn static_rules() {
    assert_eq!(each("<xsl:sort select='@n'/><xsl:sort select='@s' stable='yes'/>"), "XTSE1017");
    assert_eq!(each("<xsl:sort select='@n'>x</xsl:sort>"), "XTSE1015");
    assert_eq!(each("<xsl:sort select='@n' stable='YES'/>"), "XTSE0020");
    assert_eq!(each("<xsl:sort select='@n' order='up'/>"), "XTSE0020");
    assert_eq!(each("<xsl:sort select='@n' lang=\"'de'\"/>"), "XTSE0020");
    assert_eq!(each("<xsl:sort select='@n' case-order='upper'/>"), "XTSE0020");
    assert_eq!(each("<xsl:sort select='@n' data-type='integer'/>"), "XTSE0020");
    // A data-type in a namespace is implementation-defined: this processor compares as without it.
    assert_eq!(each("<xsl:sort select='@n' data-type='f:other' stable='no'/>"), "adcb");
    // xsl:sort comes before the rest of xsl:for-each's content.
    assert_eq!(each("<xsl:value-of select='@s'/><xsl:sort select='@n'/>"), "XTSE0010");
}

#[test]
fn value_templates_are_evaluated_once_in_the_outer_focus() {
    // Section 13.1: the attribute value templates use the focus of the instruction's select.
    let avt = sheet("<xsl:template match='doc'><xsl:for-each select='e'><xsl:sort select='@n' data-type='{name(..)}' order='{local-name()}'/><xsl:value-of select='@s'/></xsl:for-each></xsl:template><xsl:template match='/'><xsl:apply-templates select='*'/></xsl:template>");
    let renamed = SOURCE.replace("<doc>", "<descending>").replace("</doc>", "</descending>").replace("doc/", "");
    assert_eq!(run_xsl(&avt.replace("match='doc'", "match='descending'").replace("data-type='{name(..)}'", "data-type='number'"), Some(&renamed)), "bcad");
    assert_eq!(run_xsl(&sheet("<xsl:template match='/'><xsl:for-each select='doc/e'><xsl:sort select='@n' order=\"{'down'}\"/></xsl:for-each></xsl:template>"), Some(SOURCE)), "XTDE0030");
    assert_eq!(run_xsl(&sheet("<xsl:template match='/'><xsl:for-each select='doc/e'><xsl:sort select='@n' lang=\"{'x y'}\"/></xsl:for-each></xsl:template>"), Some(SOURCE)), "XTDE0030");
    // Each item's key is evaluated once; the value templates once for the sort.
    let once = sheet("<xsl:function name='f:o'><xsl:message>o</xsl:message><xsl:sequence select=\"'descending'\"/></xsl:function><xsl:template match='/'><xsl:for-each select='doc/e'><xsl:sort order='{f:o()}'><xsl:message>k</xsl:message><xsl:sequence select='@n'/></xsl:sort><xsl:value-of select='@s'/></xsl:for-each></xsl:template>");
    let (out, messages) = run_xsl_messages(&once, Some(SOURCE));
    assert_eq!(out, "bcad");
    assert_eq!(messages.iter().filter(|m| *m == "o").count(), 1);
    assert_eq!(messages.iter().filter(|m| *m == "k").count(), 4);
}

/// A collation that orders strings backwards (to see which collation a sort used).
struct Backwards;

impl Collator for Backwards {
    fn compare(&self, a: &str, b: &str) -> Ordering {
        b.cmp(a)
    }
    fn key(&self, s: &str) -> Vec<u8> {
        s.bytes().map(|b| 255 - b).collect()
    }
    fn find(&self, _: &str, _: &str, _: bool) -> Option<std::ops::Range<usize>> {
        None
    }
}

#[test]
fn collations_lang_and_case_order() {
    let named = |uri: &str| {
        let mut c = Collations::default();
        c.named.insert(uri.to_owned(), Arc::new(Backwards) as Arc<dyn Collator>);
        c
    };
    let words = "'b', 'a', 'c'";
    let run = |sorts: &str, uri: &str| {
        let collations = named(uri);
        run_xsl_dc(&sheet(&format!("<xsl:template name='xsl:initial-template'><xsl:variable name='r' as='item()*'><xsl:perform-sort select=\"{words}\">{sorts}</xsl:perform-sort></xsl:variable><xsl:value-of select='$r'/></xsl:template>")), None, move |dc| dc.collations = Arc::new(collations))
    };
    // A collation attribute names the collation (resolved against the element's base URI); lang and case-order make
    // a UCA URI; without any of the three, the default collation.
    assert_eq!(run("<xsl:sort collation='urn:back'/>", "urn:back"), "c b a");
    assert_eq!(run("<xsl:sort collation='back' xml:base='http://example.com/c/'/>", "http://example.com/c/back"), "c b a");
    assert_eq!(run("<xsl:sort lang='en'/>", "http://www.w3.org/2013/collation/UCA?lang=en"), "c b a");
    assert_eq!(run("<xsl:sort lang='en-GB' case-order='upper-first'/>", "http://www.w3.org/2013/collation/UCA?lang=en-GB;caseFirst=upper"), "c b a");
    assert_eq!(run("<xsl:sort case-order='lower-first'/>", "http://www.w3.org/2013/collation/UCA?caseFirst=lower"), "c b a");
    assert_eq!(run("<xsl:sort lang=''/>", "urn:none"), "a b c");
    // The collation attribute wins over lang and case-order.
    assert_eq!(run("<xsl:sort collation='http://www.w3.org/2005/xpath-functions/collation/codepoint' lang='en'/>", "http://www.w3.org/2013/collation/UCA?lang=en"), "a b c");
    // [xsl:]default-collation (one the compiler knows of: a UCA URI).
    let uca_fr = "http://www.w3.org/2013/collation/UCA?lang=fr";
    assert_eq!(run(&format!("<xsl:sort default-collation='{uca_fr}'/>"), uca_fr), "c b a");
    // XTDE1035: a collation the processor does not know.
    assert_eq!(run("<xsl:sort collation='urn:unknown'/>", "urn:back"), "XTDE1035");
}

#[test]
fn apply_templates_sorts_and_positions() {
    // xsl:sort among xsl:with-param; position() is the place in the sorted sequence.
    let at = sheet("<xsl:template match='/'><xsl:apply-templates select='doc/e'><xsl:with-param name='p' select='0'/><xsl:sort select='@n' data-type='number' order='descending'/><xsl:sort select='@s'/></xsl:apply-templates></xsl:template><xsl:template match='e'><xsl:param name='p'/><xsl:value-of select='position() + $p, @s' separator=''/></xsl:template>");
    assert_eq!(run_xsl(&at, Some(SOURCE)), "1b2c3a4d");
    let unstable = sheet("<xsl:template match='/'><xsl:apply-templates select='doc/e'><xsl:sort select='@n'/><xsl:with-param name='p' select='0'/><xsl:sort select='@s' stable='no'/></xsl:apply-templates></xsl:template>");
    assert_eq!(run_xsl(&unstable, Some(SOURCE)), "XTSE1017");
}

#[test]
fn perform_sort() {
    // Section 13.2: select or the content; xsl:fallback is allowed beside select.
    assert_eq!(sorted("3, 1, 2", "<xsl:sort order='descending'/><xsl:fallback>no</xsl:fallback>"), "3 2 1");
    let content = sheet("<xsl:template name='xsl:initial-template'><xsl:variable name='r' as='item()*'><xsl:perform-sort><xsl:sort select='.'/><xsl:sequence select='3'/><xsl:sequence select='1, 2'/></xsl:perform-sort></xsl:variable><xsl:value-of select='$r'/></xsl:template>");
    assert_eq!(run_xsl(&content, None), "1 2 3");
    let empty = sheet("<xsl:template name='xsl:initial-template'><xsl:value-of select='count(f:s())'/></xsl:template><xsl:function name='f:s'><xsl:perform-sort><xsl:sort/></xsl:perform-sort></xsl:function>");
    assert_eq!(run_xsl(&empty, None), "0");
    assert_eq!(sorted("1", "<xsl:sort/><xsl:sequence select='2'/>"), "XTSE1040");
    assert_eq!(run_xsl(&sheet("<xsl:template name='xsl:initial-template'><xsl:perform-sort select='1'/></xsl:template>"), None), "XTSE0010");
}

#[test]
fn large_sorts_are_n_log_n() {
    // Review Focus 1: 100,000 items by a numeric key, each key evaluated once.
    let n = if cfg!(debug_assertions) { 20_000 } else { 100_000 };
    let body = format!("<xsl:variable name='s' as='xs:integer*'><xsl:perform-sort select='for $i in 1 to {n} return ($i * 7919) mod 100003'><xsl:sort select='.'/></xsl:perform-sort></xsl:variable><xsl:value-of select='count($s), deep-equal($s, sort($s))'/>");
    let started = std::time::Instant::now();
    let out = run_xsl(&sheet(&format!("<xsl:template name='xsl:initial-template'>{body}</xsl:template>")), None);
    assert_eq!(out, format!("{n} true"));
    if !cfg!(debug_assertions) {
        assert!(started.elapsed().as_secs_f64() < 2.0, "{:?}", started.elapsed());
    }
}

#[test]
fn whitespace_after_the_sorts_is_content_where_it_is_preserved() {
    // Section 4.3: whitespace text right before an xsl:sort goes whatever xml:space says; what follows the last
    // xsl:sort is content, kept under xml:space="preserve".
    let made = |content: &str| run_xsl(&sheet(&format!("<xsl:template match='/'><o><xsl:for-each select='doc/e' xml:space='preserve'>{content}</xsl:for-each></o></xsl:template>")), Some(SOURCE));
    assert_eq!(made(" <xsl:sort select='@n'/> <xsl:sort select='@s'/>\t"), "<o>\t\t\t\t</o>");
    assert_eq!(made(" <xsl:sort select='@n'/><!--c--> <xsl:value-of select='@s'/>"), "<o> a d c b</o>");
    assert_eq!(made("<!--c--> <xsl:value-of select='@s'/>"), "<o> b a c d</o>");
    // Without xml:space="preserve" it is stripped.
    assert_eq!(run_xsl(&sheet("<xsl:template match='/'><o><xsl:for-each select='doc/e'> <xsl:sort select='@n'/> </xsl:for-each></o></xsl:template>"), Some(SOURCE)), "<o/>");
}
