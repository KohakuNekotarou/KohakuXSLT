//! XQuery 3.1's grammar on top of the XPath parser (XQuery 3.1 Appendix A.1): the version declaration, the prolog,
//! and the expressions XQuery adds. The tokens come from the lexer as they are needed (Parser::fill), so that direct
//! constructors, pragmas and string constructors are read as characters where they start (their insides are not
//! tokens), their enclosed expressions as tokens again.

use super::{LOOKAHEAD, MAX_NESTING, Parser, R, RESERVED_FUNCTION_NAMES, is_eqname};
use crate::core::error::XPathError;
use crate::xpath::ast::{Ast, AstKind, QName, SequenceType};
use crate::xpath::lexer::{Lexer, Token, TokenKind};
use crate::xquery::{Decl, DeclKind, Module};

/// The properties a decimal format declaration may set (XQuery 3.1 A.1, DFPropertyName).
/// Names a declared function may not have unprefixed besides the ones no function call may use (XQuery 3.1 A.3).
const MORE_RESERVED_FUNCTION_NAMES: &[&str] = &["namespace-node", "node", "processing-instruction", "switch", "typeswitch"];

const DECIMAL_FORMAT_PROPERTIES: &[&str] =
    &["decimal-separator", "grouping-separator", "infinity", "minus-sign", "NaN", "percent", "per-mille", "zero-digit", "digit", "pattern-separator", "exponent-separator"];

/// The syntax of an XQuery module whose line ends are normalized.
pub(crate) fn parse_xquery_module(text: &str) -> Result<Module, XPathError> {
    let mut parser = Parser { tokens: Vec::new(), pos: 0, depth: 0, lexer: Some(Lexer::new(text, true)), preserve_boundary_space: false };
    parser.fill();
    parser.module().map_err(|e| *e)
}

fn node(kind: AstKind, line: u32, column: u32) -> Box<Ast> {
    let mut node = Box::new(Ast::new(kind));
    node.line = line;
    node.column = column;
    node
}

fn is_space(c: char) -> bool {
    matches!(c, ' ' | '\t' | '\n' | '\r')
}

/// A String node of text (a constructor's characters), taken from text.
fn characters(text: &mut String) -> Box<Ast> {
    let mut node = Box::new(Ast::new(AstKind::String));
    node.text = std::mem::take(text);
    node
}

impl<'a> Parser<'a> {
    /// XQuery: reads tokens up to LOOKAHEAD past the current one, or to the end, or to what cannot be read.
    pub(super) fn fill(&mut self) {
        let Some(lexer) = &mut self.lexer else { return };
        while self.tokens.len() <= self.pos + LOOKAHEAD {
            if self.tokens.last().is_some_and(|t| matches!(t.kind, TokenKind::End | TokenKind::Error)) {
                break;
            }
            self.tokens.push(lexer.next().unwrap_or_else(Token::failed));
        }
    }

    fn lx(&mut self) -> &mut Lexer<'a> {
        self.lexer.as_mut().expect("an XQuery parser has its lexer")
    }

    /// The lexer reads characters from token i's start, past skip bytes of it; the tokens read after it are dropped
    /// (token i stays the current one, already taken).
    fn chars_from(&mut self, i: usize, skip: usize) {
        let t = &self.tokens[i];
        let (offset, line, column) = (t.offset, t.line, t.column);
        self.tokens.truncate(i + 1);
        self.pos = i;
        let lexer = self.lx();
        lexer.pos = offset + skip;
        lexer.line = line;
        lexer.column = column + skip as u32;
    }

    /// Tokens again, from where the characters read end.
    fn tokens_from_here(&mut self) {
        self.pos = self.tokens.len();
        self.fill();
    }

    #[cold]
    #[inline(never)]
    fn char_error(&self, message: &str) -> Box<XPathError> {
        Box::new(self.lexer.as_ref().expect("an XQuery parser has its lexer").fail_here(message))
    }

    /// Skips white space characters; whether there were any.
    fn skip_space_chars(&mut self) -> bool {
        let lexer = self.lx();
        let start = lexer.pos;
        while lexer.current().is_some_and(is_space) {
            lexer.take_char();
        }
        lexer.pos > start
    }

    /// A QName as characters (no white space around its colon).
    fn qname_chars(&mut self, what: &str) -> R<QName> {
        let lexer = self.lx();
        if !lexer.ncname_start_at(lexer.pos) {
            return Err(self.char_error(&format!("expected {what}")));
        }
        let first = lexer.take_ncname().to_owned();
        if lexer.starts_with(":") && lexer.ncname_start_at(lexer.pos + 1) {
            lexer.skip(1);
            let local = lexer.take_ncname().to_owned();
            return Ok(QName { prefix: first, local, ..QName::default() });
        }
        Ok(QName { local: first, ..QName::default() })
    }

    /// The characters up to end (which is skipped too), or an error "<what> is not closed".
    fn chars_until(&mut self, end: &str, what: &str) -> R<String> {
        let lexer = self.lx();
        let start = lexer.pos;
        while !lexer.starts_with(end) {
            if lexer.at_end() {
                return Err(self.char_error(&format!("{what} is not closed")));
            }
            lexer.take_char();
        }
        let lexer = self.lx();
        let text = lexer.slice(start, lexer.pos).to_owned();
        lexer.skip(end.len());
        Ok(text)
    }

    // ---- the module and its prolog

    fn module(&mut self) -> R<Module> {
        let mut module = Module::default();
        if self.at_keyword("xquery", 0) && (self.at_keyword("version", 1) || self.at_keyword("encoding", 1)) {
            self.version_decl(&mut module)?;
        }
        if self.at_keyword("module", 0) && self.at_keyword("namespace", 1) {
            self.take();
            self.take();
            let prefix = self.ncname("a prefix")?;
            self.expect_symbol("=")?;
            let uri = self.uri()?;
            self.expect_symbol(";")?;
            module.library = Some((prefix, uri));
        }
        self.prolog(&mut module.prolog)?;
        if module.library.is_none() {
            module.body = Some(self.expr()?);
        }
        if self.peek(0).kind != TokenKind::End {
            return Err(self.unexpected(self.pos));
        }
        Ok(module)
    }

    /// VersionDecl: "xquery" (("encoding" StringLiteral) | ("version" StringLiteral ("encoding" StringLiteral)?)) ";"
    fn version_decl(&mut self, module: &mut Module) -> R<()> {
        self.take();
        if self.at_keyword("version", 0) {
            self.take();
            let at = self.pos;
            module.version = self.uri_literal()?;
            if !matches!(module.version.as_str(), "1.0" | "3.0" | "3.1") {
                let mut e = self.error_at(at, format!("XQuery version {} is not supported", module.version));
                e.code = "XQST0031".into();
                return Err(e);
            }
        }
        if self.at_keyword("encoding", 0) {
            self.take();
            let at = self.pos;
            module.encoding = self.uri_literal()?;
            let mut chars = module.encoding.chars();
            let valid = chars.next().is_some_and(|c| c.is_ascii_alphabetic()) && chars.all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'));
            if !valid {
                let mut e = self.error_at(at, format!("'{}' is not an encoding name", module.encoding));
                e.code = "XQST0087".into();
                return Err(e);
            }
        }
        self.expect_symbol(";")?;
        Ok(())
    }

    /// An unprefixed name.
    fn ncname(&mut self, what: &str) -> R<String> {
        let t = self.peek(0);
        if t.kind != TokenKind::Name || !t.prefix.is_empty() {
            return Err(self.fail_expected(self.pos, what, false));
        }
        let i = self.take();
        Ok(self.tok(i).text.clone())
    }

    /// A string literal (a URILiteral, a setting's value).
    fn uri_literal(&mut self) -> R<String> {
        if self.peek(0).kind != TokenKind::String {
            return Err(self.fail_expected(self.pos, "a string literal", false));
        }
        let i = self.take();
        Ok(self.tok(i).text.clone())
    }

    /// A URILiteral: a string literal, its white space collapsed as xs:anyURI's is (section 2.4.5).
    fn uri(&mut self) -> R<String> {
        self.uri_literal().map(|text| crate::xpath::lexer::collapse_whitespace(&text))
    }

    /// One of words, taken: its index in words.
    fn one_of(&mut self, words: &[&str]) -> R<usize> {
        match words.iter().position(|w| self.at_keyword(w, 0)) {
            Some(i) => {
                self.take();
                Ok(i)
            }
            None => Err(self.fail_expected(self.pos, &words.iter().map(|w| format!("'{w}'")).collect::<Vec<_>>().join(" or "), false)),
        }
    }

    /// Prolog: the imports, namespace declarations and settings, then the other declarations, each ending with ';'.
    fn prolog(&mut self, decls: &mut Vec<Decl>) -> R<()> {
        let mut later = false;
        loop {
            let at = self.pos;
            let declare = self.at_keyword("declare", 0);
            let first = (self.at_keyword("import", 0) && (self.at_keyword("schema", 1) || self.at_keyword("module", 1))) || (declare && self.at_setting());
            let second = declare && (self.at_symbol("%", 1) || ["context", "variable", "function", "option"].iter().any(|w| self.at_keyword(w, 1)) || self.at_updating(1));
            if !first && !second {
                return Ok(());
            }
            if first && later {
                return Err(self.fail(at, "imports, namespace declarations and settings must come before the other declarations"));
            }
            later |= second;
            let (line, column) = (self.tok(at).line, self.tok(at).column);
            let kind = if first { self.first_decl()? } else { self.second_decl()? };
            decls.push(Decl { kind, line, column });
            self.expect_symbol(";")?;
        }
    }

    /// "declare" stands before a setting or a namespace declaration.
    fn at_setting(&self) -> bool {
        if self.at_keyword("default", 1) {
            return ["element", "function", "collation", "order", "decimal-format"].iter().any(|w| self.at_keyword(w, 2));
        }
        ["boundary-space", "base-uri", "construction", "ordering", "copy-namespaces", "decimal-format", "namespace", "revalidation"].iter().any(|w| self.at_keyword(w, 1))
    }

    /// An import, a namespace declaration or a setting.
    fn first_decl(&mut self) -> R<DeclKind> {
        if self.at_keyword("import", 0) {
            self.take();
            return self.import();
        }
        self.take(); // "declare"
        let word = self.peek(0).text.clone();
        self.take();
        Ok(match word.as_str() {
            "default" => {
                let what = self.one_of(&["element", "function", "collation", "order", "decimal-format"])?;
                match what {
                    0 | 1 => {
                        self.expect_keyword("namespace")?;
                        DeclKind::DefaultNamespace { function: what == 1, uri: self.uri()? }
                    }
                    2 => DeclKind::DefaultCollation(self.uri()?),
                    3 => {
                        self.expect_keyword("empty")?;
                        DeclKind::EmptyOrder { greatest: self.one_of(&["greatest", "least"])? == 0 }
                    }
                    _ => DeclKind::DecimalFormat { name: None, properties: self.decimal_format_properties()? },
                }
            }
            "boundary-space" => {
                let preserve = self.one_of(&["preserve", "strip"])? == 0;
                self.preserve_boundary_space = preserve;
                DeclKind::BoundarySpace { preserve }
            }
            "base-uri" => DeclKind::BaseUri(self.uri()?),
            "revalidation" => DeclKind::Revalidation(["strict", "lax", "skip"][self.one_of(&["strict", "lax", "skip"])?].to_owned()),
            "construction" => DeclKind::Construction { preserve: self.one_of(&["preserve", "strip"])? == 0 },
            "ordering" => DeclKind::Ordering { ordered: self.one_of(&["ordered", "unordered"])? == 0 },
            "copy-namespaces" => {
                let preserve = self.one_of(&["preserve", "no-preserve"])? == 0;
                self.expect_symbol(",")?;
                DeclKind::CopyNamespaces { preserve, inherit: self.one_of(&["inherit", "no-inherit"])? == 0 }
            }
            "decimal-format" => {
                let mut name = QName::default();
                self.take_eqname(&mut name, "a decimal format name")?;
                DeclKind::DecimalFormat { name: Some(name), properties: self.decimal_format_properties()? }
            }
            _ => {
                let prefix = self.ncname("a prefix")?;
                self.expect_symbol("=")?;
                DeclKind::Namespace { prefix, uri: self.uri()? }
            }
        })
    }

    /// (DFPropertyName "=" StringLiteral)*
    fn decimal_format_properties(&mut self) -> R<Vec<(String, String)>> {
        let mut properties = Vec::new();
        while self.peek(0).kind == TokenKind::Name && self.at_symbol("=", 1) {
            let name = self.take();
            if !DECIMAL_FORMAT_PROPERTIES.contains(&self.tok(name).text.as_str()) {
                return Err(self.fail_about(name, "is not a property of a decimal format"));
            }
            self.take();
            properties.push((self.tok(name).text.clone(), self.uri_literal()?));
        }
        Ok(properties)
    }

    /// The rest of "import schema ..." or "import module ...".
    fn import(&mut self) -> R<DeclKind> {
        let schema = self.one_of(&["schema", "module"])? == 0;
        let mut prefix = None;
        let mut default_element = false;
        if self.at_keyword("namespace", 0) {
            self.take();
            prefix = Some(self.ncname("a prefix")?);
            self.expect_symbol("=")?;
        } else if schema && self.at_keyword("default", 0) {
            self.take();
            self.expect_keyword("element")?;
            self.expect_keyword("namespace")?;
            default_element = true;
        }
        let uri = self.uri()?;
        let mut locations = Vec::new();
        if self.at_keyword("at", 0) {
            self.take();
            loop {
                locations.push(self.uri()?);
                if !self.at_symbol(",", 0) {
                    break;
                }
                self.take();
            }
        }
        Ok(if schema { DeclKind::ImportSchema { prefix, default_element, uri, locations } } else { DeclKind::ImportModule { prefix, uri, locations } })
    }

    /// A context item, variable, function or option declaration.
    fn second_decl(&mut self) -> R<DeclKind> {
        self.take(); // "declare"
        let mut annotations = Vec::new();
        while self.at_symbol("%", 0) || self.at_updating(0) {
            annotations.push(if self.at_symbol("%", 0) { self.annotation()? } else { self.updating_annotation() });
        }
        let at = self.pos;
        let word = if annotations.is_empty() { self.one_of(&["context", "variable", "function", "option"])? } else { 1 + self.one_of(&["variable", "function"])? };
        Ok(match word {
            0 => {
                self.expect_keyword("item")?;
                let item_type = if self.at_keyword("as", 0) {
                    self.take();
                    Some(self.item_type()?)
                } else {
                    None
                };
                let (value, external) = self.declared_value()?;
                DeclKind::ContextItem { item_type, value, external }
            }
            1 => {
                self.expect_symbol("$")?;
                let mut name = QName::default();
                self.take_eqname(&mut name, "a variable name")?;
                let seq_type = self.type_declaration()?.map(|t| *t);
                let (value, external) = self.declared_value()?;
                DeclKind::Variable { annotations, name, seq_type, value, external }
            }
            2 => {
                let mut function = self.make(AstKind::InlineFunction, at);
                let mut name = QName::default();
                let named_at = self.pos;
                self.take_eqname(&mut name, "a function name")?;
                if self.tok(named_at).kind == TokenKind::Name
                    && name.prefix.is_empty()
                    && (RESERVED_FUNCTION_NAMES.contains(&name.local.as_str()) || MORE_RESERVED_FUNCTION_NAMES.contains(&name.local.as_str()))
                {
                    return Err(self.fail_about(named_at, "is a reserved name: a function of that name needs a prefix"));
                }
                self.signature(&mut function)?;
                let external = self.at_keyword("external", 0);
                if external {
                    self.take();
                } else {
                    let open = self.pos;
                    let body = self.enclosed_expr()?;
                    function.children.push(body.unwrap_or_else(|| self.make(AstKind::Empty, open)));
                }
                DeclKind::Function { annotations, name, function, external }
            }
            _ => {
                let mut name = QName::default();
                self.take_eqname(&mut name, "an option name")?;
                DeclKind::DeclareOption { name, value: self.uri_literal()? }
            }
        })
    }

    /// ":=" ExprSingle, or "external" (":=" ExprSingle)?: the value or default value, and whether it is external.
    fn declared_value(&mut self) -> R<(Option<Box<Ast>>, bool)> {
        let external = self.at_keyword("external", 0);
        if external {
            self.take();
            if !self.at_symbol(":=", 0) {
                return Ok((None, true));
            }
        }
        self.expect_symbol(":=")?;
        Ok((Some(self.expr_single()?), external))
    }

    /// Annotation: "%" EQName ("(" Literal ("," Literal)* ")")?
    pub(super) fn annotation(&mut self) -> R<Box<Ast>> {
        let at = self.take();
        let mut annotation = self.make(AstKind::Annotation, at);
        self.take_eqname(&mut annotation.name, "an annotation name")?;
        if self.at_symbol("(", 0) {
            self.take();
            loop {
                if !matches!(self.peek(0).kind, TokenKind::Integer | TokenKind::Decimal | TokenKind::Double | TokenKind::String) {
                    return Err(self.fail_expected(self.pos, "a literal", false));
                }
                annotation.children.push(self.literal()?);
                if !self.at_symbol(",", 0) {
                    break;
                }
                self.take();
            }
            self.expect_symbol(")")?;
        }
        Ok(annotation)
    }

    /// Whether the token ahead is the compatibility annotation "updating" (XQuery Update Facility 3.0 section 4.2): one
    /// before "function", "variable", an annotation or another one.
    fn at_updating(&self, ahead: usize) -> bool {
        self.at_keyword("updating", ahead) && (self.at_symbol("%", ahead + 1) || ["function", "variable", "updating"].iter().any(|w| self.at_keyword(w, ahead + 1)))
    }

    /// "updating", taken: the annotation %updating.
    fn updating_annotation(&mut self) -> Box<Ast> {
        let at = self.take();
        let mut annotation = self.make(AstKind::Annotation, at);
        annotation.name.local = "updating".into();
        annotation
    }

    /// TypeDeclaration: ("as" SequenceType)?
    pub(super) fn type_declaration(&mut self) -> R<Option<Box<SequenceType>>> {
        if !self.at_keyword("as", 0) {
            return Ok(None);
        }
        self.take();
        Ok(Some(Box::new(self.sequence_type()?)))
    }

    /// EnclosedExpr: "{" Expr? "}", read as tokens.
    fn enclosed_expr(&mut self) -> R<Option<Box<Ast>>> {
        self.expect_symbol("{")?;
        let expression = if self.at_symbol("}", 0) { None } else { Some(self.expr()?) };
        self.expect_symbol("}")?;
        Ok(expression)
    }

    // ---- the expressions XQuery adds

    /// A FLWOR, switch, typeswitch or try/catch expression at the current token, if one starts there.
    pub(super) fn xquery_expr_single(&mut self) -> Option<R<Box<Ast>>> {
        let t = self.peek(0);
        if t.kind != TokenKind::Name || !t.prefix.is_empty() {
            return None;
        }
        let dollar = self.at_symbol("$", 1);
        let window = (self.at_keyword("tumbling", 1) || self.at_keyword("sliding", 1)) && self.at_keyword("window", 2);
        let node = |s: &Self| s.at_keyword("node", 1) || s.at_keyword("nodes", 1);
        let started = match t.text.as_str() {
            "for" => dollar || window,
            "let" | "copy" => dollar,
            "switch" | "typeswitch" => self.at_symbol("(", 1),
            "try" => self.at_symbol("{", 1),
            "insert" | "delete" => node(self),
            "replace" => self.at_keyword("node", 1) || (self.at_keyword("value", 1) && self.at_keyword("of", 2)),
            "rename" => self.at_keyword("node", 1),
            "invoke" => self.at_keyword("updating", 1),
            _ => false,
        };
        if !started {
            return None;
        }
        Some(match t.text.as_str() {
            "for" | "let" => self.flwor(),
            "switch" => self.switch(),
            "typeswitch" => self.typeswitch(),
            "try" => self.try_catch(),
            "copy" => self.copy_modify(),
            "invoke" => self.invoke_updating(),
            _ => self.update(),
        })
    }

    // ---- the expressions of the XQuery Update Facility 3.0 (section 5)

    /// InsertExpr, DeleteExpr, ReplaceExpr or RenameExpr.
    #[inline(never)]
    fn update(&mut self) -> R<Box<Ast>> {
        let at = self.take();
        let word = self.tok(at).text.clone();
        let kind = match word.as_str() {
            "insert" => AstKind::Insert,
            "delete" => AstKind::Delete,
            "replace" => AstKind::Replace,
            _ => AstKind::Rename,
        };
        let mut update = self.make(kind, at);
        if kind == AstKind::Replace && self.at_keyword("value", 0) {
            self.take();
            self.take(); // "of"
            update.text = "value".into();
        }
        if !self.at_keyword("nodes", 0) {
            self.expect_keyword("node")?;
        } else {
            self.take();
        }
        let first = self.expr_single()?;
        update.children.push(first);
        match kind {
            AstKind::Insert => {
                let mut place = self.one_of(&["into", "as", "before", "after"])?;
                if place == 1 {
                    place = 4 + self.one_of(&["first", "last"])?;
                    self.expect_keyword("into")?;
                }
                update.text = ["into", "", "before", "after", "first", "last"][place].into();
            }
            AstKind::Replace => {
                self.expect_keyword("with")?;
            }
            AstKind::Rename => {
                self.expect_keyword("as")?;
            }
            _ => return Ok(update),
        }
        update.children.push(self.expr_single()?);
        Ok(update)
    }

    /// CopyModifyExpr: "copy" "$" VarName ":=" ExprSingle ("," "$" VarName ":=" ExprSingle)* "modify" ExprSingle
    /// "return" ExprSingle
    #[inline(never)]
    fn copy_modify(&mut self) -> R<Box<Ast>> {
        let at = self.take();
        let mut copy = self.make(AstKind::CopyModify, at);
        loop {
            let at = self.expect_symbol("$")?;
            let mut binding = self.make(AstKind::LetBinding, at);
            self.take_eqname(&mut binding.name, "a variable name")?;
            self.expect_symbol(":=")?;
            binding.children.push(self.expr_single()?);
            copy.children.push(binding);
            if !self.at_symbol(",", 0) {
                break;
            }
            self.take();
        }
        self.expect_keyword("modify")?;
        copy.children.push(self.expr_single()?);
        self.expect_keyword("return")?;
        copy.children.push(self.expr_single()?);
        Ok(copy)
    }

    /// "invoke" "updating" PrimaryExpr ArgumentList
    #[inline(never)]
    fn invoke_updating(&mut self) -> R<Box<Ast>> {
        let at = self.take();
        self.take(); // "updating"
        let mut call = self.make(AstKind::InvokeUpdating, at);
        call.children.push(self.primary()?);
        self.arguments(&mut call)?;
        Ok(call)
    }

    /// TransformWithExpr's "transform" "with" "{" Expr? "}" after operand, if written (XQuery Update Facility 3.0
    /// section 5.7; between CastExpr and ArrowExpr, as the grammar source for 3.1 places it).
    pub(super) fn transform_with(&mut self, operand: Box<Ast>) -> R<Box<Ast>> {
        if !(self.at_keyword("transform", 0) && self.at_keyword("with", 1) && self.at_symbol("{", 2)) {
            return Ok(operand);
        }
        let at = self.take();
        self.take(); // "with"
        let mut transform = self.make(AstKind::TransformWith, at);
        transform.children.push(operand);
        if let Some(update) = self.enclosed_expr()? {
            transform.children.push(update);
        }
        Ok(transform)
    }

    /// FLWORExpr: an initial clause, intermediate clauses, then "return" ExprSingle.
    #[inline(never)]
    fn flwor(&mut self) -> R<Box<Ast>> {
        let mut flwor = self.make(AstKind::Flwor, self.pos);
        // Each clause nests the rest inside it, as XPath's bindings do: one level each.
        let depth = self.depth;
        let flwor = self.clauses(&mut flwor).map(|()| flwor);
        self.depth = depth;
        flwor
    }

    fn clauses(&mut self, flwor: &mut Ast) -> R<()> {
        loop {
            self.enter(self.pos)?;
            let t = self.peek(0);
            let word = if t.kind == TokenKind::Name && t.prefix.is_empty() { t.text.as_str() } else { "" };
            let clause = match word {
                "for" if self.at_symbol("$", 1) => 0,
                "for" => 1,
                "let" if self.at_symbol("$", 1) => 2,
                "where" => 3,
                "count" if self.at_symbol("$", 1) => 4,
                "group" if self.at_keyword("by", 1) => 5,
                "order" if self.at_keyword("by", 1) => 6,
                "stable" if self.at_keyword("order", 1) => 6,
                "return" => 7,
                _ => return Err(self.fail_expected(self.pos, "return", true)),
            };
            match clause {
                0 | 2 => self.bindings_clause(flwor, clause == 0)?,
                1 => {
                    let window = self.window()?;
                    flwor.children.push(window);
                }
                3 => {
                    let at = self.take();
                    let mut condition = self.make(AstKind::Where, at);
                    condition.children.push(self.expr_single()?);
                    flwor.children.push(condition);
                }
                4 => {
                    self.take();
                    let dollar = self.take();
                    let mut count = self.make(AstKind::Count, dollar);
                    self.take_eqname(&mut count.name, "a variable name")?;
                    flwor.children.push(count);
                }
                5 => {
                    let group = self.group_by()?;
                    flwor.children.push(group);
                }
                6 => {
                    let order = self.order_by()?;
                    flwor.children.push(order);
                }
                _ => {
                    self.take();
                    flwor.children.push(self.expr_single()?);
                    return Ok(());
                }
            }
        }
    }

    /// A for clause ("for" ForBinding ("," ForBinding)*) or a let clause, its bindings appended to flwor.
    #[inline(never)]
    fn bindings_clause(&mut self, flwor: &mut Ast, for_clause: bool) -> R<()> {
        self.take();
        loop {
            let dollar = self.expect_symbol("$")?;
            let mut binding = self.make(if for_clause { AstKind::ForBinding } else { AstKind::LetBinding }, dollar);
            self.take_eqname(&mut binding.name, "a variable name")?;
            binding.seq_type = self.type_declaration()?;
            if for_clause {
                if self.at_keyword("allowing", 0) {
                    self.take();
                    self.expect_keyword("empty")?;
                    binding.text = "allowing empty".into();
                }
                let position = if self.at_keyword("at", 0) {
                    self.take();
                    let dollar = self.expect_symbol("$")?;
                    let mut position = self.make(AstKind::Param, dollar);
                    self.take_eqname(&mut position.name, "a variable name")?;
                    Some(position)
                } else {
                    None
                };
                self.expect_keyword("in")?;
                binding.children.push(self.expr_single()?);
                binding.children.extend(position);
            } else {
                self.expect_symbol(":=")?;
                binding.children.push(self.expr_single()?);
            }
            flwor.children.push(binding);
            if !self.at_symbol(",", 0) {
                return Ok(());
            }
            self.enter(self.pos)?;
            self.take();
        }
    }

    /// WindowClause: "for" ("tumbling" | "sliding") "window" "$" VarName TypeDeclaration? "in" ExprSingle
    /// WindowStartCondition WindowEndCondition? (required for sliding)
    #[inline(never)]
    fn window(&mut self) -> R<Box<Ast>> {
        self.take();
        let kind = self.take();
        self.take(); // "window"
        let dollar = self.expect_symbol("$")?;
        let mut window = self.make(AstKind::Window, dollar);
        window.text.clone_from(&self.tok(kind).text);
        self.take_eqname(&mut window.name, "a variable name")?;
        window.seq_type = self.type_declaration()?;
        self.expect_keyword("in")?;
        window.children.push(self.expr_single()?);
        let at = self.expect_keyword("start")?;
        let start = self.window_condition(AstKind::WindowStart, at)?;
        window.children.push(start);
        let only = self.at_keyword("only", 0) && self.at_keyword("end", 1);
        if only || self.at_keyword("end", 0) || window.text == "sliding" {
            let at = self.pos;
            if only {
                self.take();
            }
            self.expect_keyword("end")?;
            let mut end = self.window_condition(AstKind::WindowEnd, at)?;
            if only {
                end.text = "only".into();
            }
            window.children.push(end);
        }
        Ok(window)
    }

    /// WindowVars "when" ExprSingle, after "start" or "end".
    fn window_condition(&mut self, kind: AstKind, at: usize) -> R<Box<Ast>> {
        let mut condition = self.make(kind, at);
        for (role, keyword) in [("current", ""), ("at", "at"), ("previous", "previous"), ("next", "next")] {
            if !keyword.is_empty() {
                if !self.at_keyword(keyword, 0) {
                    continue;
                }
                self.take();
            } else if !self.at_symbol("$", 0) {
                continue;
            }
            let dollar = self.expect_symbol("$")?;
            let mut variable = self.make(AstKind::WindowVar, dollar);
            variable.text = role.into();
            self.take_eqname(&mut variable.name, "a variable name")?;
            condition.children.push(variable);
        }
        self.expect_keyword("when")?;
        condition.children.push(self.expr_single()?);
        Ok(condition)
    }

    /// GroupByClause: "group" "by" GroupingSpec ("," GroupingSpec)*
    #[inline(never)]
    fn group_by(&mut self) -> R<Box<Ast>> {
        let at = self.take();
        self.take(); // "by"
        let mut group = self.make(AstKind::GroupBy, at);
        loop {
            let dollar = self.expect_symbol("$")?;
            let mut spec = self.make(AstKind::GroupingSpec, dollar);
            self.take_eqname(&mut spec.name, "a variable name")?;
            spec.seq_type = self.type_declaration()?;
            if spec.seq_type.is_some() || self.at_symbol(":=", 0) {
                self.expect_symbol(":=")?;
                spec.children.push(self.expr_single()?);
            }
            if self.at_keyword("collation", 0) {
                self.take();
                spec.text = self.uri()?;
            }
            group.children.push(spec);
            if !self.at_symbol(",", 0) {
                return Ok(group);
            }
            self.take();
        }
    }

    /// OrderByClause: "stable"? "order" "by" OrderSpec ("," OrderSpec)*
    #[inline(never)]
    fn order_by(&mut self) -> R<Box<Ast>> {
        let at = self.pos;
        let mut order = self.make(AstKind::OrderBy, at);
        if self.at_keyword("stable", 0) {
            self.take();
            order.text = "stable".into();
        }
        self.take(); // "order"
        self.expect_keyword("by")?;
        loop {
            let mut spec = self.make(AstKind::OrderSpec, self.pos);
            spec.children.push(self.expr_single()?);
            if self.at_keyword("ascending", 0) || self.at_keyword("descending", 0) {
                let i = self.take();
                spec.ops.push(self.tok(i).text.clone());
            }
            if self.at_keyword("empty", 0) {
                self.take();
                let greatest = self.one_of(&["greatest", "least"])? == 0;
                spec.ops.push(if greatest { "empty greatest" } else { "empty least" }.into());
            }
            if self.at_keyword("collation", 0) {
                self.take();
                spec.text = self.uri()?;
            }
            order.children.push(spec);
            if !self.at_symbol(",", 0) {
                return Ok(order);
            }
            self.take();
        }
    }

    /// SwitchExpr: "switch" "(" Expr ")" SwitchCaseClause+ "default" "return" ExprSingle
    #[inline(never)]
    fn switch(&mut self) -> R<Box<Ast>> {
        let at = self.take();
        let mut switch = self.make(AstKind::Switch, at);
        self.expect_symbol("(")?;
        switch.children.push(self.expr()?);
        self.expect_symbol(")")?;
        loop {
            let at = self.expect_keyword("case")?;
            let mut case = self.make(AstKind::SwitchCase, at);
            case.children.push(self.expr_single()?);
            while self.at_keyword("case", 0) {
                self.take();
                case.children.push(self.expr_single()?);
            }
            self.expect_keyword("return")?;
            case.children.push(self.expr_single()?);
            switch.children.push(case);
            if self.at_keyword("default", 0) {
                break;
            }
        }
        self.take();
        self.expect_keyword("return")?;
        switch.children.push(self.expr_single()?);
        Ok(switch)
    }

    /// TypeswitchExpr: "typeswitch" "(" Expr ")" CaseClause+ "default" ("$" VarName)? "return" ExprSingle
    #[inline(never)]
    fn typeswitch(&mut self) -> R<Box<Ast>> {
        let at = self.take();
        let mut typeswitch = self.make(AstKind::Typeswitch, at);
        self.expect_symbol("(")?;
        typeswitch.children.push(self.expr()?);
        self.expect_symbol(")")?;
        loop {
            let default = self.at_keyword("default", 0) && typeswitch.children.len() > 1;
            let at = if default { self.take() } else { self.expect_keyword("case")? };
            let mut case = self.make(AstKind::TypeswitchCase, at);
            if self.at_symbol("$", 0) {
                self.take();
                self.take_eqname(&mut case.name, "a variable name")?;
                if !default {
                    self.expect_keyword("as")?;
                }
            }
            if !default {
                loop {
                    let mut alternative = self.make(AstKind::TypeAlt, self.pos);
                    alternative.seq_type = Some(Box::new(self.sequence_type()?));
                    case.children.push(alternative);
                    if !self.at_symbol("|", 0) {
                        break;
                    }
                    self.take();
                }
            }
            self.expect_keyword("return")?;
            case.children.push(self.expr_single()?);
            typeswitch.children.push(case);
            if default {
                return Ok(typeswitch);
            }
        }
    }

    /// TryCatchExpr: "try" EnclosedExpr ("catch" NameTest ("|" NameTest)* EnclosedExpr)+
    #[inline(never)]
    fn try_catch(&mut self) -> R<Box<Ast>> {
        let at = self.take();
        let mut try_catch = self.make(AstKind::TryCatch, at);
        let body = self.enclosed_expr()?;
        try_catch.children.push(body.unwrap_or_else(|| self.make(AstKind::Empty, at)));
        loop {
            let at = self.expect_keyword("catch")?;
            let mut catch = self.make(AstKind::Catch, at);
            loop {
                if self.at_kind_test() {
                    return Err(self.fail_expected(self.pos, "an error name or a wildcard", false));
                }
                let mut name = self.make(AstKind::CatchName, self.pos);
                name.test = Some(Box::new(self.node_test()?));
                catch.children.push(name);
                if !self.at_symbol("|", 0) {
                    break;
                }
                self.take();
            }
            let open = self.pos;
            let handler = self.enclosed_expr()?;
            catch.children.push(handler.unwrap_or_else(|| self.make(AstKind::Empty, open)));
            try_catch.children.push(catch);
            if !self.at_keyword("catch", 0) {
                return Ok(try_catch);
            }
        }
    }

    /// ValueExpr: ValidateExpr | ExtensionExpr | SimpleMapExpr
    pub(super) fn value_expr(&mut self) -> R<Box<Ast>> {
        if self.at_symbol("(#", 0) {
            return self.extension();
        }
        if self.at_keyword("validate", 0)
            && (self.at_symbol("{", 1)
                || ((self.at_keyword("lax", 1) || self.at_keyword("strict", 1)) && self.at_symbol("{", 2))
                || (self.at_keyword("type", 1) && is_eqname(self.peek(2))))
        {
            return self.validate();
        }
        self.simple_map()
    }

    /// ValidateExpr: "validate" (("lax" | "strict") | ("type" TypeName))? "{" Expr "}"
    #[inline(never)]
    fn validate(&mut self) -> R<Box<Ast>> {
        let at = self.take();
        let mut validate = self.make(AstKind::Validate, at);
        if self.at_keyword("lax", 0) || self.at_keyword("strict", 0) {
            let i = self.take();
            validate.text.clone_from(&self.tok(i).text);
        } else if self.at_keyword("type", 0) {
            self.take();
            validate.text = "type".into();
            self.take_eqname(&mut validate.name, "a type name")?;
        }
        self.expect_symbol("{")?;
        validate.children.push(self.expr()?);
        self.expect_symbol("}")?;
        Ok(validate)
    }

    /// ExtensionExpr: Pragma+ "{" Expr? "}", a Pragma being "(#" S? EQName (S PragmaContents)? "#)" (read as
    /// characters).
    #[inline(never)]
    fn extension(&mut self) -> R<Box<Ast>> {
        let mut extension = self.make(AstKind::Extension, self.pos);
        while self.at_symbol("(#", 0) {
            let at = self.pos;
            let mut pragma = self.make(AstKind::Pragma, at);
            self.chars_from(at, 2);
            let name = self.lx().next().map_err(Box::new)?;
            if !matches!(name.kind, TokenKind::Name | TokenKind::BracedName) {
                return Err(self.char_error("expected the pragma's name"));
            }
            pragma.name = QName { prefix: name.prefix, uri: name.uri, local: name.local, braced: name.kind == TokenKind::BracedName };
            if !self.lx().starts_with("#)") {
                if !self.skip_space_chars() {
                    return Err(self.char_error("expected white space or '#)' after the pragma's name"));
                }
                pragma.text = self.chars_until("#)", "the pragma")?;
            } else {
                self.lx().skip(2);
            }
            extension.children.push(pragma);
            self.tokens_from_here();
        }
        if let Some(expression) = self.enclosed_expr()? {
            extension.children.push(expression);
        }
        Ok(extension)
    }

    /// Whether the current token starts a primary expression only XQuery has: a constructor, an ordered or
    /// unordered expression, or an annotated inline function.
    pub(super) fn at_xquery_primary(&self) -> bool {
        let t = self.peek(0);
        match t.kind {
            TokenKind::Symbol => match t.text.as_str() {
                "<" => self.lexer.as_ref().is_some_and(|lexer| lexer.direct_constructor_at(t.offset + 1)),
                "``[" | "%" => true,
                _ => false,
            },
            TokenKind::Name if t.prefix.is_empty() => {
                let named = |ncname: bool| {
                    let n = self.peek(1);
                    self.at_symbol("{", 1) || ((if ncname { n.kind == TokenKind::Name && n.prefix.is_empty() } else { is_eqname(n) }) && self.at_symbol("{", 2))
                };
                match t.text.as_str() {
                    "ordered" | "unordered" | "document" | "text" | "comment" => self.at_symbol("{", 1),
                    "element" | "attribute" => named(false),
                    "namespace" | "processing-instruction" => named(true),
                    _ => false,
                }
            }
            _ => false,
        }
    }

    /// The primary expression at_xquery_primary found.
    #[inline(never)]
    pub(super) fn xquery_primary(&mut self) -> R<Box<Ast>> {
        let t = self.peek(0);
        if t.kind == TokenKind::Symbol {
            return match t.text.as_str() {
                "<" => self.direct_constructor(),
                "``[" => self.string_constructor(),
                _ => self.annotated_function(),
            };
        }
        let word = t.text.clone();
        let at = self.take();
        let kind = match word.as_str() {
            "ordered" | "unordered" => AstKind::Ordered,
            "document" => AstKind::CompDocument,
            "text" => AstKind::CompText,
            "comment" => AstKind::CompComment,
            "element" => AstKind::CompElement,
            "attribute" => AstKind::CompAttribute,
            "namespace" => AstKind::CompNamespace,
            _ => AstKind::CompPi,
        };
        let mut constructor = self.make(kind, at);
        if kind == AstKind::Ordered {
            constructor.text = word;
        } else if matches!(kind, AstKind::CompElement | AstKind::CompAttribute | AstKind::CompNamespace | AstKind::CompPi) {
            if self.at_symbol("{", 0) {
                self.take();
                constructor.children.push(self.expr()?);
                self.expect_symbol("}")?;
            } else if matches!(kind, AstKind::CompElement | AstKind::CompAttribute) {
                self.take_eqname(&mut constructor.name, "a name")?;
            } else {
                constructor.name.local = self.ncname("a name")?;
            }
        }
        if let Some(content) = self.enclosed_expr()? {
            constructor.children.push(content);
        }
        Ok(constructor)
    }

    /// An inline function with annotations: Annotation* "function" ...
    fn annotated_function(&mut self) -> R<Box<Ast>> {
        let mut annotations = Vec::new();
        while self.at_symbol("%", 0) {
            annotations.push(self.annotation()?);
        }
        if !self.at_keyword("function", 0) || !self.at_symbol("(", 1) {
            return Err(self.fail_expected(self.pos, "function", true));
        }
        let mut function = self.inline_function()?;
        function.children.splice(0..0, annotations);
        Ok(function)
    }

    /// StringConstructor: "``[" characters and interpolations ("`{" Expr? "}`") "]``" (the current token "``[").
    #[inline(never)]
    fn string_constructor(&mut self) -> R<Box<Ast>> {
        let at = self.pos;
        let mut constructor = self.make(AstKind::StringConstructor, at);
        self.chars_from(at, 3);
        let mut text = String::new();
        loop {
            let lexer = self.lx();
            if lexer.starts_with("]``") {
                lexer.skip(3);
                break;
            }
            if !lexer.starts_with("`{") {
                let Some(c) = lexer.current() else {
                    return Err(self.char_error("the string constructor is not closed"));
                };
                text.push(c);
                lexer.take_char();
                continue;
            }
            let mut part = node(AstKind::Enclosed, lexer.line, lexer.column);
            lexer.skip(2);
            if !text.is_empty() {
                constructor.children.push(characters(&mut text));
            }
            self.tokens_from_here();
            if !self.at_symbol("}", 0) {
                part.children.push(self.expr()?);
            }
            let close = self.expect_symbol("}")?;
            self.chars_from(close, 1);
            if !self.lx().starts_with("`") {
                return Err(self.char_error("expected '`' after the interpolation's '}'"));
            }
            self.lx().skip(1);
            constructor.children.push(part);
        }
        if !text.is_empty() {
            constructor.children.push(characters(&mut text));
        }
        self.tokens_from_here();
        Ok(constructor)
    }

    // ---- direct constructors, read as characters

    /// A direct constructor at the current token '<': an element, a comment or a processing instruction.
    #[inline(never)]
    fn direct_constructor(&mut self) -> R<Box<Ast>> {
        let at = self.pos;
        self.chars_from(at, 1);
        let constructor = self.direct_after_lt()?;
        self.tokens_from_here();
        Ok(constructor)
    }

    /// The direct constructor whose '<' the lexer has just read.
    fn direct_after_lt(&mut self) -> R<Box<Ast>> {
        let lexer = self.lx();
        let (line, column) = (lexer.line, lexer.column - 1);
        if lexer.starts_with("!--") {
            lexer.skip(3);
            let mut comment = node(AstKind::DirComment, line, column);
            comment.text = self.chars_until("--", "the comment")?;
            if !self.lx().starts_with(">") {
                return Err(self.char_error("'--' may only end a comment"));
            }
            self.lx().skip(1);
            return Ok(comment);
        }
        if lexer.starts_with("?") {
            lexer.skip(1);
            let mut pi = node(AstKind::DirPi, line, column);
            pi.name = self.qname_chars("a processing instruction's target")?;
            if !pi.name.prefix.is_empty() || pi.name.local.eq_ignore_ascii_case("xml") {
                return Err(self.char_error("a processing instruction's target is an NCName other than 'xml'"));
            }
            if !self.lx().starts_with("?>") && !self.skip_space_chars() {
                return Err(self.char_error("expected white space or '?>' after the target"));
            }
            pi.text = self.chars_until("?>", "the processing instruction")?;
            return Ok(pi);
        }
        self.depth += 1;
        let element = if self.depth > MAX_NESTING { Err(self.char_error("the expression is nested too deeply")) } else { self.dir_element(line, column) };
        self.depth -= 1;
        element
    }

    /// DirElemConstructor after its '<' (at line, column).
    fn dir_element(&mut self, line: u32, column: u32) -> R<Box<Ast>> {
        let mut element = node(AstKind::DirElement, line, column);
        element.name = self.qname_chars("an element name")?;
        loop {
            let spaced = self.skip_space_chars();
            let lexer = self.lx();
            if lexer.starts_with("/>") {
                lexer.skip(2);
                return Ok(element);
            }
            if lexer.starts_with(">") {
                lexer.skip(1);
                break;
            }
            if !spaced {
                return Err(self.char_error("expected white space, '>' or '/>'"));
            }
            let attribute = self.dir_attribute()?;
            element.children.push(attribute);
        }
        self.dir_content(&mut element)?;
        Ok(element)
    }

    /// An attribute of a direct element constructor: QName S? "=" S? its value. A namespace declaration attribute
    /// becomes a DirNamespace.
    fn dir_attribute(&mut self) -> R<Box<Ast>> {
        let (line, column) = (self.lx().line, self.lx().column);
        let mut attribute = node(AstKind::DirAttribute, line, column);
        attribute.name = self.qname_chars("an attribute name, '>' or '/>'")?;
        self.skip_space_chars();
        if !self.lx().starts_with("=") {
            return Err(self.char_error("expected '=' after the attribute's name"));
        }
        self.lx().skip(1);
        self.skip_space_chars();
        let quote = match self.lx().current() {
            Some(c @ ('"' | '\'')) => c,
            _ => return Err(self.char_error("expected the attribute's value in quotes")),
        };
        self.lx().skip(1);
        let mut text = String::new();
        loop {
            let lexer = self.lx();
            let Some(c) = lexer.current() else {
                return Err(self.char_error("the attribute's value is not closed"));
            };
            if c == quote {
                lexer.skip(1);
                if lexer.current() != Some(quote) {
                    break;
                }
                lexer.skip(1);
                text.push(c);
                continue;
            }
            if !self.common_content(c, &mut text, &mut attribute)? {
                match c {
                    '<' => return Err(self.char_error("'<' is not allowed in an attribute's value")),
                    // Attribute value normalization (XML 1.0 3.3.3): written white space is a space.
                    '\t' | '\n' | '\r' => text.push(' '),
                    _ => text.push(c),
                }
                self.lx().take_char();
            }
        }
        if !text.is_empty() {
            attribute.children.push(characters(&mut text));
        }
        let name = &attribute.name;
        if name.prefix == "xmlns" || (name.prefix.is_empty() && name.local == "xmlns") {
            if attribute.children.iter().any(|part| part.kind == AstKind::Enclosed) {
                let mut e = self.error_at_place(line, column, "a namespace declaration attribute's value may not hold an enclosed expression");
                e.code = "XQST0022".into();
                return Err(e);
            }
            attribute.kind = AstKind::DirNamespace;
            attribute.name.local = if name.prefix.is_empty() { String::new() } else { std::mem::take(&mut attribute.name.local) };
            attribute.name.prefix.clear();
            attribute.text = attribute.children.drain(..).map(|mut part| std::mem::take(&mut part.text)).collect();
        }
        Ok(attribute)
    }

    #[cold]
    #[inline(never)]
    fn error_at_place(&self, line: u32, column: u32, message: &str) -> Box<XPathError> {
        Box::new(Lexer::fail(line, column, message))
    }

    /// The content both an attribute's value and an element's have, at c: "{{", "}}", an enclosed expression
    /// (appended to into, after text so far), a lone '}' (an error) and a reference. False when c is none of them.
    fn common_content(&mut self, c: char, text: &mut String, into: &mut Ast) -> R<bool> {
        let lexer = self.lx();
        match c {
            '{' | '}' if lexer.peek_at(lexer.pos + 1) == Some(c) => {
                lexer.skip(2);
                text.push(c);
            }
            '{' => {
                if !text.is_empty() {
                    into.children.push(characters(text));
                }
                let enclosed = self.enclosed_chars()?;
                into.children.push(enclosed);
            }
            '}' => return Err(self.char_error("'}' must be written '}}' here")),
            '&' => {
                let c = lexer.take_reference().map_err(Box::new)?;
                text.push(c);
            }
            _ => return Ok(false),
        }
        Ok(true)
    }

    /// An enclosed expression at the lexer's '{', read as tokens; the lexer then stands after its '}'.
    fn enclosed_chars(&mut self) -> R<Box<Ast>> {
        let lexer = self.lx();
        let mut enclosed = node(AstKind::Enclosed, lexer.line, lexer.column);
        lexer.skip(1);
        self.tokens_from_here();
        if !self.at_symbol("}", 0) {
            enclosed.children.push(self.expr()?);
        }
        let close = self.expect_symbol("}")?;
        self.chars_from(close, 1);
        Ok(enclosed)
    }

    /// A direct element's content and its end tag. Boundary white space - a run of written white space characters
    /// alone between tags and enclosed expressions - is dropped unless boundary-space preserve was declared (XQuery
    /// 3.1 3.9.1.4); white space from references and CDATA sections is not boundary white space.
    fn dir_content(&mut self, element: &mut Ast) -> R<()> {
        let mut text = String::new();
        let mut boundary = true;
        loop {
            let lexer = self.lx();
            let Some(c) = lexer.current() else {
                return Err(self.char_error(&format!("<{}> is not closed", element.name)));
            };
            if c == '<' && lexer.starts_with("<![CDATA[") {
                lexer.skip(9);
                text += &self.chars_until("]]>", "the CDATA section")?;
                boundary = false;
                continue;
            }
            let enclosed = c == '{' && lexer.peek_at(lexer.pos + 1) != Some('{');
            if c == '<' || enclosed {
                if !text.is_empty() {
                    if boundary && !self.preserve_boundary_space {
                        text.clear();
                    } else {
                        element.children.push(characters(&mut text));
                    }
                }
                boundary = true;
            }
            if c == '<' {
                let lexer = self.lx();
                if lexer.starts_with("</") {
                    lexer.skip(2);
                    let (line, column) = (lexer.line, lexer.column);
                    let name = self.qname_chars("the element's name")?;
                    if name != element.name {
                        let mut e = self.error_at_place(line, column, &format!("the end tag </{name}> does not match the start tag <{}>", element.name));
                        e.code = "XQST0118".into();
                        return Err(e);
                    }
                    self.skip_space_chars();
                    if !self.lx().starts_with(">") {
                        return Err(self.char_error("expected '>' to end the end tag"));
                    }
                    self.lx().skip(1);
                    return Ok(());
                }
                lexer.skip(1);
                let child = self.direct_after_lt()?;
                element.children.push(child);
                continue;
            }
            if self.common_content(c, &mut text, element)? {
                // After an enclosed expression a new run starts; "{{", "}}" and a reference are not boundary space.
                boundary = enclosed;
                continue;
            }
            boundary &= is_space(c);
            text.push(c);
            self.lx().take_char();
        }
    }
}
