//! The XPath 3.1 parser: an expression's text to its syntax tree (XPath 3.1 Appendix A.1). Recursive descent over
//! the token list, with the binary operators read by precedence climbing (one function for all their levels, so a
//! nesting level costs a handful of stack frames, not one per level). A chain of one level is one node. Every way
//! back into a whole expression goes through expr_single, which counts the nesting.

use super::ast::{Ast, AstKind, NodeTest, NodeTestKind, QName, SequenceType, SequenceTypeKind};
use super::lexer::{Lexer, Token, TokenKind, tokenize};
use crate::core::error::{Place, XPathError};
use crate::tree::Axis;

mod xquery;

pub(crate) use xquery::parse_xquery_module;

/// How deeply expressions may stand inside one another (in parentheses, arguments, predicates, constructors, and
/// the bodies of if, for, let, some and every). Deeper is XPST0003, not a crash. A level costs the parser about 0.9KB
/// of stack in a release build (every form of nesting at the limit, a ladder of operators at each level too, reads
/// on 224KB; a test reads them on a thread with 512KB); the deepest expression in the W3C test suite nests 13
/// levels. Keep the recursive functions thin: subtrees and errors travel boxed, leaf work goes out of line.
pub const MAX_NESTING: usize = 256;

const SYNTAX: &str = "XPST0003";

/// Errors travel boxed: a small result keeps every recursive frame small.
type R<T> = Result<T, Box<XPathError>>;

// The binding power of an operator level; a higher one binds tighter (XPath 3.1 section 3, the grammar's order).
const NO_LEVEL: u8 = 0;
const OR: u8 = 1;
const AND: u8 = 2;
const COMPARE: u8 = 3;
const CONCAT: u8 = 4;
const RANGE: u8 = 5;
const ADDITIVE: u8 = 6;
const MULTIPLICATIVE: u8 = 7;
const UNION: u8 = 8;
const INTERSECT_EXCEPT: u8 = 9;
const INSTANCE_OF: u8 = 10;
const TREAT: u8 = 11;
const CASTABLE: u8 = 12;
const CAST: u8 = 13;
const ANY_LEVEL: u8 = 14;

fn describe(t: &Token) -> String {
    match t.kind {
        TokenKind::End => "the end of the expression".into(),
        TokenKind::String => "a string literal".into(),
        _ => format!("'{}'", t.text),
    }
}

fn is_symbol(t: &Token, symbol: &str) -> bool {
    t.kind == TokenKind::Symbol && t.text == symbol
}

/// An unprefixed name spelled keyword.
fn is_keyword(t: &Token, keyword: &str) -> bool {
    t.kind == TokenKind::Name && t.prefix.is_empty() && t.text == keyword
}

fn is_eqname(t: &Token) -> bool {
    matches!(t.kind, TokenKind::Name | TokenKind::BracedName)
}

fn chain_kind(level: u8) -> AstKind {
    match level {
        OR => AstKind::Or,
        AND => AstKind::And,
        CONCAT => AstKind::Concat,
        ADDITIVE => AstKind::Additive,
        MULTIPLICATIVE => AstKind::Multiplicative,
        UNION => AstKind::Union,
        _ => AstKind::IntersectExcept,
    }
}

/// Levels whose operators differ in meaning, so a chain keeps which one stood where.
fn is_mixed(level: u8) -> bool {
    matches!(level, ADDITIVE | MULTIPLICATIVE | INTERSECT_EXCEPT)
}

fn compare_kind(op: &Token) -> AstKind {
    if op.kind == TokenKind::Name {
        return if op.text == "is" { AstKind::NodeCompare } else { AstKind::ValueCompare };
    }
    if op.text == "<<" || op.text == ">>" { AstKind::NodeCompare } else { AstKind::GeneralCompare }
}

/// Names no function may have unprefixed, since the syntax takes them (XPath 3.1 A.3).
pub(super) const RESERVED_FUNCTION_NAMES: &[&str] = &[
    "array",
    "attribute",
    "comment",
    "document-node",
    "element",
    "empty-sequence",
    "function",
    "if",
    "item",
    "map",
    "namespace-node",
    "node",
    "processing-instruction",
    "schema-attribute",
    "schema-element",
    "switch",
    "text",
    "typeswitch",
];

/// The names a KindTest starts with.
const KIND_TEST_NAMES: &[&str] = &[
    "attribute",
    "comment",
    "document-node",
    "element",
    "namespace-node",
    "node",
    "processing-instruction",
    "schema-attribute",
    "schema-element",
    "text",
];

/// The axis called name (XPath 3.1 section 3.3.2.1).
fn axis_named(name: &str) -> Option<Axis> {
    Some(match name {
        "child" => Axis::Child,
        "descendant" => Axis::Descendant,
        "attribute" => Axis::Attribute,
        "self" => Axis::SelfAxis,
        "descendant-or-self" => Axis::DescendantOrSelf,
        "following-sibling" => Axis::FollowingSibling,
        "following" => Axis::Following,
        "namespace" => Axis::Namespace,
        "parent" => Axis::Parent,
        "ancestor" => Axis::Ancestor,
        "preceding-sibling" => Axis::PrecedingSibling,
        "preceding" => Axis::Preceding,
        "ancestor-or-self" => Axis::AncestorOrSelf,
        _ => return None,
    })
}

/// One level of the operator climb: its operand so far, and what may follow it.
struct Climb {
    /// Only operators of this level and tighter belong to it.
    min_level: u8,
    left: Box<Ast>,
    ceiling: u8,
    /// left is a chain being lengthened, of chain_level.
    chaining: bool,
    chain_level: u8,
    /// While it waits: the operator whose right side is being read, and its level.
    op: usize,
    op_level: u8,
}

impl Climb {
    fn new(min_level: u8, left: Box<Ast>) -> Self {
        Self { min_level, left, ceiling: ANY_LEVEL, chaining: false, chain_level: NO_LEVEL, op: 0, op_level: NO_LEVEL }
    }
}

/// How many tokens an XQuery parser keeps read past the current one (the most it looks ahead).
const LOOKAHEAD: usize = 3;

struct Parser<'a> {
    /// Ends with an End token (XPath; XQuery: once the lexer has read that far).
    tokens: Vec<Token>,
    pos: usize,
    /// expr_single and item-type nesting.
    depth: usize,
    /// XQuery: the lexer the tokens come from, read only LOOKAHEAD tokens ahead, so that what is read as
    /// characters (a direct constructor's content) is not cut into tokens first. None for XPath: every token is
    /// read at once.
    lexer: Option<Lexer<'a>>,
    /// XQuery: "declare boundary-space preserve" was read.
    preserve_boundary_space: bool,
}

impl<'a> Parser<'a> {
    fn new(expression: &str) -> Result<Self, XPathError> {
        Ok(Self { tokens: tokenize(expression)?, pos: 0, depth: 0, lexer: None, preserve_boundary_space: false })
    }

    fn run(&mut self) -> R<Box<Ast>> {
        let expression = self.expr()?;
        if self.peek(0).kind != TokenKind::End {
            return Err(self.unexpected(self.pos));
        }
        Ok(expression)
    }

    fn run_sequence_type(&mut self) -> R<SequenceType> {
        let ty = self.sequence_type()?;
        if self.peek(0).kind != TokenKind::End {
            return Err(self.unexpected(self.pos));
        }
        Ok(ty)
    }

    /// One more level of nesting (the caller takes it off again).
    fn enter(&mut self, at: usize) -> R<()> {
        self.depth += 1;
        if self.depth > MAX_NESTING {
            return Err(self.fail(at, "the expression is nested too deeply"));
        }
        Ok(())
    }

    // ---- tokens

    fn peek(&self, ahead: usize) -> &Token {
        &self.tokens[(self.pos + ahead).min(self.tokens.len() - 1)]
    }

    fn tok(&self, i: usize) -> &Token {
        &self.tokens[i]
    }

    /// Takes the current token: its index.
    fn take(&mut self) -> usize {
        let i = self.pos;
        if self.pos + 1 < self.tokens.len() {
            self.pos += 1;
        }
        if self.lexer.is_some() {
            self.fill();
        }
        i
    }

    fn at_symbol(&self, symbol: &str, ahead: usize) -> bool {
        is_symbol(self.peek(ahead), symbol)
    }

    fn at_keyword(&self, keyword: &str, ahead: usize) -> bool {
        is_keyword(self.peek(ahead), keyword)
    }

    fn make(&self, kind: AstKind, at: usize) -> Box<Ast> {
        let t = self.tok(at);
        let mut node = Box::new(Ast::new(kind));
        node.line = t.line;
        node.column = t.column;
        node
    }

    // ---- errors: out of line and building their messages themselves - a string built in a recursive function
    // would enlarge its frame, and so the stack a nesting level costs.

    #[cold]
    #[inline(never)]
    fn error_at(&self, at: usize, message: String) -> Box<XPathError> {
        let t = self.tok(at);
        if t.kind == TokenKind::Error {
            // What the lexer could not read is the error, whatever the parser expected there.
            return Box::new(XPathError::at(t.local.clone(), t.text.clone(), Place { line: t.line, column: t.column }));
        }
        Box::new(XPathError::at(SYNTAX, message, Place { line: t.line, column: t.column }))
    }

    #[cold]
    #[inline(never)]
    fn fail(&self, at: usize, message: &str) -> Box<XPathError> {
        self.error_at(at, message.to_owned())
    }

    #[cold]
    #[inline(never)]
    fn unexpected(&self, at: usize) -> Box<XPathError> {
        self.error_at(at, format!("{} is not expected here", describe(self.tok(at))))
    }

    /// "'<the token>' <what>".
    #[cold]
    #[inline(never)]
    fn fail_about(&self, at: usize, what: &str) -> Box<XPathError> {
        self.error_at(at, format!("'{}' {what}", self.tok(at).text))
    }

    /// "expected <what> but found <the token>"; quoted puts what in quotes (a symbol or a keyword).
    #[cold]
    #[inline(never)]
    fn fail_expected(&self, found: usize, what: &str, quoted: bool) -> Box<XPathError> {
        let found_text = describe(self.tok(found));
        self.error_at(found, if quoted { format!("expected '{what}' but found {found_text}") } else { format!("expected {what} but found {found_text}") })
    }

    fn expect_symbol(&mut self, symbol: &str) -> R<usize> {
        if !self.at_symbol(symbol, 0) {
            return Err(self.fail_expected(self.pos, symbol, true));
        }
        Ok(self.take())
    }

    fn expect_keyword(&mut self, keyword: &str) -> R<usize> {
        if !self.at_keyword(keyword, 0) {
            return Err(self.fail_expected(self.pos, keyword, true));
        }
        Ok(self.take())
    }

    /// Takes the current token, an EQName, into out.
    #[inline(never)]
    fn take_eqname(&mut self, out: &mut QName, what: &str) -> R<()> {
        let t = self.peek(0);
        if !is_eqname(t) {
            return Err(self.fail_expected(self.pos, what, false));
        }
        out.prefix.clone_from(&t.prefix);
        out.uri.clone_from(&t.uri);
        out.local.clone_from(&t.local);
        out.braced = t.kind == TokenKind::BracedName;
        self.take();
        Ok(())
    }

    // ---- Expr and ExprSingle

    /// Expr: ExprSingle ("," ExprSingle)*
    fn expr(&mut self) -> R<Box<Ast>> {
        let start = self.pos;
        let first = self.expr_single()?;
        if !self.at_symbol(",", 0) {
            return Ok(first);
        }
        let mut sequence = self.make(AstKind::Sequence, start);
        sequence.children.push(first);
        while self.at_symbol(",", 0) {
            self.take();
            sequence.children.push(self.expr_single()?);
        }
        Ok(sequence)
    }

    fn expr_single(&mut self) -> R<Box<Ast>> {
        self.enter(self.pos)?;
        let result = self.expr_single_body();
        self.depth -= 1;
        result
    }

    fn expr_single_body(&mut self) -> R<Box<Ast>> {
        if self.lexer.is_some()
            && let Some(expression) = self.xquery_expr_single()
        {
            return expression;
        }
        let t = self.peek(0);
        let bindings = if !self.at_symbol("$", 1) {
            None
        } else if is_keyword(t, "for") {
            Some(AstKind::For)
        } else if is_keyword(t, "some") {
            Some(AstKind::Some)
        } else if is_keyword(t, "every") {
            Some(AstKind::Every)
        } else if is_keyword(t, "let") {
            Some(AstKind::Let)
        } else {
            None
        };
        let conditional = is_keyword(t, "if") && self.at_symbol("(", 1);
        if let Some(kind) = bindings {
            return self.bindings(kind);
        }
        if conditional {
            return self.if_expr();
        }
        self.binary(OR)
    }

    /// for / let / some / every: one or more "$name in E" (let: "$name := E") bindings, then the body after "return"
    /// (some / every: "satisfies"). Each binding becomes a node holding the next one, as the clause is the same as one
    /// nested clause per binding - and so each binding after the first counts one level of nesting, as it would there.
    fn bindings(&mut self, kind: AstKind) -> R<Box<Ast>> {
        self.take(); // the keyword
        let mut bindings = Vec::new();
        loop {
            let dollar = self.expect_symbol("$")?;
            if !bindings.is_empty() {
                self.enter(dollar)?;
            }
            let mut binding = self.make(kind, dollar);
            self.take_eqname(&mut binding.name, "a variable name")?;
            if self.lexer.is_some() {
                // XQuery: some / every may declare a variable's type.
                binding.seq_type = self.type_declaration()?;
            }
            if kind == AstKind::Let {
                self.expect_symbol(":=")?;
            } else {
                self.expect_keyword("in")?;
            }
            binding.children.push(self.expr_single()?);
            bindings.push(binding);
            if !self.at_symbol(",", 0) {
                break;
            }
            self.take();
        }
        self.expect_keyword(if matches!(kind, AstKind::For | AstKind::Let) { "return" } else { "satisfies" })?;
        let mut body = self.expr_single()?;
        self.depth -= bindings.len() - 1;
        while let Some(mut binding) = bindings.pop() {
            binding.children.push(body);
            body = binding;
        }
        Ok(body)
    }

    /// if ( Expr ) then ExprSingle else ExprSingle
    fn if_expr(&mut self) -> R<Box<Ast>> {
        let at = self.take();
        let mut node = self.make(AstKind::If, at);
        self.expect_symbol("(")?;
        node.children.push(self.expr()?);
        self.expect_symbol(")")?;
        self.expect_keyword("then")?;
        node.children.push(self.expr_single()?);
        self.expect_keyword("else")?;
        node.children.push(self.expr_single()?);
        Ok(node)
    }

    // ---- binary operators, and the postfix type operators among them

    /// The level of the operator at the current token, or NO_LEVEL.
    #[inline(never)]
    fn operator_level(&self) -> u8 {
        let t = self.peek(0);
        if t.kind == TokenKind::Symbol {
            return match t.text.as_str() {
                "=" | "!=" | "<" | "<=" | ">" | ">=" | "<<" | ">>" => COMPARE,
                "||" => CONCAT,
                "+" | "-" => ADDITIVE,
                "*" => MULTIPLICATIVE,
                "|" => UNION,
                _ => NO_LEVEL,
            };
        }
        if t.kind != TokenKind::Name || !t.prefix.is_empty() {
            return NO_LEVEL;
        }
        match t.text.as_str() {
            "or" => OR,
            "and" => AND,
            "eq" | "ne" | "lt" | "le" | "gt" | "ge" | "is" => COMPARE,
            "to" => RANGE,
            "div" | "idiv" | "mod" => MULTIPLICATIVE,
            "union" => UNION,
            "intersect" | "except" => INTERSECT_EXCEPT,
            "instance" if self.at_keyword("of", 1) => INSTANCE_OF,
            "treat" if self.at_keyword("as", 1) => TREAT,
            "castable" if self.at_keyword("as", 1) => CASTABLE,
            "cast" if self.at_keyword("as", 1) => CAST,
            _ => NO_LEVEL,
        }
    }

    /// Operators of level min_level and tighter, by precedence climbing. After an operator of some level only operators
    /// of that level (left-associative ones) or looser may follow; after a comparison, a range or a type operator only
    /// looser ones - the grammar allows each of those at most once. The right side of an operator is the operators of
    /// the levels above it: the climb keeps the operands waiting for theirs on a stack of its own (at most one per
    /// level), so a ladder of operators of rising precedence costs the thread's stack nothing.
    fn binary(&mut self, min_level: u8) -> R<Box<Ast>> {
        let mut waiting: Vec<Climb> = Vec::new();
        let mut climb = Climb::new(min_level, self.arrow()?);
        loop {
            let level = self.operator_level();
            if level == NO_LEVEL || level < climb.min_level || level > climb.ceiling {
                // This climb is done: its operand is the right side the one under it waits for, if any.
                let Some(mut under) = waiting.pop() else {
                    return Ok(climb.left);
                };
                self.attach_right(&mut under, climb.left);
                climb = under;
                continue;
            }
            let op = self.take();
            if level >= INSTANCE_OF {
                climb.left = self.type_operator(level, op, climb.left)?;
                climb.chaining = false;
                climb.ceiling = level - 1;
                continue;
            }
            climb.op = op;
            climb.op_level = level;
            waiting.push(climb);
            climb = Climb::new(level + 1, self.arrow()?);
        }
    }

    /// Joins right to the climb that waited for it, at its operator.
    #[inline(never)]
    fn attach_right(&self, climb: &mut Climb, right: Box<Ast>) {
        let (op, level) = (climb.op, climb.op_level);
        if level == COMPARE || level == RANGE {
            let kind = if level == RANGE { AstKind::Range } else { compare_kind(self.tok(op)) };
            let mut node = self.make(kind, op);
            if level == COMPARE {
                node.text.clone_from(&self.tok(op).text);
            }
            let left = std::mem::replace(&mut climb.left, node);
            climb.left.children.push(left);
            climb.left.children.push(right);
            climb.chaining = false;
            climb.ceiling = level - 1;
            return;
        }
        if !climb.chaining || climb.chain_level != level {
            let node = self.make(chain_kind(level), op);
            let left = std::mem::replace(&mut climb.left, node);
            climb.left.children.push(left);
            climb.chaining = true;
            climb.chain_level = level;
        }
        if is_mixed(level) {
            climb.left.ops.push(self.tok(op).text.clone());
        }
        climb.left.children.push(right);
        climb.ceiling = level;
    }

    /// "instance of", "treat as", "castable as" or "cast as" (op, its first word, taken) and its type, after left.
    #[inline(never)]
    fn type_operator(&mut self, level: u8, op: usize, left: Box<Ast>) -> R<Box<Ast>> {
        self.take(); // "of" or "as"
        let kind = match level {
            INSTANCE_OF => AstKind::InstanceOf,
            TREAT => AstKind::TreatAs,
            CASTABLE => AstKind::CastableAs,
            _ => AstKind::CastAs,
        };
        let mut node = self.make(kind, op);
        node.children.push(left);
        node.seq_type = Some(Box::new(if level <= TREAT { self.sequence_type()? } else { self.single_type()? }));
        Ok(node)
    }

    /// ArrowExpr: UnaryExpr ("=>" ArrowFunctionSpecifier ArgumentList)*
    fn arrow(&mut self) -> R<Box<Ast>> {
        let operand = self.unary()?;
        let arrow = if self.at_symbol("=>", 0) { self.arrow_chain(operand)? } else { operand };
        if self.lexer.is_some() { self.transform_with(arrow) } else { Ok(arrow) }
    }

    /// The "=>" calls after an arrow expression's operand.
    #[inline(never)]
    fn arrow_chain(&mut self, operand: Box<Ast>) -> R<Box<Ast>> {
        let mut arrow = self.make(AstKind::Arrow, self.pos);
        arrow.children.push(operand);
        while self.at_symbol("=>", 0) {
            self.take();
            let at = self.pos;
            let t = self.tok(at);
            let mut call = if is_eqname(t) {
                let mut call = self.make(AstKind::FunctionCall, at);
                self.take_eqname(&mut call.name, "a name")?;
                call
            } else if is_symbol(t, "$") || is_symbol(t, "(") {
                let variable = is_symbol(t, "$");
                let mut call = self.make(AstKind::DynamicCall, at);
                call.children.push(if variable { self.var_ref()? } else { self.parenthesized()? });
                call
            } else {
                return Err(self.fail_expected(at, "a function name, a variable or a parenthesized expression after '=>'", false));
            };
            self.arguments(&mut call)?;
            arrow.children.push(call);
        }
        Ok(arrow)
    }

    /// UnaryExpr: ("-" | "+")* ValueExpr. Signs in a row become one: "-" for an odd number of them, else "+".
    fn unary(&mut self) -> R<Box<Ast>> {
        let first = self.pos;
        let mut minus = 0usize;
        let mut signed = false;
        while self.at_symbol("-", 0) || self.at_symbol("+", 0) {
            if self.at_symbol("-", 0) {
                minus += 1;
            }
            self.take();
            signed = true;
        }
        let operand = if self.lexer.is_some() { self.value_expr()? } else { self.simple_map()? };
        if !signed {
            return Ok(operand);
        }
        let mut node = self.make(AstKind::Unary, first);
        node.text = if minus % 2 == 1 { "-" } else { "+" }.to_owned();
        node.children.push(operand);
        Ok(node)
    }

    /// SimpleMapExpr: PathExpr ("!" PathExpr)*
    fn simple_map(&mut self) -> R<Box<Ast>> {
        let first = self.path()?;
        if !self.at_symbol("!", 0) {
            return Ok(first);
        }
        let mut node = self.make(AstKind::SimpleMap, self.pos);
        node.children.push(first);
        while self.at_symbol("!", 0) {
            self.take();
            node.children.push(self.path()?);
        }
        Ok(node)
    }

    // ---- paths

    /// PathExpr: "/" RelativePathExpr? | "//" RelativePathExpr | RelativePathExpr, a RelativePathExpr being StepExpr
    /// (("/" | "//") StepExpr)*. After a leading '/', whatever can start a relative path belongs to it (XPath 3.1
    /// A.1.2, leading-lone-slash): "/ * 5" is "/*" and then a stray 5.
    fn path(&mut self) -> R<Box<Ast>> {
        if self.at_symbol("/", 0) || self.at_symbol("//", 0) {
            return self.rooted_path();
        }
        let start = self.pos;
        let first = self.step_expr()?;
        if !self.at_symbol("/", 0) && !self.at_symbol("//", 0) {
            return Ok(first);
        }
        let mut path = self.make(AstKind::Path, start);
        path.children.push(first);
        self.more_steps(&mut path)?;
        Ok(path)
    }

    /// A path that starts with '/' or '//'.
    #[inline(never)]
    fn rooted_path(&mut self) -> R<Box<Ast>> {
        let start = self.take();
        let root = self.make(AstKind::Root, start);
        let lone = is_symbol(self.tok(start), "/");
        if lone && !self.at_relative_path_start() {
            // XQuery reads "/ <" as a slash before a direct constructor, which a lone slash cannot have (XQuery 3.1
            // A.2.1.2, leading-lone-slash).
            if self.lexer.is_some() && self.at_symbol("<", 0) {
                return Err(self.fail(self.pos, "a lone '/' before '<' must be written (/)"));
            }
            return Ok(root);
        }
        let mut path = self.make(AstKind::Path, start);
        path.children.push(root);
        if !lone {
            path.children.push(self.descendant_or_self_step(start));
        }
        path.children.push(self.step_expr()?);
        self.more_steps(&mut path)?;
        Ok(path)
    }

    /// ("/" StepExpr | "//" StepExpr)*, appended to path.
    #[inline(never)]
    fn more_steps(&mut self, path: &mut Ast) -> R<()> {
        while self.at_symbol("/", 0) || self.at_symbol("//", 0) {
            let slash = self.take();
            if is_symbol(self.tok(slash), "//") {
                path.children.push(self.descendant_or_self_step(slash));
            }
            path.children.push(self.step_expr()?);
        }
        Ok(())
    }

    /// descendant-or-self::node(), what "//" stands for.
    fn descendant_or_self_step(&self, at: usize) -> Box<Ast> {
        let mut step = self.make(AstKind::Step, at);
        step.axis = Axis::DescendantOrSelf;
        step.test = Some(Box::new(NodeTest { kind: NodeTestKind::AnyKind, ..NodeTest::default() }));
        step
    }

    /// An unprefixed kind-test name and "(".
    fn at_kind_test(&self) -> bool {
        let t = self.peek(0);
        t.kind == TokenKind::Name && t.prefix.is_empty() && self.at_symbol("(", 1) && KIND_TEST_NAMES.contains(&t.text.as_str())
    }

    /// True when the current token begins a PrimaryExpr (and so a PostfixExpr), not an AxisStep.
    fn at_primary(&self) -> bool {
        if self.lexer.is_some() && self.at_xquery_primary() {
            return true;
        }
        let t = self.peek(0);
        match t.kind {
            TokenKind::Integer | TokenKind::Decimal | TokenKind::Double | TokenKind::String => true,
            TokenKind::Symbol => matches!(t.text.as_str(), "$" | "(" | "." | "[" | "?"),
            TokenKind::Name | TokenKind::BracedName => {
                if self.at_symbol("#", 1) {
                    return true;
                }
                if self.at_symbol("(", 1) {
                    return !self.at_kind_test();
                }
                self.at_symbol("{", 1) && (is_keyword(t, "map") || is_keyword(t, "array"))
            }
            _ => false,
        }
    }

    /// True when the current token can begin a StepExpr.
    fn at_relative_path_start(&self) -> bool {
        if self.at_primary() {
            return true;
        }
        let t = self.peek(0);
        is_eqname(t) || t.kind == TokenKind::Wildcard || is_symbol(t, "*") || is_symbol(t, "@") || is_symbol(t, "..")
    }

    /// StepExpr: PostfixExpr | AxisStep
    fn step_expr(&mut self) -> R<Box<Ast>> {
        if self.at_primary() {
            return self.postfix();
        }
        self.axis_step()
    }

    /// AxisStep: (axis "::" | "@")? NodeTest, or "..", then predicates. With no axis written it is the child axis - the
    /// attribute axis for an attribute test, the namespace axis for a namespace-node test (XPath 3.1 3.3.5).
    fn axis_step(&mut self) -> R<Box<Ast>> {
        let mut step = self.step_head()?;
        while self.at_symbol("[", 0) {
            step.children.push(self.predicate()?);
        }
        Ok(step)
    }

    /// An axis step without its predicates.
    #[inline(never)]
    fn step_head(&mut self) -> R<Box<Ast>> {
        let at = self.pos;
        let mut step = self.make(AstKind::Step, at);
        let t = self.tok(at);
        if is_symbol(t, "..") {
            self.take();
            step.axis = Axis::Parent;
            step.test = Some(Box::new(NodeTest { kind: NodeTestKind::AnyKind, ..NodeTest::default() }));
        } else if is_symbol(t, "@") {
            self.take();
            step.axis = Axis::Attribute;
            step.test = Some(Box::new(self.node_test()?));
        } else if t.kind == TokenKind::Name && t.prefix.is_empty() && self.at_symbol("::", 1) {
            // XQuery has no namespace axis (XQuery 3.1 3.3.2.1).
            let Some(axis) = axis_named(&t.text).filter(|axis| *axis != Axis::Namespace || self.lexer.is_none()) else {
                return Err(self.fail_about(at, "is not the name of an axis"));
            };
            step.axis = axis;
            step.explicit_axis = true;
            self.take();
            self.take(); // "::"
            step.test = Some(Box::new(self.node_test()?));
        } else {
            let test = self.node_test()?;
            step.axis = match test.kind {
                NodeTestKind::Attribute | NodeTestKind::SchemaAttribute => Axis::Attribute,
                // In XQuery it would be the namespace axis, which XQuery has not (XQuery 3.1 3.3.2.1).
                NodeTestKind::NamespaceNode if self.lexer.is_some() => {
                    let mut e = self.fail(at, "namespace-node() cannot be a step: XQuery has no namespace axis");
                    e.code = "XQST0134".into();
                    return Err(e);
                }
                NodeTestKind::NamespaceNode => Axis::Namespace,
                _ => Axis::Child,
            };
            step.test = Some(Box::new(test));
        }
        Ok(step)
    }

    /// NodeTest: KindTest | EQName | Wildcard ("*", "p:*", "*:l", "Q{u}*").
    #[inline(never)]
    fn node_test(&mut self) -> R<NodeTest> {
        if self.at_kind_test() {
            return self.kind_test();
        }
        let at = self.pos;
        let t = self.tok(at);
        if is_symbol(t, "*") || t.kind == TokenKind::Wildcard {
            let name = QName { prefix: t.prefix.clone(), uri: t.uri.clone(), local: t.local.clone(), braced: t.kind == TokenKind::Wildcard && t.text.starts_with("Q{") };
            self.take();
            return Ok(NodeTest { kind: NodeTestKind::Wildcard, name, ..NodeTest::default() });
        }
        if !is_eqname(t) {
            return Err(self.fail_expected(at, "a name test or a kind test", false));
        }
        let mut test = NodeTest { kind: NodeTestKind::Name, ..NodeTest::default() };
        self.take_eqname(&mut test.name, "a name")?;
        Ok(test)
    }

    /// KindTest (XPath 3.1 section 2.5.5), its name and "(" at the current token.
    #[inline(never)]
    fn kind_test(&mut self) -> R<NodeTest> {
        use NodeTestKind as K;
        let name = self.take();
        let k = self.tok(name).text.clone();
        self.take(); // '('
        let mut test = NodeTest::default();
        match k.as_str() {
            "node" => test.kind = K::AnyKind,
            "text" => test.kind = K::Text,
            "comment" => test.kind = K::Comment,
            "namespace-node" => test.kind = K::NamespaceNode,
            "processing-instruction" => {
                // PITest: "processing-instruction" "(" (NCName | StringLiteral)? ")"
                test.kind = K::Pi;
                let target = self.peek(0);
                if (target.kind == TokenKind::Name && target.prefix.is_empty()) || target.kind == TokenKind::String {
                    let i = self.take();
                    test.pi_target.clone_from(&self.tok(i).text);
                } else if !is_symbol(target, ")") {
                    return Err(self.fail_expected(self.pos, "a name, a string literal or ')'", false));
                }
            }
            "element" | "attribute" => {
                // "(" ((Name | "*") ("," TypeName)?)? ")", an element's type name possibly followed by "?"
                let element = k == "element";
                test.kind = if element { K::Element } else { K::Attribute };
                if !self.at_symbol(")", 0) {
                    test.has_name = true;
                    if self.at_symbol("*", 0) {
                        self.take();
                        test.wildcard_name = true;
                    } else {
                        self.take_eqname(&mut test.name, if element { "an element name or '*'" } else { "an attribute name or '*'" })?;
                    }
                    if self.at_symbol(",", 0) {
                        self.take();
                        test.has_type = true;
                        self.take_eqname(&mut test.type_name, "a type name")?;
                        if element && self.at_symbol("?", 0) {
                            self.take();
                            test.nillable = true;
                        }
                    }
                }
            }
            "schema-element" | "schema-attribute" => {
                let element = k == "schema-element";
                test.kind = if element { K::SchemaElement } else { K::SchemaAttribute };
                test.has_name = true;
                self.take_eqname(&mut test.name, if element { "an element name" } else { "an attribute name" })?;
            }
            _ => {
                // DocumentTest: "document-node" "(" (ElementTest | SchemaElementTest)? ")"
                test.kind = K::Document;
                if !self.at_symbol(")", 0) {
                    if !(self.at_keyword("element", 0) || self.at_keyword("schema-element", 0)) || !self.at_symbol("(", 1) {
                        return Err(self.fail_expected(self.pos, "element(...), schema-element(...) or ')'", false));
                    }
                    test.document_element = Some(Box::new(self.kind_test()?));
                }
            }
        }
        self.expect_symbol(")")?;
        Ok(test)
    }

    /// Predicate: "[" Expr "]"
    fn predicate(&mut self) -> R<Box<Ast>> {
        let at = self.take();
        let mut predicate = self.make(AstKind::Predicate, at);
        predicate.children.push(self.expr()?);
        self.expect_symbol("]")?;
        Ok(predicate)
    }

    /// PostfixExpr: PrimaryExpr (Predicate | ArgumentList | Lookup)*
    fn postfix(&mut self) -> R<Box<Ast>> {
        let start = self.pos;
        let primary = self.primary()?;
        if !self.at_symbol("[", 0) && !self.at_symbol("(", 0) && !self.at_symbol("?", 0) {
            return Ok(primary);
        }
        self.postfix_chain(primary, start)
    }

    /// The predicates, argument lists and lookups after a primary expression that starts at start.
    #[inline(never)]
    fn postfix_chain(&mut self, primary: Box<Ast>, start: usize) -> R<Box<Ast>> {
        let mut node = self.make(AstKind::Postfix, start);
        node.children.push(primary);
        loop {
            if self.at_symbol("[", 0) {
                node.children.push(self.predicate()?);
            } else if self.at_symbol("(", 0) {
                let mut arguments = self.make(AstKind::Arguments, self.pos);
                self.arguments(&mut arguments)?;
                node.children.push(arguments);
            } else if self.at_symbol("?", 0) {
                let at = self.take();
                let mut lookup = self.make(AstKind::Lookup, at);
                self.key_specifier(&mut lookup)?;
                node.children.push(lookup);
            } else {
                return Ok(node);
            }
        }
    }

    /// ArgumentList: "(" (Argument ("," Argument)*)? ")", appended to call's children. A lone "?" is a placeholder.
    fn arguments(&mut self, call: &mut Ast) -> R<()> {
        self.expect_symbol("(")?;
        if self.at_symbol(")", 0) {
            self.take();
            return Ok(());
        }
        loop {
            if self.at_symbol("?", 0) && (self.at_symbol(",", 1) || self.at_symbol(")", 1)) {
                let at = self.take();
                call.children.push(self.make(AstKind::Placeholder, at));
            } else {
                call.children.push(self.expr_single()?);
            }
            if !self.at_symbol(",", 0) {
                break;
            }
            self.take();
        }
        self.expect_symbol(")")?;
        Ok(())
    }

    /// KeySpecifier: NCName | IntegerLiteral | ParenthesizedExpr | "*"
    fn key_specifier(&mut self, lookup: &mut Ast) -> R<()> {
        let k = self.peek(0);
        if (k.kind == TokenKind::Name && k.prefix.is_empty()) || k.kind == TokenKind::Integer || is_symbol(k, "*") {
            let i = self.take();
            lookup.text.clone_from(&self.tok(i).text);
            return Ok(());
        }
        if is_symbol(k, "(") {
            lookup.children.push(self.parenthesized()?);
            return Ok(());
        }
        Err(self.fail_expected(self.pos, "a name, an integer, '*' or a parenthesized expression after '?'", false))
    }

    // ---- primary expressions

    fn primary(&mut self) -> R<Box<Ast>> {
        if self.lexer.is_some() && self.at_xquery_primary() {
            return self.xquery_primary();
        }
        let at = self.pos;
        let t = self.tok(at);
        match t.kind {
            TokenKind::Integer | TokenKind::Decimal | TokenKind::Double | TokenKind::String => self.literal(),
            TokenKind::Symbol => {
                let symbol = if t.text.len() == 1 { t.text.as_bytes()[0] } else { 0 };
                match symbol {
                    b'$' => self.var_ref(),
                    b'(' => self.parenthesized(),
                    b'.' => {
                        self.take();
                        Ok(self.make(AstKind::ContextItem, at))
                    }
                    b'[' => self.square_array(),
                    b'?' => self.unary_lookup(),
                    _ => Err(self.unexpected(at)),
                }
            }
            TokenKind::Name | TokenKind::BracedName => {
                let function = is_keyword(t, "function") && self.at_symbol("(", 1);
                let map = is_keyword(t, "map") && self.at_symbol("{", 1);
                let array = is_keyword(t, "array") && self.at_symbol("{", 1);
                // A function call or reference may not use these names unprefixed (XPath 3.1 A.1.2, reserved-function-names).
                let reserved = t.kind == TokenKind::Name && t.prefix.is_empty() && RESERVED_FUNCTION_NAMES.contains(&t.text.as_str());
                if function {
                    self.inline_function()
                } else if map {
                    self.map()
                } else if array {
                    self.curly_array()
                } else if reserved {
                    Err(self.fail_about(at, "is a reserved name: a function of that name needs a prefix"))
                } else if self.at_symbol("#", 1) {
                    self.function_ref()
                } else {
                    self.function_call()
                }
            }
            _ => Err(self.unexpected(at)),
        }
    }

    /// A numeric or string literal.
    #[inline(never)]
    fn literal(&mut self) -> R<Box<Ast>> {
        let at = self.take();
        let kind = match self.tok(at).kind {
            TokenKind::Integer => AstKind::Integer,
            TokenKind::Decimal => AstKind::Decimal,
            TokenKind::Double => AstKind::Double,
            _ => AstKind::String,
        };
        let mut literal = self.make(kind, at);
        literal.text.clone_from(&self.tok(at).text);
        Ok(literal)
    }

    /// UnaryLookup: "?" KeySpecifier
    #[inline(never)]
    fn unary_lookup(&mut self) -> R<Box<Ast>> {
        let at = self.take();
        let mut lookup = self.make(AstKind::UnaryLookup, at);
        self.key_specifier(&mut lookup)?;
        Ok(lookup)
    }

    /// VarRef: "$" EQName
    #[inline(never)]
    fn var_ref(&mut self) -> R<Box<Ast>> {
        let at = self.take();
        let mut var = self.make(AstKind::VarRef, at);
        self.take_eqname(&mut var.name, "a variable name")?;
        Ok(var)
    }

    /// ParenthesizedExpr: "(" Expr? ")" - the expression itself, or Empty.
    fn parenthesized(&mut self) -> R<Box<Ast>> {
        let open = self.take();
        if self.at_symbol(")", 0) {
            self.take();
            return Ok(self.make(AstKind::Empty, open));
        }
        let mut inner = self.expr()?;
        self.expect_symbol(")")?;
        inner.parenthesized = true;
        Ok(inner)
    }

    /// EQName ArgumentList
    #[inline(never)]
    fn function_call(&mut self) -> R<Box<Ast>> {
        let mut call = self.make(AstKind::FunctionCall, self.pos);
        self.take_eqname(&mut call.name, "a name")?;
        self.arguments(&mut call)?;
        Ok(call)
    }

    /// NamedFunctionRef: EQName "#" IntegerLiteral
    #[inline(never)]
    fn function_ref(&mut self) -> R<Box<Ast>> {
        let mut reference = self.make(AstKind::NamedFunctionRef, self.pos);
        self.take_eqname(&mut reference.name, "a name")?;
        self.take(); // '#'
        if self.peek(0).kind != TokenKind::Integer {
            return Err(self.fail_expected(self.pos, "the arity (an integer) after '#'", false));
        }
        let arity = self.take();
        reference.text.clone_from(&self.tok(arity).text);
        Ok(reference)
    }

    /// InlineFunctionExpr: "function" "(" ParamList? ")" ("as" SequenceType)? FunctionBody
    #[inline(never)]
    fn inline_function(&mut self) -> R<Box<Ast>> {
        let at = self.take();
        let mut function = self.make(AstKind::InlineFunction, at);
        self.signature(&mut function)?;
        let open = self.expect_symbol("{")?;
        if self.at_symbol("}", 0) {
            function.children.push(self.make(AstKind::Empty, open));
        } else {
            function.children.push(self.expr()?);
        }
        self.expect_symbol("}")?;
        Ok(function)
    }

    /// "(" ParamList? ")" ("as" SequenceType)? of an inline function: its Param children and its result type.
    #[inline(never)]
    fn signature(&mut self, function: &mut Ast) -> R<()> {
        self.expect_symbol("(")?;
        if !self.at_symbol(")", 0) {
            loop {
                let dollar = self.expect_symbol("$")?;
                let mut param = self.make(AstKind::Param, dollar);
                self.take_eqname(&mut param.name, "a parameter name")?;
                if self.at_keyword("as", 0) {
                    self.take();
                    param.seq_type = Some(Box::new(self.sequence_type()?));
                }
                function.children.push(param);
                if !self.at_symbol(",", 0) {
                    break;
                }
                self.take();
            }
        }
        self.expect_symbol(")")?;
        if self.at_keyword("as", 0) {
            self.take();
            function.seq_type = Some(Box::new(self.sequence_type()?));
        }
        Ok(())
    }

    /// MapConstructor: "map" "{" (ExprSingle ":" ExprSingle ("," ExprSingle ":" ExprSingle)*)? "}"
    #[inline(never)]
    fn map(&mut self) -> R<Box<Ast>> {
        let at = self.take();
        let mut map = self.make(AstKind::MapConstructor, at);
        self.expect_symbol("{")?;
        if !self.at_symbol("}", 0) {
            loop {
                let mut entry = self.make(AstKind::MapEntry, self.pos);
                entry.children.push(self.expr_single()?);
                self.expect_symbol(":")?;
                entry.children.push(self.expr_single()?);
                map.children.push(entry);
                if !self.at_symbol(",", 0) {
                    break;
                }
                self.take();
            }
        }
        self.expect_symbol("}")?;
        Ok(map)
    }

    /// SquareArrayConstructor: "[" (ExprSingle ("," ExprSingle)*)? "]"
    #[inline(never)]
    fn square_array(&mut self) -> R<Box<Ast>> {
        let at = self.take();
        let mut array = self.make(AstKind::SquareArray, at);
        if !self.at_symbol("]", 0) {
            loop {
                array.children.push(self.expr_single()?);
                if !self.at_symbol(",", 0) {
                    break;
                }
                self.take();
            }
        }
        self.expect_symbol("]")?;
        Ok(array)
    }

    /// CurlyArrayConstructor: "array" "{" Expr? "}"
    #[inline(never)]
    fn curly_array(&mut self) -> R<Box<Ast>> {
        let at = self.take();
        let mut array = self.make(AstKind::CurlyArray, at);
        self.expect_symbol("{")?;
        if !self.at_symbol("}", 0) {
            array.children.push(self.expr()?);
        }
        self.expect_symbol("}")?;
        Ok(array)
    }

    // ---- types

    /// SequenceType: "empty-sequence" "(" ")" | ItemType OccurrenceIndicator?. A '?', '*' or '+' right after the item
    /// type is always its occurrence indicator (XPath 3.1 A.1.2, occurrence-indicators).
    fn sequence_type(&mut self) -> R<SequenceType> {
        if self.at_keyword("empty-sequence", 0) && self.at_symbol("(", 1) {
            self.take();
            self.take();
            self.expect_symbol(")")?;
            return Ok(SequenceType { kind: SequenceTypeKind::EmptySequence, ..SequenceType::default() });
        }
        let mut ty = self.item_type()?;
        if self.at_symbol("?", 0) || self.at_symbol("*", 0) || self.at_symbol("+", 0) {
            let i = self.take();
            ty.occurrence = self.tok(i).text.chars().next();
        }
        Ok(ty)
    }

    /// ItemType (XPath 3.1 section 2.5.4): a kind test, item(), function(*), function(T, ...) as T, map(*), map(K, T),
    /// array(*), array(T), an atomic or union type name, or an item type in parentheses. Function, map and array
    /// types hold sequence types, so it counts as a nesting level.
    fn item_type(&mut self) -> R<SequenceType> {
        self.enter(self.pos)?;
        let result = self.item_type_body();
        self.depth -= 1;
        result
    }

    #[inline(never)]
    fn item_type_body(&mut self) -> R<SequenceType> {
        use SequenceTypeKind as K;
        let mut ty = SequenceType::default();
        if self.at_kind_test() {
            ty.kind = K::KindTest;
            ty.kind_test = Some(Box::new(self.kind_test()?));
            return Ok(ty);
        }
        if self.lexer.is_some() && self.at_symbol("%", 0) {
            while self.at_symbol("%", 0) {
                let annotation = self.annotation()?;
                ty.annotations.push(annotation.name.clone());
            }
            if !self.at_keyword("function", 0) || !self.at_symbol("(", 1) {
                return Err(self.fail_expected(self.pos, "function", true));
            }
        }
        let t = self.peek(0);
        let named = (self.at_symbol("(", 1) && t.kind == TokenKind::Name && t.prefix.is_empty() && matches!(t.text.as_str(), "item" | "function" | "map" | "array"))
            .then(|| t.text.clone());
        if let Some(k) = named {
            self.take();
            self.take(); // '('
            if k == "item" {
                self.expect_symbol(")")?;
                ty.kind = K::Item;
                return Ok(ty);
            }
            if self.at_symbol("*", 0) {
                self.take();
                self.expect_symbol(")")?;
                ty.kind = match k.as_str() {
                    "function" => K::AnyFunction,
                    "map" => K::AnyMap,
                    _ => K::AnyArray,
                };
                return Ok(ty);
            }
            if k == "function" {
                ty.kind = K::TypedFunction;
                if !self.at_symbol(")", 0) {
                    loop {
                        ty.params.push(self.sequence_type()?);
                        if !self.at_symbol(",", 0) {
                            break;
                        }
                        self.take();
                    }
                }
                self.expect_symbol(")")?;
                self.expect_keyword("as")?;
                ty.result = Some(Box::new(self.sequence_type()?));
                return Ok(ty);
            }
            if k == "map" {
                ty.kind = K::TypedMap;
                self.take_eqname(&mut ty.atomic, "an atomic type name")?;
                self.expect_symbol(",")?;
                ty.params.push(self.sequence_type()?);
                self.expect_symbol(")")?;
                return Ok(ty);
            }
            ty.kind = K::TypedArray;
            ty.params.push(self.sequence_type()?);
            self.expect_symbol(")")?;
            return Ok(ty);
        }
        if self.at_symbol("(", 0) {
            self.take();
            let mut inner = self.item_type()?;
            self.expect_symbol(")")?;
            inner.parenthesized = true;
            return Ok(inner);
        }
        ty.kind = K::Atomic;
        self.take_eqname(&mut ty.atomic, "a sequence type")?;
        Ok(ty)
    }

    /// SingleType: SimpleTypeName "?"?
    #[inline(never)]
    fn single_type(&mut self) -> R<SequenceType> {
        let mut ty = SequenceType { kind: SequenceTypeKind::Atomic, ..SequenceType::default() };
        self.take_eqname(&mut ty.atomic, "a type name")?;
        if self.at_symbol("?", 0) {
            self.take();
            ty.occurrence = Some('?');
        }
        Ok(ty)
    }
}

/// The syntax tree of an XPath 3.1 expression; XPST0003 when it is not one.
pub fn parse_xpath(expression: &str) -> Result<Box<Ast>, XPathError> {
    Parser::new(expression)?.run().map_err(|e| *e)
}

/// A SequenceType on its own ("xs:integer?", "element(a)*"); XPST0003 when text is not one.
pub fn parse_sequence_type(text: &str) -> Result<SequenceType, XPathError> {
    Parser::new(text)?.run_sequence_type().map_err(|e| *e)
}
