//! xsl:analyze-string and xsl:iterate (XSLT 3.0 sections 17, 7.2) - M3c Task 5.

use super::test_helpers::{XSL, run_xsl};

fn sheet(body: &str) -> String {
    format!("<xsl:stylesheet version='3.0' xmlns:xsl='{XSL}' xmlns:f='urn:f' xmlns:xs='http://www.w3.org/2001/XMLSchema' exclude-result-prefixes='f xs'>{body}</xsl:stylesheet>")
}

/// The result of body as the template for the root of source.
fn on(source: &str, body: &str) -> String {
    run_xsl(&sheet(&format!("<xsl:template match='/'>{body}</xsl:template>")), Some(source))
}

fn run(body: &str) -> String {
    on("<r/>", body)
}

/// xsl:analyze-string over select with regex (and flags): [M:...] for each matching substring, [N:...] for each
/// non-matching one.
fn analyzed(select: &str, regex: &str, flags: &str) -> String {
    run(&format!(
        "<xsl:analyze-string select=\"{select}\" regex=\"{regex}\" {flags}><xsl:matching-substring>[M:<xsl:value-of select='.'/>]</xsl:matching-substring><xsl:non-matching-substring>[N:<xsl:value-of select='.'/>]</xsl:non-matching-substring></xsl:analyze-string>"
    ))
}

#[test]
fn matching_and_non_matching_substrings() {
    // Section 17.1: the string is cut into matching and non-matching substrings, each the context item in turn,
    // with its position among them all and their number.
    assert_eq!(analyzed("'a1b22c'", "[0-9]+", ""), "[N:a][M:1][N:b][M:22][N:c]");
    assert_eq!(
        run("<xsl:analyze-string select=\"'a1b22c'\" regex='[0-9]+'><xsl:matching-substring><xsl:value-of select='position(), last()' separator='/'/>;</xsl:matching-substring><xsl:non-matching-substring><xsl:value-of select='position()'/>;</xsl:non-matching-substring></xsl:analyze-string>"),
        "1;2/5;3;4/5;5;"
    );
    // Only one of the two: the other kind of substring gives nothing.
    assert_eq!(run("<xsl:analyze-string select=\"'a1b22c'\" regex='[0-9]+'><xsl:matching-substring>(<xsl:value-of select='.'/>)</xsl:matching-substring></xsl:analyze-string>"), "(1)(22)");
    assert_eq!(run("<xsl:analyze-string select=\"'a1b22c'\" regex='[0-9]+'><xsl:non-matching-substring>(<xsl:value-of select='.'/>)</xsl:non-matching-substring><xsl:fallback/></xsl:analyze-string>"), "(a)(b)(c)");
    // The first alternative that matches is the one taken.
    assert_eq!(analyzed("'jumps'", "jump|jumps", ""), "[M:jump][N:s]");
    // flags is an attribute value template.
    assert_eq!(run("<xsl:variable name='f' select=\"'i'\"/><xsl:analyze-string select=\"'aAb'\" regex='A' flags='{$f}'><xsl:matching-substring>[<xsl:value-of select='.'/>]</xsl:matching-substring></xsl:analyze-string>"), "[a][A]");
    assert_eq!(analyzed("'a.b'", "{'[.]'}", ""), "[N:a][M:.][N:b]");
    // A node's string value; the empty sequence is the zero-length string; another type is a type error.
    assert_eq!(on("<r>x1</r>", "<xsl:analyze-string select='r' regex='[0-9]'><xsl:matching-substring>[<xsl:value-of select='.'/>]</xsl:matching-substring></xsl:analyze-string>"), "[1]");
    assert_eq!(analyzed("()", "a", ""), "");
    assert_eq!(analyzed("()", "x*", ""), "[M:]");
    assert_eq!(analyzed("12", "1", ""), "XPTY0004");
}

#[test]
fn zero_length_matches_advance() {
    // A regular expression that matches the zero-length string still moves on: the character after an empty
    // match joins the non-matching substring (section 17.1).
    assert_eq!(analyzed("'abc'", "x*", ""), "[M:][N:a][M:][N:b][M:][N:c][M:]");
    assert_eq!(analyzed("'abc'", "b*", ""), "[M:][N:a][M:b][M:][N:c][M:]");
    // Section 17.3's example: empty and blank lines dropped.
    assert_eq!(
        run("<xsl:analyze-string select=\"'a&#10;&#10;  &#10;b'\" regex='^[ ]*$' flags='m'><xsl:non-matching-substring>[<xsl:value-of select='.'/>]</xsl:non-matching-substring></xsl:analyze-string>"),
        "[a&#10;][&#10;][&#10;b]".replace("&#10;", "\n")
    );
}

#[test]
fn captured_substrings() {
    // Section 17.2: regex-group(0) is the whole match, n the nth group; a group that did not take part, a number
    // past the groups and a negative one give "".
    let groups = |select: &str, regex: &str, numbers: &str| {
        run(&format!("<xsl:analyze-string select=\"{select}\" regex='{regex}'><xsl:matching-substring><xsl:for-each select='{numbers}'>[<xsl:value-of select='regex-group(.)'/>]</xsl:for-each>;</xsl:matching-substring></xsl:analyze-string>"))
    };
    assert_eq!(groups("'ab-12 cd-3'", "([a-z]+)-([0-9]+)", "0 to 2"), "[ab-12][ab][12];[cd-3][cd][3];");
    assert_eq!(groups("'b'", "(a)|(b)", "1, 2, 3, -1"), "[][b][][];");
    assert_eq!(groups("'x'", "x(y?)", "0, 1"), "[x][];");
    // In a non-matching substring, outside the instruction, and in a stylesheet function there are none; a
    // template called keeps them (section 17.2).
    assert_eq!(
        run("<xsl:analyze-string select=\"'a1'\" regex='([0-9])'><xsl:matching-substring>[<xsl:value-of select='regex-group(1)'/>]</xsl:matching-substring><xsl:non-matching-substring>[<xsl:value-of select='regex-group(0)'/>]</xsl:non-matching-substring></xsl:analyze-string>[<xsl:value-of select='regex-group(0)'/>]"),
        "[][1][]"
    );
    assert_eq!(
        on("<r/>", "<xsl:analyze-string select=\"'a1'\" regex='[0-9]'><xsl:matching-substring>[<xsl:value-of select='f:g()'/>][<xsl:call-template name='t'/>]</xsl:matching-substring></xsl:analyze-string></xsl:template><xsl:function name='f:g'><xsl:sequence select='regex-group(0)'/></xsl:function><xsl:template name='t'><xsl:value-of select='regex-group(0)'/>"),
        "[][1]"
    );
    // A nested xsl:analyze-string has its own, and the outer ones come back after it.
    assert_eq!(
        run("<xsl:analyze-string select=\"'ab'\" regex='(a)(b)'><xsl:matching-substring><xsl:analyze-string select='regex-group(2)' regex='(.)'><xsl:matching-substring>[<xsl:value-of select='regex-group(1)'/>]</xsl:matching-substring></xsl:analyze-string>[<xsl:value-of select='regex-group(1)'/>]</xsl:matching-substring></xsl:analyze-string>"),
        "[b][a]"
    );
}

#[test]
fn analyze_string_errors() {
    // Section 17.1: neither child is XTSE1130; the children's order is fixed; a regular expression or flags that
    // are not F&O's are XTDE1140 and XTDE1145, also when they come from an expression.
    assert_eq!(run("<xsl:analyze-string select=\"'a'\" regex='a'/>"), "XTSE1130");
    assert_eq!(run("<xsl:analyze-string select=\"'a'\" regex='a'><xsl:fallback/></xsl:analyze-string>"), "XTSE1130");
    assert_eq!(run("<xsl:analyze-string select=\"'a'\" regex='a'><xsl:non-matching-substring/><xsl:matching-substring/></xsl:analyze-string>"), "XTSE0010");
    assert_eq!(run("<xsl:analyze-string select=\"'a'\" regex='a'><xsl:matching-substring/><xsl:matching-substring/></xsl:analyze-string>"), "XTSE0010");
    assert_eq!(run("<xsl:analyze-string regex='a'><xsl:matching-substring/></xsl:analyze-string>"), "XTSE0010");
    assert_eq!(run("<xsl:analyze-string select=\"'a'\"><xsl:matching-substring/></xsl:analyze-string>"), "XTSE0010");
    assert_eq!(run("<xsl:matching-substring/>"), "XTSE0010");
    assert_eq!(run("<e><xsl:non-matching-substring/></e>"), "XTSE0010");
    assert_eq!(analyzed("'a'", "(", ""), "XTDE1140");
    assert_eq!(analyzed("'a'", "{'('}", ""), "XTDE1140");
    assert_eq!(analyzed("'a'", "a", "flags='z'"), "XTDE1145");
    assert_eq!(analyzed("'a'", "a", "flags=\"{'z'}\""), "XTDE1145");
}

/// An xsl:iterate over select whose content is body, in the template for the root.
fn iterated(select: &str, body: &str) -> String {
    run(&format!("<xsl:iterate select='{select}'>{body}</xsl:iterate>"))
}

#[test]
fn iteration_parameters() {
    // Section 7.2: the parameters start from their default values and change by xsl:next-iteration; one not
    // named there keeps its value; xsl:on-completion sees the last values.
    assert_eq!(
        iterated("1 to 5", "<xsl:param name='s' select='0'/><xsl:on-completion>=<xsl:value-of select='$s'/></xsl:on-completion><xsl:value-of select='$s + .'/>,<xsl:next-iteration><xsl:with-param name='s' select='$s + .'/></xsl:next-iteration>"),
        "1,3,6,10,15,=15"
    );
    assert_eq!(
        iterated("1 to 3", "<xsl:param name='a' select='0'/><xsl:param name='b' select=\"'b'\"/><xsl:on-completion select='$a, $b'/><xsl:next-iteration><xsl:with-param name='a' select='$a + 1'/></xsl:next-iteration>"),
        "3 b"
    );
    // No xsl:next-iteration: the values stay as they are.
    assert_eq!(iterated("1 to 3", "<xsl:param name='a' select='7'/><xsl:value-of select='$a'/>"), "777");
    // The new values are all computed from the old ones.
    assert_eq!(
        iterated("1 to 3", "<xsl:param name='a' select='1'/><xsl:param name='b' select='2'/><xsl:value-of select='$a, $b' separator=''/>;<xsl:next-iteration><xsl:with-param name='a' select='$b'/><xsl:with-param name='b' select='$a'/></xsl:next-iteration>"),
        "12;21;12;"
    );
    // A parameter's default sees the focus of xsl:iterate and the parameters before it; the body has the focus
    // of each item.
    assert_eq!(on("<r n='4'/>", "<xsl:iterate select=\"'x', 'y'\"><xsl:param name='p' select='string(r/@n)'/><xsl:param name='q' select='$p || $p'/><xsl:value-of select='., position(), last(), $q'/>;</xsl:iterate>"), "x 1 2 44;y 2 2 44;");
    // An empty input: xsl:on-completion with the default values; nothing without it.
    assert_eq!(iterated("()", "<xsl:param name='p' select='5'/><xsl:on-completion select='$p * 2'/><xsl:value-of select='.'/>"), "10");
    assert_eq!(iterated("()", "<xsl:value-of select='.'/>"), "");
    // Parameter values are converted to the declared type (the coercion rules: XTTE0590 when they do not convert).
    assert_eq!(
        iterated("1 to 2", "<xsl:param name='d' as='xs:double' select='0'/><xsl:on-completion select='$d instance of xs:double, $d'/><xsl:next-iteration><xsl:with-param name='d' select='xs:integer(.)'/></xsl:next-iteration>"),
        "true 2"
    );
    assert_eq!(iterated("1 to 2", "<xsl:param name='i' as='xs:integer' select='0'/><xsl:next-iteration><xsl:with-param name='i' select=\"'3'\"/></xsl:next-iteration>"), "XTTE0590");
    assert_eq!(iterated("1 to 2", "<xsl:param name='i' as='xs:integer' select=\"'0'\"/>"), "XTTE0600");
    // xsl:iterate's own variables are not in scope in xsl:on-completion.
    assert_eq!(iterated("1", "<xsl:on-completion select='$v'/><xsl:variable name='v' select='1'/>"), "XPST0008");
}

#[test]
fn break_and_on_completion() {
    // Section 7.2: xsl:break ends the iteration with its select or content; xsl:on-completion is then not
    // evaluated, and no later item is processed.
    assert_eq!(
        iterated("1 to 10", "<xsl:on-completion>done</xsl:on-completion><xsl:value-of select='.'/><xsl:if test='. = 3'><xsl:break select=\"'|stop'\"/></xsl:if>"),
        "123|stop"
    );
    assert_eq!(iterated("1 to 10", "<xsl:choose><xsl:when test='. lt 3'><xsl:value-of select='.'/></xsl:when><xsl:otherwise><xsl:break><b n='{.}'/></xsl:break></xsl:otherwise></xsl:choose>"), "12<b n=\"3\"/>");
    assert_eq!(iterated("1 to 3", "<xsl:value-of select='.'/><xsl:break/>"), "1");
    // xsl:break sees the focus of its item; xsl:on-completion has none.
    assert_eq!(iterated("5 to 9", "<xsl:break select='., position(), last()'/>"), "5 1 5");
    assert_eq!(iterated("1 to 2", "<xsl:on-completion select='.'/>"), "XPDY0002");
    // A nested xsl:iterate: its xsl:break ends it only.
    assert_eq!(
        iterated("1 to 2", "<xsl:iterate select='1 to 5'><xsl:value-of select='.'/><xsl:if test='. = 2'><xsl:break/></xsl:if></xsl:iterate>;"),
        "12;12;"
    );
}

#[test]
fn iterate_errors() {
    // XTSE3120: xsl:break and xsl:next-iteration only in a tail position of xsl:iterate's body - last, or so
    // within xsl:if, xsl:choose's branches, or xsl:try and xsl:catch.
    assert_eq!(iterated("1", "<xsl:break/><xsl:value-of select='1'/>"), "XTSE3120");
    assert_eq!(iterated("1", "<xsl:break/>x"), "XTSE3120");
    assert_eq!(iterated("1", "<xsl:if test='true()'><xsl:break/></xsl:if><xsl:value-of select='1'/>"), "XTSE3120");
    assert_eq!(iterated("1", "<xsl:for-each select='1'><xsl:break/></xsl:for-each>"), "XTSE3120");
    assert_eq!(iterated("1", "<e><xsl:next-iteration/></e>"), "XTSE3120");
    assert_eq!(iterated("1", "<xsl:on-completion><xsl:break/></xsl:on-completion>"), "XTSE3120");
    assert_eq!(iterated("1", "<xsl:variable name='v'><xsl:break/></xsl:variable>"), "XTSE3120");
    // Outside any xsl:iterate the element is out of place (XTSE0010, as xslt30-test iterate-006 has it).
    assert_eq!(run("<xsl:break/>"), "XTSE0010");
    assert_eq!(run("<xsl:next-iteration/>"), "XTSE0010");
    assert_eq!(run("<xsl:iterate select='1'/><xsl:call-template name='t'/></xsl:template><xsl:template name='t'><xsl:next-iteration/>"), "XTSE0010");
    assert_eq!(iterated("1", "<xsl:break/><xsl:fallback/>"), "");
    assert_eq!(iterated("1", "<xsl:choose><xsl:when test='false()'><xsl:break/></xsl:when><xsl:otherwise><xsl:next-iteration/></xsl:otherwise></xsl:choose>"), "");
    // XTSE3125: select and content both, on xsl:break or xsl:on-completion.
    assert_eq!(iterated("1", "<xsl:break select='1'>x</xsl:break>"), "XTSE3125");
    assert_eq!(iterated("1", "<xsl:on-completion select='1'><e/></xsl:on-completion>"), "XTSE3125");
    // XTSE3130: xsl:with-param names a parameter the xsl:iterate does not have.
    assert_eq!(iterated("1", "<xsl:param name='a' select='1'/><xsl:next-iteration><xsl:with-param name='b' select='1'/></xsl:next-iteration>"), "XTSE3130");
    assert_eq!(iterated("1", "<xsl:param name='a' select='1'/><xsl:next-iteration><xsl:with-param name='a' select='1'/><xsl:with-param name='a' select='2'/></xsl:next-iteration>"), "XTSE0670");
    // XTSE3520: a parameter that would be mandatory; required and tunnel are always no here.
    assert_eq!(iterated("1", "<xsl:param name='a' as='xs:integer'/>"), "XTSE3520");
    assert_eq!(iterated("1", "<xsl:param name='a' as='xs:integer*'/><xsl:value-of select='count($a)'/>"), "0");
    assert_eq!(iterated("1", "<xsl:param name='a' required='yes'/>"), "XTSE0020");
    assert_eq!(iterated("1", "<xsl:param name='a' select='1' tunnel='yes'/>"), "XTSE0020");
    assert_eq!(iterated("1", "<xsl:param name='a' select='1'/><xsl:next-iteration><xsl:with-param name='a' select='1' tunnel='yes'/></xsl:next-iteration>"), "XTSE0020");
    // The content's order: xsl:param, xsl:on-completion, then the sequence constructor; select is required.
    assert_eq!(iterated("1", "<xsl:on-completion/><xsl:param name='a' select='1'/>"), "XTSE0010");
    assert_eq!(iterated("1", "<xsl:on-completion/><xsl:on-completion/>"), "XTSE0010");
    assert_eq!(iterated("1", "<xsl:value-of select='1'/><xsl:on-completion/>"), "XTSE0010");
    // xsl:on-completion elsewhere is XTSE0010 before any other error in the body (iterate-023).
    assert_eq!(iterated("1", "<xsl:param name='c' select='0'/><xsl:next-iteration/><xsl:if test='true()'><xsl:on-completion/></xsl:if>"), "XTSE0010");
    assert_eq!(run("<e><xsl:on-completion/></e>"), "XTSE0010");
    assert_eq!(run("<xsl:iterate><xsl:value-of select='1'/></xsl:iterate>"), "XTSE0010");
}

#[test]
fn long_iterations_do_not_recurse() {
    // Review Focus 5: a million items through xsl:next-iteration in a loop, not a recursion; xsl:break stops
    // early; an empty-matching regular expression over a long string moves on in linear time.
    let n: u64 = if cfg!(debug_assertions) { 100_000 } else { 1_000_000 };
    let started = std::time::Instant::now();
    assert_eq!(
        iterated(&format!("1 to {n}"), "<xsl:param name='s' select='0'/><xsl:on-completion select='$s'/><xsl:next-iteration><xsl:with-param name='s' select='$s + .'/></xsl:next-iteration>"),
        (n * (n + 1) / 2).to_string()
    );
    assert_eq!(iterated(&format!("1 to {n}"), "<xsl:value-of select='.'/><xsl:if test='. = 2'><xsl:break/></xsl:if>"), "12");
    let chars = if cfg!(debug_assertions) { 20_000 } else { 200_000 };
    assert_eq!(
        run(&format!("<xsl:variable name='parts' as='xs:string*'><xsl:analyze-string select=\"string-join((1 to {chars}) ! 'a')\" regex='x*'><xsl:matching-substring><xsl:sequence select=\"'m'\"/></xsl:matching-substring><xsl:non-matching-substring><xsl:sequence select='.'/></xsl:non-matching-substring></xsl:analyze-string></xsl:variable><xsl:value-of select='count($parts)'/>")),
        (2 * chars + 1).to_string()
    );
    // Linear, it takes a second or two (more on a busy machine); quadratic, hours.
    if !cfg!(debug_assertions) {
        assert!(started.elapsed().as_secs_f64() < 30.0, "{:?}", started.elapsed());
    }
}
