//! Grouping and merging (XSLT 3.0 sections 14, 15) - M3c Task 2. The expectations are the specification's and
//! xslt30-test's (for-each-group, merge).

use std::sync::Arc;

use super::test_helpers::{XSL, run_xsl, run_xsl_dc};

fn sheet(body: &str) -> String {
    format!("<xsl:stylesheet version='3.0' xmlns:xsl='{XSL}' xmlns:f='urn:f' xmlns:xs='http://www.w3.org/2001/XMLSchema' exclude-result-prefixes='f xs'>{body}</xsl:stylesheet>")
}

/// body run as xsl:initial-template, with source (if any) as the global context item.
fn run(body: &str, source: Option<&str>) -> String {
    run_xsl(&sheet(&format!("<xsl:template name='xsl:initial-template'>{body}</xsl:template>")), source)
}

/// Each group xsl:for-each-group makes of select: its grouping key (the parts joined by +), '=', its items joined by
/// commas, then ';'.
fn groups(select: &str, attributes: &str) -> String {
    run(&format!("<xsl:for-each-group select=\"{select}\" {attributes}><xsl:value-of select=\"string-join(current-grouping-key() ! string(), '+'), '=', string-join(current-group() ! string(), ',')\" separator=''/>;</xsl:for-each-group>"), None)
}

/// Each group's items joined by commas, then ';' (no grouping key asked for).
fn members(select: &str, attributes: &str, source: Option<&str>) -> String {
    run(&format!("<xsl:for-each-group select=\"{select}\" {attributes}><xsl:value-of select='current-group()' separator=','/>;</xsl:for-each-group>"), source)
}

#[test]
fn group_by_keys_and_order() {
    // Section 14.1: the groups in the order of first appearance; numbers equal under eq share one (3 and 3e0, 2.0
    // and 2); NaN is one group; the key is the initial item's.
    assert_eq!(groups("3, 1, 2.0, 3e0, xs:double('NaN'), 1, xs:float('NaN'), 2", "group-by='.'"), "3=3,3;1=1,1;2=2,2;NaN=NaN,NaN;");
    // An item with several keys joins several groups, once each; one with none joins none.
    let titles = "<doc><t n='A'><ix>x</ix><ix>y</ix></t><t n='B'><ix>y</ix></t><t n='C'><ix>x</ix><ix>x</ix></t><t n='D'/></doc>";
    assert_eq!(
        run("<xsl:for-each-group select='doc/t' group-by='ix'><xsl:value-of select=\"current-grouping-key(), '=', string-join(current-group()/@n, ',')\" separator=''/>;</xsl:for-each-group>", Some(titles)),
        "x=A,C;y=A,B;"
    );
    // xs:untypedAtomic keys are cast to xs:string; a string and a number are not equal (deep-equal).
    assert_eq!(groups("xs:untypedAtomic('1'), 1, '1'", "group-by='.'"), "1=1,1;1=1;");
    // position() and last() count the groups.
    assert_eq!(run("<xsl:for-each-group select='1 to 5' group-by='. mod 2'><xsl:value-of select='position(), last()'/>;</xsl:for-each-group>", None), "1 2;2 2;");
    // The focus of group-by: each item, its position in the population, the population's size.
    assert_eq!(groups("'a', 'b', 'c'", "group-by='position() * 10 + last()'"), "13=a;23=b;33=c;");
    // composite="yes": one key, the whole sequence; without it the same expression gives two keys.
    assert_eq!(groups("'a1', 'b1', 'a2', 'a1'", "group-by=\"substring(., 1, 1), substring(., 2)\" composite='yes'"), "a+1=a1,a1;b+1=b1;a+2=a2;");
    assert_eq!(groups("'a1', 'b1'", "group-by=\"substring(., 1, 1), substring(., 2)\""), "a=a1;1=a1,b1;b=b1;");
    // A collation: given, given by a value template (evaluated in the outer focus), or the default one in scope.
    let html = "http://www.w3.org/2005/xpath-functions/collation/html-ascii-case-insensitive";
    assert_eq!(groups("'a', 'B', 'A', 'b'", &format!("group-by='.' collation='{html}'")), "a=a,A;B=B,b;");
    assert_eq!(groups("'a', 'A'", "group-by='.' collation=\"{concat('http://www.w3.org/2005/xpath-functions/collation/', 'html-ascii-case-insensitive')}\""), "a=a,A;");
    assert_eq!(groups("'a', 'A'", &format!("group-by='.' default-collation='{html}'")), "a=a,A;");
    assert_eq!(groups("'a', 'A'", "group-by='.'"), "a=a;A=A;");
}

#[test]
fn group_adjacent() {
    // Section 14.1: a new group where an item's key differs from the one before it.
    assert_eq!(groups("1, 1, 2, 2, 1, 3", "group-adjacent='.'"), "1=1,1;2=2,2;1=1;3=3;");
    // XTTE1100: a key that is empty or more than one item, unless composite.
    assert_eq!(groups("1, 2", "group-adjacent='()'"), "XTTE1100");
    assert_eq!(groups("1, 2", "group-adjacent='., .'"), "XTTE1100");
    assert_eq!(groups("'a1', 'a2', 'b1'", "group-adjacent=\"substring(., 1, 1), 'x'\" composite='yes'"), "a+x=a1,a2;b+x=b1;");
    assert_eq!(groups("1, 2, 3", "group-adjacent='()' composite='yes'"), "=1,2,3;");
    // The example of section 14.4 (alternating sequences of elements).
    let p = "<p>Do <em>not</em>:<ul><li>talk</li></ul> while you are in the cinema.</p>";
    let body = "<xsl:for-each-group select='p/node()' group-adjacent='self::ul or self::ol'><xsl:choose><xsl:when test='current-grouping-key()'><xsl:copy-of select='current-group()'/></xsl:when><xsl:otherwise><p><xsl:copy-of select='current-group()'/></p></xsl:otherwise></xsl:choose></xsl:for-each-group>";
    assert_eq!(run(body, Some(p)), "<p>Do <em>not</em>:</p><ul><li>talk</li></ul><p> while you are in the cinema.</p>");
}

#[test]
fn group_starting_and_ending_with() {
    // Section 14.1: a new group at each item that matches (and at the first item, whatever it is).
    let body = "<body><p>0</p><h2>A</h2><p>1</p><p>2</p><h2>B</h2><p>3</p></body>";
    assert_eq!(members("body/*", "group-starting-with='h2'", Some(body)), "0;A,1,2;B,3;");
    // ... after each item that matches.
    let pages = "<body><page c='y'>1</page><page c='y'>2</page><page>3</page><page c='y'>4</page><page>5</page></body>";
    assert_eq!(members("body/*", "group-ending-with=\"page[not(@c = 'y')]\"", Some(pages)), "1,2,3;4,5;");
    // Atomic values: a path pattern matches none of them (for-each-group-046a), a predicate pattern does.
    assert_eq!(members("1, 2, 3, 4, 2, 1", "group-starting-with='/'", None), "1,2,3,4,2,1;");
    assert_eq!(members("1, 2, 1, 3", "group-starting-with='.[. = 1]'", None), "1,2;1,3;");
    assert_eq!(members("1, 2, 1, 3", "group-ending-with='.[. = 1]'", None), "1;2,1;3;");
    // No current grouping key (XTDE1071); the current group is there.
    assert_eq!(run("<xsl:for-each-group select='1, 2' group-starting-with='.[. = 1]'><xsl:sequence select='current-grouping-key()'/></xsl:for-each-group>", None), "XTDE1071");
    // A pattern that sees a local variable: each evaluation sees its value of the time.
    let v = "<xsl:variable name='v' select='2'/><xsl:for-each-group select='1, 2, 3, 2' group-starting-with='.[. = $v]'><xsl:value-of select='current-group()' separator=','/>;</xsl:for-each-group>";
    assert_eq!(run(v, None), "1;2,3;2;");
    let doc = "<doc><e n='1'/><e n='2'/><e n='1'/><e n='3'/></doc>";
    let each = "<xsl:variable name='d' select='.'/><xsl:for-each select='1, 2'><xsl:variable name='m' select='$d//e[@n = current()]'/><xsl:for-each-group select='$d//e' group-starting-with='$m'><xsl:value-of select='current-group()/@n' separator=''/>;</xsl:for-each-group>|</xsl:for-each>";
    assert_eq!(run(each, Some(doc)), "12;13;|1;213;|");
}

#[test]
fn group_static_errors() {
    // Section 14.1: exactly one of the four attributes (XTSE1080); collation and composite only with group-by or
    // group-adjacent (XTSE1090).
    assert_eq!(run("<xsl:for-each-group select='1'/>", None), "XTSE1080");
    assert_eq!(run("<xsl:for-each-group select='1' group-by='.' group-adjacent='.'/>", None), "XTSE1080");
    assert_eq!(run("<xsl:for-each-group select='1' group-starting-with='x' collation='http://www.w3.org/2005/xpath-functions/collation/codepoint'/>", None), "XTSE1090");
    assert_eq!(run("<xsl:for-each-group select='1' group-ending-with='x' composite='yes'/>", None), "XTSE1090");
    assert_eq!(run("<xsl:for-each-group group-by='.'/>", None), "XTSE0010");
    assert_eq!(run("<xsl:for-each-group select='1' group-by='.' composite='maybe'/>", None), "XTSE0020");
    // current-group() in a pattern (XTSE1060); a collation this processor does not know (XTDE1110).
    assert_eq!(run("<xsl:for-each-group select='1' group-starting-with='.[current-group()]'/>", None), "XTSE1060");
    assert_eq!(groups("'a'", "group-by='.' collation='urn:none'"), "XTDE1110");
}

#[test]
fn current_group_scope() {
    // Sections 14.2 and 14.2.2: a called template or a template rule sees neither the current group nor the grouping
    // key (the W3C tests si-fork-113 to 115), though what passes it a value still sees them.
    let named = "<xsl:template name='n'><xsl:param name='p'/><xsl:value-of select='$p'/><xsl:value-of select='count(current-group())'/></xsl:template>";
    let call = format!("{named}<xsl:template name='xsl:initial-template'><xsl:for-each-group select='1 to 5' group-by='. mod 2'><xsl:call-template name='n'><xsl:with-param name='p' select='count(current-group())'/></xsl:call-template>;</xsl:for-each-group></xsl:template>");
    assert_eq!(run_xsl(&sheet(&call), None), "XTDE1061");
    let passed = "<xsl:template name='n'><xsl:param name='p'/><xsl:value-of select='$p'/></xsl:template><xsl:template name='xsl:initial-template'><xsl:for-each-group select='1 to 5' group-by='. mod 2'><xsl:call-template name='n'><xsl:with-param name='p' select='count(current-group())'/></xsl:call-template>;</xsl:for-each-group></xsl:template>";
    assert_eq!(run_xsl(&sheet(passed), None), "3;2;");
    let rule = "<xsl:template match='.[. instance of xs:integer]'><xsl:value-of select='current-grouping-key()'/></xsl:template><xsl:template name='xsl:initial-template'><xsl:for-each-group select='1 to 5' group-by='. mod 2'><xsl:apply-templates select='current-group()[1]'/>;</xsl:for-each-group></xsl:template>";
    assert_eq!(run_xsl(&sheet(rule), None), "XTDE1071");
    // A stylesheet function sees neither (XTDE1061, XTDE1071), nor does a dynamic call of current-group#0.
    let function = |f: &str| run_xsl(&sheet(&format!("<xsl:function name='f:f'><xsl:sequence select='{f}'/></xsl:function><xsl:template name='xsl:initial-template'><xsl:for-each-group select='1 to 5' group-by='. mod 2'><xsl:value-of select='f:f()'/></xsl:for-each-group></xsl:template>")), None);
    assert_eq!(function("count(current-group())"), "XTDE1061");
    assert_eq!(function("current-grouping-key()"), "XTDE1071");
    assert_eq!(run("<xsl:variable name='g' select='current-group#0'/><xsl:for-each-group select='1 to 5' group-by='. mod 2'><xsl:value-of select='$g()'/></xsl:for-each-group>", None), "XTDE1061");
    // After the instruction there is none again.
    assert_eq!(run("<xsl:for-each-group select='1' group-by='.'/><xsl:sequence select='current-group()'/>", None), "XTDE1061");
    // A global variable is evaluated without one, though first used in a group.
    let global = "<xsl:variable name='g' select='count(current-group())'/><xsl:template name='xsl:initial-template'><xsl:for-each-group select='1' group-by='.'><xsl:value-of select='$g'/></xsl:for-each-group></xsl:template>";
    assert_eq!(run_xsl(&sheet(global), None), "XTDE1061");
    // Nested groups: the inner one while it runs, then the outer one again.
    let nested = "<xsl:for-each-group select='1 to 4' group-by='. mod 2'><xsl:for-each-group select='current-group()' group-by='. lt 3'><xsl:value-of select='current-group()' separator=','/>/</xsl:for-each-group><xsl:value-of select='current-group()' separator=','/>;</xsl:for-each-group>";
    assert_eq!(run(nested, None), "1/3/1,3;2/4/2,4;");
    // xsl:for-each inside a group keeps it, in its xsl:sort too.
    assert_eq!(run("<xsl:for-each-group select='1 to 4' group-by='. mod 2'><xsl:for-each select='1, 2'><xsl:sort select='count(current-group())'/><xsl:value-of select='count(current-group())'/></xsl:for-each>;</xsl:for-each-group>", None), "22;22;");
    // Section 6.8: no current template rule inside.
    let next = "<xsl:template match='/'><xsl:for-each-group select='1' group-by='.'><xsl:next-match/></xsl:for-each-group></xsl:template>";
    assert_eq!(run_xsl(&sheet(next), Some("<a/>")), "XTDE0560");
}

#[test]
fn sorting_groups() {
    // Section 14.3: xsl:sort orders the groups; its key sees the group's initial item at its position among the
    // initial items, the number of groups, current-group() and current-grouping-key(); position() in the body counts
    // the groups in the order of processing.
    let sorted = |sorts: &str| run(&format!("<xsl:for-each-group select=\"'a', 'bb', 'a', 'cc', 'cc', 'cc'\" group-by='.'>{sorts}<xsl:value-of select='position(), current-grouping-key()' separator=''/>;</xsl:for-each-group>"), None);
    assert_eq!(sorted("<xsl:sort select='count(current-group())' order='descending'/>"), "1cc;2a;3bb;");
    assert_eq!(sorted("<xsl:sort select='current-grouping-key()' order='descending'/>"), "1cc;2bb;3a;");
    assert_eq!(sorted("<xsl:sort select='position()' order='descending'/>"), "1cc;2bb;3a;");
    assert_eq!(sorted("<xsl:sort select='last() - position()'/>"), "1cc;2bb;3a;");
    assert_eq!(sorted("<xsl:sort select='string-length(.)'/><xsl:sort select='.' order='descending'/>"), "1a;2cc;3bb;");
}

/// xsl:merge of sources with action.
fn merge(sources: &str, action: &str) -> String {
    run(&format!("<xsl:merge>{sources}<xsl:merge-action>{action}</xsl:merge-action></xsl:merge>"), None)
}

const KEY: &str = "<xsl:merge-key select='.'/>";

#[test]
fn merging() {
    // Section 15: a group for each distinct key, in the order of the keys; the context item is the group's first
    // item, position() and last() count the groups.
    let a = format!("<xsl:merge-source name='a' select='1, 3, 5, 5'>{KEY}</xsl:merge-source>");
    let b = format!("<xsl:merge-source name='b' select='2, 3, 6'>{KEY}</xsl:merge-source>");
    let action = "<xsl:value-of select=\"current-merge-key(), count(current-merge-group('a')), count(current-merge-group('b')), position(), last(), .\"/>;";
    assert_eq!(merge(&format!("{a}{b}"), action), "1 1 0 1 5 1;2 0 1 2 5 2;3 1 1 3 5 3;5 2 0 4 5 5;6 0 1 5 5 6;");
    // Section 15.6.1: current-merge-group() - by source in stylesheet order, then by input sequence, then in order.
    let a = "<xsl:merge-source select=\"'a1', 'a3'\"><xsl:merge-key select='substring(., 2)'/></xsl:merge-source>";
    let b = "<xsl:merge-source select=\"'b1', 'b2', 'b3', 'b3x'\"><xsl:merge-key select='substring(., 2, 1)'/></xsl:merge-source>";
    assert_eq!(merge(&format!("{b}{a}"), "<xsl:value-of select='current-merge-group()' separator=','/>;"), "b1,a1;b2;b3,b3x,a3;");
    // for-each-item: an input sequence for each anchor item (the focus of select: the anchor, its position, their
    // number), in the order of the anchors.
    let anchors = "<xsl:merge-source for-each-item=\"'p', 'q'\" select=\"(1, 2) ! (string(.) || current())\"><xsl:merge-key select='substring(., 1, 1)'/></xsl:merge-source>";
    assert_eq!(merge(anchors, "<xsl:value-of select='current-merge-group()' separator=','/>;"), "1p,1q;2p,2q;");
    let focus = format!("<xsl:merge-source for-each-item=\"'p', 'q', 'r'\" select='position() * 10 + last()'>{KEY}</xsl:merge-source>");
    assert_eq!(merge(&focus, "<xsl:value-of select='.'/>;"), "13;23;33;");
    // A merge key is evaluated with a singleton focus (position() and last() are 1).
    assert_eq!(merge("<xsl:merge-source select='1, 2'><xsl:merge-key select='position() * 10 + last() + .'/></xsl:merge-source>", "<xsl:value-of select='current-merge-key()'/>;"), "12;13;");
    // sort-before-merge; descending keys.
    assert_eq!(merge(&format!("<xsl:merge-source select='3, 1, 2' sort-before-merge='yes'>{KEY}</xsl:merge-source>"), "<xsl:value-of select='.'/>;"), "1;2;3;");
    assert_eq!(merge("<xsl:merge-source select='3, 2, 2, 1'><xsl:merge-key select='.' order='descending'/></xsl:merge-source>", "<xsl:value-of select='., count(current-merge-group())'/>;"), "3 1;2 2;1 1;");
    // No input sequence: nothing.
    assert_eq!(merge(&format!("<xsl:merge-source for-each-item='()' select='1'>{KEY}</xsl:merge-source>"), "<xsl:value-of select='.'/>"), "");
}

#[test]
fn merge_errors() {
    // XTDE2220: an input sequence out of order.
    assert_eq!(merge(&format!("<xsl:merge-source select='3, 1, 2'>{KEY}</xsl:merge-source>"), "<xsl:value-of select='.'/>"), "XTDE2220");
    // XTDE3490: a name no xsl:merge-source of the merge has.
    assert_eq!(merge(&format!("<xsl:merge-source name='a' select='1'>{KEY}</xsl:merge-source>"), "<xsl:sequence select=\"current-merge-group('b')\"/>"), "XTDE3490");
    // XTTE2230: keys that do not compare.
    assert_eq!(merge(&format!("<xsl:merge-source select='1, 2'>{KEY}</xsl:merge-source><xsl:merge-source select=\"'a'\">{KEY}</xsl:merge-source>"), "<xsl:value-of select='.'/>"), "XTTE2230");
    // XTDE2210: corresponding keys with an attribute on one and not the other.
    assert_eq!(merge("<xsl:merge-source select='1'><xsl:merge-key select='.' order='ascending'/></xsl:merge-source><xsl:merge-source select='2'><xsl:merge-key select='.'/></xsl:merge-source>", "<xsl:value-of select='.'/>"), "XTDE2210");
    // Static errors: the number of keys (XTSE2200), two sources of one name (XTSE3190), select and content
    // (XTSE3200), the content of xsl:merge and xsl:merge-source (XTSE0010), for-each-item with for-each-source
    // (XTSE3195), a name that is no NCName (XTSE0020).
    assert_eq!(merge(&format!("<xsl:merge-source select='1'>{KEY}</xsl:merge-source><xsl:merge-source select='1'>{KEY}{KEY}</xsl:merge-source>"), ""), "XTSE2200");
    assert_eq!(merge(&format!("<xsl:merge-source name='a' select='1'>{KEY}</xsl:merge-source><xsl:merge-source name='a' select='1'>{KEY}</xsl:merge-source>"), ""), "XTSE3190");
    assert_eq!(merge("<xsl:merge-source select='1'><xsl:merge-key select='.'>x</xsl:merge-key></xsl:merge-source>", ""), "XTSE3200");
    assert_eq!(run(&format!("<xsl:merge><xsl:merge-source select='1'>{KEY}</xsl:merge-source></xsl:merge>"), None), "XTSE0010");
    assert_eq!(run("<xsl:merge><xsl:merge-action/></xsl:merge>", None), "XTSE0010");
    assert_eq!(merge("<xsl:merge-source select='1'/>", ""), "XTSE0010");
    assert_eq!(merge(&format!("<xsl:merge-source for-each-item='1' for-each-source=\"'a.xml'\" select='.'>{KEY}</xsl:merge-source>"), ""), "XTSE3195");
    // streamable="yes" beside for-each-item is the same error; streamable="no" is allowed (merge-073, si-merge-004ns).
    assert_eq!(merge(&format!("<xsl:merge-source for-each-item='1' streamable='yes' select='.'>{KEY}</xsl:merge-source>"), ""), "XTSE3195");
    assert_eq!(merge(&format!("<xsl:merge-source for-each-item='3, 4' streamable='no' select='.'>{KEY}</xsl:merge-source>"), "<xsl:value-of select='current-merge-key()'/>"), "34");
    assert_eq!(merge(&format!("<xsl:merge-source name='a b' select='1'>{KEY}</xsl:merge-source>"), ""), "XTSE0020");
    // for-each-source gives strings (XPTY0004 for integers).
    assert_eq!(merge(&format!("<xsl:merge-source for-each-source='1 to 2' select='.'>{KEY}</xsl:merge-source>"), ""), "XPTY0004");
    // Section 15.6: every invocation construct clears the current merge group and key (merge-087, merge-100).
    let called = format!("<xsl:template name='n'><xsl:sequence select='current-merge-group()'/></xsl:template><xsl:template name='xsl:initial-template'><xsl:merge><xsl:merge-source select='1'>{KEY}</xsl:merge-source><xsl:merge-action><xsl:call-template name='n'/></xsl:merge-action></xsl:merge></xsl:template>");
    assert_eq!(run_xsl(&sheet(&called), None), "XTDE3480");
    let function = format!("<xsl:function name='f:k'><xsl:sequence select='current-merge-key()'/></xsl:function><xsl:template name='xsl:initial-template'><xsl:merge><xsl:merge-source select='1'>{KEY}</xsl:merge-source><xsl:merge-action><xsl:sequence select='f:k()'/></xsl:merge-action></xsl:merge></xsl:template>");
    assert_eq!(run_xsl(&sheet(&function), None), "XTDE3510");
}

#[test]
fn merging_documents() {
    // for-each-source: each URI's document is an anchor item.
    let documents = [("http://example.com/1.xml", "<log><e t='1'/><e t='4'/></log>"), ("http://example.com/2.xml", "<log><e t='2'/><e t='3'/></log>")];
    let body = "<xsl:merge><xsl:merge-source for-each-source=\"'http://example.com/1.xml', 'http://example.com/2.xml'\" select='log/e'><xsl:merge-key select='xs:integer(@t)'/></xsl:merge-source><xsl:merge-action><xsl:value-of select='@t, base-uri(.)'/>;</xsl:merge-action></xsl:merge>";
    let out = run_xsl_dc(&sheet(&format!("<xsl:template name='xsl:initial-template'>{body}</xsl:template>")), None, move |dc| {
        let mut resources = crate::xpath::resources::Resources::none();
        for (uri, text) in documents {
            let options = crate::xml::ParseOptions { base_uri: uri.to_owned(), ..crate::xml::ParseOptions::default() };
            resources.documents.insert(uri.to_owned(), crate::tree::parse_document(text.as_bytes(), &options).expect("the document parses"));
        }
        dc.resources = Arc::new(resources);
    });
    assert_eq!(out, "1 http://example.com/1.xml;2 http://example.com/2.xml;3 http://example.com/2.xml;4 http://example.com/1.xml;");
}

#[test]
fn large_groups_are_linear() {
    // Review Focus 1: 100,000 items into 1,000 groups by a numeric key, the groups sorted by their key.
    let n = if cfg!(debug_assertions) { 20_000 } else { 100_000 };
    let body = format!(
        "<xsl:variable name='r' as='xs:integer*'><xsl:for-each-group select='1 to {n}' group-by='. mod 1000'><xsl:sort select='current-grouping-key()' order='descending'/><xsl:sequence select='current-grouping-key(), count(current-group())'/></xsl:for-each-group></xsl:variable><xsl:value-of select='count($r) div 2, $r[1], $r[2], sum($r[position() mod 2 = 0])'/>"
    );
    let started = std::time::Instant::now();
    assert_eq!(run(&body, None), format!("1000 999 {} {n}", n / 1000));
    if !cfg!(debug_assertions) {
        assert!(started.elapsed().as_secs_f64() < 2.0, "{:?}", started.elapsed());
    }
}
