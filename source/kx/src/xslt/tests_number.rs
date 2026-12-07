//! xsl:number and xsl:decimal-format (XSLT 3.0 sections 12, 5.4) - M3c Task 4.

use super::test_helpers::{XSL, run_modules, run_xsl};

fn sheet(body: &str) -> String {
    format!("<xsl:stylesheet version='3.0' xmlns:xsl='{XSL}' xmlns:f='urn:f' xmlns:xs='http://www.w3.org/2001/XMLSchema' exclude-result-prefixes='f xs'>{body}</xsl:stylesheet>")
}

/// Two chapters: the first with a t, then two sections of t, p, t and t, x, t; the second with a t and a section of
/// one t.
const DOC: &str = "<doc><ch><t/><s><t/><p/><t/></s><s><t/><x/><t/></s></ch><ch><t/><s><t/></s></ch></doc>";

/// For each node select gives (from DOC), its xsl:number with attributes, then a comma.
fn numbered(select: &str, attributes: &str) -> String {
    run_xsl(&sheet(&format!("<xsl:template match='/'><xsl:for-each select=\"{select}\"><xsl:number {attributes}/>,</xsl:for-each></xsl:template>")), Some(DOC))
}

/// The xsl:number with attributes (value among them), once.
fn valued(attributes: &str) -> String {
    run_xsl(&sheet(&format!("<xsl:template match='/'><xsl:number {attributes}/></xsl:template>")), Some(DOC))
}

#[test]
fn numbering_by_position() {
    // Section 12.3: level="single" (the default) counts the preceding siblings of the same kind and name.
    assert_eq!(numbered("//s/t", ""), "1,2,1,2,1,");
    assert_eq!(numbered("//t", ""), "1,1,2,1,2,1,1,");
    // level="any": the nodes before in document order; from: since the last node it matches.
    assert_eq!(numbered("//t", "level='any'"), "1,2,3,4,5,6,7,");
    assert_eq!(numbered("//t", "level='any' from='ch'"), "1,2,3,4,5,1,2,");
    // level="multiple": each ancestor-or-self the count pattern matches; separators from the format.
    assert_eq!(numbered("//s/t", "level='multiple' count='ch|s|t' format='1.1'"), "1.2.1,1.2.2,1.3.1,1.3.2,2.2.1,");
    // count and from with level="single": the innermost ancestor-or-self counted, if it is within the from node.
    assert_eq!(numbered("//t", "count='s' from='ch'"), ",1,1,2,2,,1,");
    // select: the node to number.
    assert_eq!(numbered("//s", "select='t[last()]' level='any'"), "3,5,7,");
    // Attributes are numbered too, with no siblings: 1.
    assert_eq!(run_xsl(&sheet("<xsl:template match='/'><xsl:for-each select='//@n'><xsl:number/>,<xsl:number level='any' count='@n|e'/>;</xsl:for-each></xsl:template>"), Some("<r><e n='1'/><e n='2'/></r>")), "1,2;1,3;");
}

#[test]
fn numbering_values() {
    // Section 12.2: each value as xs:integer(round(number($V))); start-at rebases them (section 12.1).
    assert_eq!(valued("value='3'"), "3");
    assert_eq!(valued("value=\"1, 2.5, '7', 0\" format='1.1'"), "1.3.7.0");
    assert_eq!(valued("value='1, 1, 1, 1' start-at='3 0 0' format='1.1'"), "3.0.0.0");
    assert_eq!(valued("value='1, 2' start-at='-1' format='1.1'"), "-1.0");
    assert_eq!(valued("value='()' format='(1)'"), "()");
    assert_eq!(valued("value='-0.4'"), "0");
}

#[test]
fn format_tokens() {
    // Section 12.4: alphanumeric format tokens, the others prefix, separators and suffix.
    assert_eq!(valued("value='1, 2, 27' format='a'"), "a.b.aa");
    assert_eq!(valued("value='28' format='A'"), "AB");
    assert_eq!(valued("value='1999, 4' format='i I'"), "mcmxcix IV");
    assert_eq!(valued("value='7, 1234' format='01;001'"), "07;1234");
    assert_eq!(valued("value='5, 13, 7' format='A-001(i)'"), "E-013(vii)");
    assert_eq!(valued("value='5' format='(1)'"), "(5)");
    assert_eq!(valued("value='3, 4' format='.'"), ".3.4.");
    assert_eq!(valued("value='3' format=''"), "3");
    assert_eq!(valued("value='3, 3' format='W Ww'"), "THREE Three");
    // A token this processor has no sequence for is the token 1.
    assert_eq!(valued("value='5' format='Z'"), "5");
    // A token of one family's decimal digits writes that family's digits (xslt30-test number-0111).
    let arabic = |s: &str| s.chars().map(|c| char::from_u32(c as u32 - 0x30 + 0x660).unwrap_or(c)).collect::<String>();
    assert_eq!(valued("value='12' format='&#x660;'"), arabic("12"));
    assert_eq!(valued("value='7' format='&#x660;&#x660;&#x660;'"), arabic("007"));
    // The zeros of the sequences of digits with a full stop and of sans-serif circled digits (number-5027, 5051, 5059).
    let symbols = |codes: &[u32]| codes.iter().map(|&c| char::from_u32(c).unwrap_or('?').to_string()).collect::<Vec<_>>().join(" ");
    assert_eq!(valued("value='0, 1' format='&#x2488; &#x2488;'"), symbols(&[0x1F100, 0x2488]));
    assert_eq!(valued("value='0, 1' format='&#x2780; &#x2780;'"), symbols(&[0x1F10B, 0x2780]));
    assert_eq!(valued("value='0, 1' format='&#x278A; &#x278A;'"), symbols(&[0x1F10C, 0x278A]));
    // Grouping: both attributes, a positive size; the separator any string.
    assert_eq!(valued("value='1234567' grouping-separator=',' grouping-size='3'"), "1,234,567");
    assert_eq!(valued("value='1234567' grouping-separator='--' grouping-size='3'"), "1--234--567");
    assert_eq!(valued("value='1234567' grouping-separator=','"), "1234567");
    assert_eq!(valued("value='1234567' grouping-separator=',' grouping-size='0'"), "1234567");
    // Ordinal numbers; the attribute value templates.
    assert_eq!(valued("value='1, 2, 3, 4, 11, 12, 13, 21' ordinal='yes'"), "1st.2nd.3rd.4th.11th.12th.13th.21st");
    assert_eq!(valued("value='1' format='Ww' ordinal='yes' lang='en'"), "First");
    assert_eq!(valued("value='1' ordinal='no'"), "1");
    // The ordinal attribute's other values are the variation asked of the language's ordinals.
    assert_eq!(valued("value='3' format='w' lang='de' ordinal='-e'"), "dritte");
    assert_eq!(valued("value='10' format='w' lang='de' ordinal='-er'"), "zehnter");
    assert_eq!(valued("value='3' format='w' lang='de' ordinal='yes'"), "dritte");
    assert_eq!(valued("value='3' format='w' lang='de' ordinal=' %spellout-ordinal '"), "dritte");
    assert_eq!(valued("value='3' format='1' lang='de' ordinal='yes'"), "3.");
    assert_eq!(valued("value='1 to 4' format='Ww' lang='it' ordinal='-o'"), "Primo.Secondo.Terzo.Quarto");
    assert_eq!(valued("value='5' format='w' lang='it' ordinal='%spellout-ordinal-feminine'"), "quinta");
    assert_eq!(valued("value='1 to 4' format='Ww' lang='fr'"), "Un.Deux.Trois.Quatre");
    assert_eq!(valued("value='3' format='w' lang='de'"), "drei");
    assert_eq!(valued("value='12' format=\"{'0' || '1'}\" letter-value='traditional'"), "12");
}

#[test]
fn number_errors() {
    // XTSE0975: value with select, level, count or from.
    assert_eq!(valued("value='1' level='any'"), "XTSE0975");
    assert_eq!(valued("value='1' count='t'"), "XTSE0975");
    // XTSE0020: a fixed value an attribute does not take; XTDE0030: an attribute value template's.
    assert_eq!(valued("level='deep'"), "XTSE0020");
    assert_eq!(valued("value='1' start-at='1..2'"), "XTSE0020");
    assert_eq!(valued("value='1' lang='#####'"), "XTSE0020");
    assert_eq!(valued("value='1' letter-value='other'"), "XTSE0020");
    assert_eq!(valued("value='1' grouping-separator=',' grouping-size='three'"), "XTSE0020");
    assert_eq!(valued("value='1' start-at=\"{'x'}\""), "XTDE0030");
    // XTDE0980: a value that is no integer of 0 or more.
    assert_eq!(valued("value='-1'"), "XTDE0980");
    assert_eq!(valued("value=\"'fizz'\""), "XTDE0980");
    assert_eq!(valued("value='1e0 div 0'"), "XTDE0980");
    // XTTE1000: select gives no single node; XTTE0990: no value or select, and the context item no node.
    assert_eq!(valued("select='//t'"), "XTTE1000");
    assert_eq!(valued("select='1'"), "XTTE1000");
    assert_eq!(run_xsl(&sheet("<xsl:template match='/'><xsl:for-each select='1 to 2'><xsl:number/></xsl:for-each></xsl:template>"), Some(DOC)), "XTTE0990");
    let function = "<xsl:function name='f:n'><xsl:number/></xsl:function><xsl:template match='/'><xsl:value-of select='f:n()'/></xsl:template>";
    assert_eq!(run_xsl(&sheet(function), Some(DOC)), "XTTE0990");
}

/// format-number's value with declarations (DOC as the source).
fn formatted(declarations: &str, select: &str) -> String {
    run_xsl(&sheet(&format!("{declarations}<xsl:template match='/'><xsl:value-of select=\"{select}\"/></xsl:template>")), Some(DOC))
}

#[test]
fn decimal_formats() {
    // Section 5.4: the unnamed decimal format, and named ones (an EQName), for format-number.
    assert_eq!(formatted("<xsl:decimal-format decimal-separator=',' grouping-separator='.'/>", "format-number(1234.5, '#.##0,00')"), "1.234,50");
    assert_eq!(formatted("<xsl:decimal-format name='f:x' NaN='none' infinity='inf'/>", "format-number(number('a'), '#', 'f:x'), format-number(1e0 div 0, '#', 'Q{urn:f}x')"), "none inf");
    // The declarations of one name make one format, attribute by attribute.
    assert_eq!(formatted("<xsl:decimal-format name='m' percent='p'/><xsl:decimal-format name='m' minus-sign='~'/>", "format-number(-0.5, '#p', 'm')"), "~50p");
    // The same value twice is no conflict.
    assert_eq!(formatted("<xsl:decimal-format NaN='x'/><xsl:decimal-format NaN='x'/>", "format-number(number('a'), '#')"), "x");
    // XTSE1290: two values of one attribute at the same import precedence; XTSE1295: zero-digit no zero; XTSE1300:
    // the picture characters not distinct; XTSE0020: no single character.
    assert_eq!(formatted("<xsl:decimal-format NaN='a'/><xsl:decimal-format NaN='b'/>", "1"), "XTSE1290");
    assert_eq!(formatted("<xsl:decimal-format zero-digit='a'/>", "1"), "XTSE1295");
    assert_eq!(formatted("<xsl:decimal-format zero-digit='1'/>", "1"), "XTSE1295");
    assert_eq!(formatted("<xsl:decimal-format digit='.'/>", "1"), "XTSE1300");
    assert_eq!(formatted("<xsl:decimal-format name='m' percent='p'/><xsl:decimal-format name='m' digit='p'/>", "1"), "XTSE1300");
    assert_eq!(formatted("<xsl:decimal-format decimal-separator='ab'/>", "1"), "XTSE0020");
    // A format another digit family's.
    assert_eq!(formatted("<xsl:decimal-format zero-digit='&#x660;'/>", "string-to-codepoints(format-number(12, '&#x660;&#x660;&#x660;')) ! (. - 1632)"), "0 1 2");
}

#[test]
fn decimal_formats_by_import_precedence() {
    // Section 5.4: of an attribute's values, the one of the highest import precedence; a conflict at a lower
    // precedence than another value of the attribute is no error.
    let imported = format!("<xsl:stylesheet version='3.0' xmlns:xsl='{XSL}'><xsl:decimal-format NaN='low' infinity='a'/><xsl:decimal-format infinity='b'/></xsl:stylesheet>");
    let main = sheet("<xsl:import href='low.xsl'/><xsl:decimal-format infinity='high'/><xsl:template match='/'><xsl:value-of select=\"format-number(number('a'), '#'), format-number(1e0 div 0, '#')\"/></xsl:template>");
    assert_eq!(run_modules(&main, &[("low.xsl", &imported)], Some(DOC), false), "low high");
    let unresolved = sheet("<xsl:import href='low.xsl'/><xsl:template match='/'><xsl:value-of select='1'/></xsl:template>");
    assert_eq!(run_modules(&unresolved, &[("low.xsl", &imported)], Some(DOC), false), "XTSE1290");
}

#[test]
fn long_lists_are_numbered_in_linear_time() {
    // Review Focus 2: 10,000 siblings, each numbered by level="single" and level="any", with and without a count
    // pattern - each within a second (Release).
    let n = if cfg!(debug_assertions) { 2_000 } else { 10_000 };
    let source = format!("<r>{}</r>", (0..n).map(|i| if i % 2 == 0 { "<e/>" } else { "<e k='1'/>" }).collect::<String>());
    for (attributes, total) in [
        ("", n * (n + 1) / 2),
        ("level='any'", n * (n + 1) / 2),
        ("count='e[@k]'", (n / 2) * (n / 2 + 1) / 2),
        ("level='any' count='e[@k]'", (n / 2) * (n / 2)),
    ] {
        let xsl = sheet(&format!("<xsl:template match='/'><xsl:variable name='n' as='xs:string*'><xsl:for-each select='r/e'><xsl:number {attributes}/></xsl:for-each></xsl:variable><xsl:value-of select='sum($n[. ne \"\"] ! xs:integer(.))'/></xsl:template>"));
        let started = std::time::Instant::now();
        assert_eq!(run_xsl(&xsl, Some(&source)), total.to_string(), "{attributes}");
        if !cfg!(debug_assertions) {
            assert!(started.elapsed().as_secs_f64() < 1.0, "{attributes}: {:?}", started.elapsed());
        }
    }
}
