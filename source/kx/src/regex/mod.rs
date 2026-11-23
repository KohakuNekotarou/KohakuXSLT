//! The regular expressions of XPath 3.1 (F&O 3.1 section 5.6): XSD's regular expressions with the anchors ^ and $,
//! reluctant quantifiers, captured groups, back-references and the flags s, m, i, x and q. Independent of XPath:
//! XSLT's xsl:analyze-string and XSD's pattern facet use them too.

pub mod case;
pub mod charset;
pub mod syntax;
pub mod unicode_tables;
#[cfg(test)]
mod tests_charset;
#[cfg(test)]
mod tests_syntax;
