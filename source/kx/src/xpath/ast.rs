//! The syntax tree of an XPath 3.1 expression (or an XQuery 3.1 one: the kinds after DynamicCall) as the parser
//! builds it. Names are kept as written (their prefixes are
//! resolved by static analysis). A chain of operators of one precedence level is one node, so the tree is never
//! deeper than the expression's nesting - except for the bindings of for / let / some / every, which become nested
//! single ones; what the grammar only spells is not kept (parentheses). Freeing and dumping a tree never recurse.

use std::fmt;

use crate::tree::Axis;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct QName {
    pub prefix: String,
    /// A braced name's.
    pub uri: String,
    pub local: String,
    /// Written Q{uri}local.
    pub braced: bool,
}

/// "local", "prefix:local" or "Q{uri}local".
impl fmt::Display for QName {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.braced {
            write!(f, "Q{{{}}}{}", self.uri, self.local)
        } else if !self.prefix.is_empty() {
            write!(f, "{}:{}", self.prefix, self.local)
        } else {
            f.write_str(&self.local)
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum NodeTestKind {
    /// name
    #[default]
    Name,
    /// "*", or name holds the known part: prefix ("p:*"), local ("*:l"), or braced uri ("Q{u}*").
    Wildcard,
    /// node()
    AnyKind,
    /// document-node(), with document_element when it names an element test.
    Document,
    /// element(), element(*), element(name), element(name-or-*, type), element(..., type?)
    Element,
    /// attribute(), attribute(*), attribute(name), attribute(name-or-*, type)
    Attribute,
    SchemaElement,
    SchemaAttribute,
    /// processing-instruction(), with pi_target when one is named.
    Pi,
    Comment,
    Text,
    NamespaceNode,
}

/// A NameTest or a KindTest (XPath 3.1 sections 3.3.2.1 and 2.5.5).
#[derive(Clone, Debug, Default)]
pub struct NodeTest {
    pub kind: NodeTestKind,
    pub name: QName,
    /// Element / Attribute: a name or '*' was written.
    pub has_name: bool,
    /// Element / Attribute: it was '*'.
    pub wildcard_name: bool,
    /// Element / Attribute: a type name was written.
    pub has_type: bool,
    pub type_name: QName,
    /// Element: the type name had '?'.
    pub nillable: bool,
    /// As written: an NCName, or a string literal's value.
    pub pi_target: String,
    pub document_element: Option<Box<NodeTest>>,
}

/// The test as XPath writes it: "p:*", "element(a, xs:string?)", "document-node(element(r))".
impl fmt::Display for NodeTest {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        use NodeTestKind as K;
        match self.kind {
            K::Name => write!(f, "{}", self.name),
            K::Wildcard => {
                if self.name.braced {
                    write!(f, "Q{{{}}}*", self.name.uri)
                } else if !self.name.prefix.is_empty() {
                    write!(f, "{}:*", self.name.prefix)
                } else if !self.name.local.is_empty() {
                    write!(f, "*:{}", self.name.local)
                } else {
                    f.write_str("*")
                }
            }
            K::AnyKind => f.write_str("node()"),
            K::Document => match &self.document_element {
                Some(e) => write!(f, "document-node({e})"),
                None => f.write_str("document-node()"),
            },
            K::Element | K::Attribute => {
                f.write_str(if self.kind == K::Element { "element(" } else { "attribute(" })?;
                if self.has_name {
                    if self.wildcard_name {
                        f.write_str("*")?;
                    } else {
                        write!(f, "{}", self.name)?;
                    }
                }
                if self.has_type {
                    write!(f, ", {}{}", self.type_name, if self.nillable { "?" } else { "" })?;
                }
                f.write_str(")")
            }
            K::SchemaElement => write!(f, "schema-element({})", self.name),
            K::SchemaAttribute => write!(f, "schema-attribute({})", self.name),
            K::Pi => write!(f, "processing-instruction({})", self.pi_target),
            K::Comment => f.write_str("comment()"),
            K::Text => f.write_str("text()"),
            K::NamespaceNode => f.write_str("namespace-node()"),
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SequenceTypeKind {
    EmptySequence,
    /// item()
    #[default]
    Item,
    /// kind_test
    KindTest,
    /// atomic (an atomic or union type name)
    Atomic,
    /// function(*)
    AnyFunction,
    /// function(params...) as result
    TypedFunction,
    /// map(*)
    AnyMap,
    /// map(atomic, params[0])
    TypedMap,
    /// array(*)
    AnyArray,
    /// array(params[0])
    TypedArray,
}

#[derive(Clone, Debug, Default)]
pub struct SequenceType {
    pub kind: SequenceTypeKind,
    pub kind_test: Option<Box<NodeTest>>,
    pub atomic: QName,
    pub params: Vec<SequenceType>,
    pub result: Option<Box<SequenceType>>,
    /// The item type was written in parentheses.
    pub parenthesized: bool,
    /// None (exactly one), '?', '*' or '+'.
    pub occurrence: Option<char>,
    /// XQuery: the names of a function test's annotations (they assert nothing here, XQuery 3.1 2.5.5.7).
    pub annotations: Vec<QName>,
}

/// The type as XPath writes it: "xs:integer?", "item()*", "(function() as xs:int)?".
impl fmt::Display for SequenceType {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        use SequenceTypeKind as K;
        let unknown = || "?".to_owned();
        let s = match self.kind {
            K::EmptySequence => return f.write_str("empty-sequence()"),
            K::Item => "item()".to_owned(),
            K::KindTest => self.kind_test.as_ref().map_or_else(unknown, |t| t.to_string()),
            K::Atomic => self.atomic.to_string(),
            K::AnyFunction => "function(*)".to_owned(),
            K::TypedFunction => format!(
                "function({}) as {}",
                self.params.iter().map(ToString::to_string).collect::<Vec<_>>().join(", "),
                self.result.as_ref().map_or_else(unknown, |r| r.to_string())
            ),
            K::AnyMap => "map(*)".to_owned(),
            K::TypedMap => format!("map({}, {})", self.atomic, self.params.first().map_or_else(unknown, ToString::to_string)),
            K::AnyArray => "array(*)".to_owned(),
            K::TypedArray => format!("array({})", self.params.first().map_or_else(unknown, ToString::to_string)),
        };
        if self.parenthesized {
            write!(f, "({s})")?;
        } else {
            f.write_str(&s)?;
        }
        if let Some(o) = self.occurrence {
            write!(f, "{o}")?;
        }
        Ok(())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AstKind {
    // primaries
    /// text: as written
    Integer,
    /// text: as written
    Decimal,
    /// text: as written
    Double,
    /// text: the value
    String,
    /// name
    VarRef,
    /// .
    ContextItem,
    /// ()
    Empty,
    /// name; children: the arguments
    FunctionCall,
    /// ? as an argument
    Placeholder,
    /// name; text: the arity
    NamedFunctionRef,
    /// children: Param..., then the body; seq_type: the declared result type, if any
    InlineFunction,
    /// name; seq_type, if declared
    Param,
    /// children: MapEntry...
    MapConstructor,
    /// children: key, value
    MapEntry,
    /// children: the members
    SquareArray,
    /// children: the expression, if any
    CurlyArray,
    /// text: the key (an NCName, an integer or "*"), or children[0]: the key expression
    UnaryLookup,
    // postfix
    /// children: the primary, then Predicate / Arguments / Lookup in order
    Postfix,
    /// children: the expression
    Predicate,
    /// children: the arguments
    Arguments,
    /// as UnaryLookup
    Lookup,
    // paths
    /// children: the steps, joined by '/' ("//" is already a descendant-or-self::node() step)
    Path,
    /// a leading '/': the root of the tree the context node is in
    Root,
    /// axis, test; children: Predicate...
    Step,
    // operators
    /// children: two or more
    Sequence,
    /// name: the variable; children: the sequence, the return expression
    For,
    /// name; children: the value, the return expression
    Let,
    /// name; children: the sequence, the test
    Some,
    /// name; children: the sequence, the test
    Every,
    /// children: condition, then, else
    If,
    /// children: two or more
    Or,
    /// children: two or more
    And,
    /// text: = != < <= > >=; children: two
    GeneralCompare,
    /// text: eq ne lt le gt ge; children: two
    ValueCompare,
    /// text: is << >>; children: two
    NodeCompare,
    /// || ; children: two or more
    Concat,
    /// to ; children: two
    Range,
    /// children: two or more; ops[i] ("+" or "-") stands before children[i + 1]
    Additive,
    /// as Additive with "*", "div", "idiv", "mod"
    Multiplicative,
    /// children: two or more
    Union,
    /// as Additive with "intersect", "except"
    IntersectExcept,
    /// children: the operand; seq_type
    InstanceOf,
    /// children: the operand; seq_type
    TreatAs,
    /// children: the operand; seq_type (atomic, occurrence none or '?')
    CastableAs,
    /// children: the operand; seq_type (atomic, occurrence none or '?')
    CastAs,
    /// children: the operand, then FunctionCall / DynamicCall without it, in order
    Arrow,
    /// text: "-" or "+"; children: the operand
    Unary,
    /// ! ; children: two or more
    SimpleMap,
    /// in an Arrow: children: the function expression, then the arguments
    DynamicCall,
    // XQuery (XQuery 3.1 Appendix A.1); an InlineFunction may start with Annotation children
    /// %name: children: its literals
    Annotation,
    /// children: the clauses (the first a ForBinding, Window or LetBinding), then the return expression
    Flwor,
    /// name; seq_type, if declared; text: "allowing empty" if written; children: the sequence, then a Param (the
    /// positional variable) if "at" was written
    ForBinding,
    /// name; seq_type, if declared; children: the value
    LetBinding,
    /// text: "tumbling" or "sliding"; name; seq_type, if declared; children: the sequence, WindowStart, WindowEnd
    /// if written
    Window,
    /// children: WindowVar..., then the condition
    WindowStart,
    /// text: "only" if written; as WindowStart
    WindowEnd,
    /// text: "current", "at", "previous" or "next"; name
    WindowVar,
    /// children: the condition
    Where,
    /// name
    Count,
    /// children: GroupingSpec...
    GroupBy,
    /// name; seq_type, if declared; text: the collation URI, if written; children: the value, if written
    GroupingSpec,
    /// text: "stable" if written; children: OrderSpec...
    OrderBy,
    /// children: the key; ops: "ascending" or "descending", "empty greatest" or "empty least", as written; text: the
    /// collation URI, if written
    OrderSpec,
    /// children: the operand, SwitchCase..., then the default
    Switch,
    /// children: the case operands, then the return expression
    SwitchCase,
    /// children: the operand, then TypeswitchCase... (the last one the default)
    Typeswitch,
    /// name: the variable, if any; children: TypeAlt... (none for the default), then the return expression
    TypeswitchCase,
    /// seq_type
    TypeAlt,
    /// children: the try expression (Empty if none), then Catch...
    TryCatch,
    /// children: CatchName..., then the handler (Empty if none)
    Catch,
    /// test: the name test
    CatchName,
    /// children: Pragma..., then the expression, if written
    Extension,
    /// name; text: its contents
    Pragma,
    /// text: "lax", "strict", "type" or "" (none written); name: the type, for "type"; children: the expression
    Validate,
    /// text: "ordered" or "unordered"; children: the expression, if any
    Ordered,
    /// name; children: DirNamespace... and DirAttribute... as written, then the content: String (its characters),
    /// DirElement, DirComment, DirPi and Enclosed
    DirElement,
    /// name.local: the prefix ("" for xmlns); text: the namespace URI
    DirNamespace,
    /// name; children: the value's parts: String and Enclosed
    DirAttribute,
    /// text
    DirComment,
    /// name.local: the target; text
    DirPi,
    /// { Expr? }: children: the expression, if any
    Enclosed,
    /// children: the content, if any
    CompDocument,
    /// name, or (name empty) the name expression as the first child; then the content, if any
    CompElement,
    /// as CompElement
    CompAttribute,
    /// name.local: the prefix, or (empty) the prefix expression as the first child; then the URI expression, if any
    CompNamespace,
    /// children: the content, if any
    CompText,
    /// children: the content, if any
    CompComment,
    /// name.local: the target, or (empty) the target expression as the first child; then the content, if any
    CompPi,
    /// children: String (characters) and Enclosed (interpolations)
    StringConstructor,
    // XQuery Update Facility 3.0 (section 5)
    /// text: "into", "first", "last", "before" or "after"; children: the source, then the target
    Insert,
    /// children: the target
    Delete,
    /// text: "value" for replace value of node; children: the target, then the replacement
    Replace,
    /// children: the target, then the new name
    Rename,
    /// children: LetBinding... (the copies), then the modify expression, then the return expression
    CopyModify,
    /// children: the operand, then the update, if written
    TransformWith,
    /// invoke updating: children: the function expression, then the arguments
    InvokeUpdating,
}

#[derive(Debug)]
pub struct Ast {
    pub kind: AstKind,
    pub text: String,
    pub name: QName,
    /// Boxed, as the parser builds them: a subtree moves as a pointer, which keeps the parser's frames small.
    #[allow(clippy::vec_box)]
    pub children: Vec<Box<Ast>>,
    pub ops: Vec<String>,
    pub axis: Axis,
    /// A step whose axis is written out (child::x), not implied by the abbreviated syntax (x, @x, ..): XSLT patterns
    /// tell them apart (section 5.5.3).
    pub explicit_axis: bool,
    /// Written in parentheses, which the tree does not otherwise show: XSLT patterns tell a/(key('k', 1)) from
    /// a/key('k', 1) (section 5.5.2).
    pub parenthesized: bool,
    pub test: Option<Box<NodeTest>>,
    pub seq_type: Option<Box<SequenceType>>,
    /// Where it is in the expression: its first token, an operator's own token for an operator node (1-based, the
    /// column counting code points).
    pub line: u32,
    pub column: u32,
}

impl Ast {
    pub fn new(kind: AstKind) -> Self {
        Self { kind, text: String::new(), name: QName::default(), children: Vec::new(), ops: Vec::new(), axis: Axis::Child, explicit_axis: false, parenthesized: false, test: None, seq_type: None, line: 0, column: 0 }
    }
}

impl Drop for Ast {
    /// Not recursive: children are taken apart from a list of our own, so no tree is too deep to free.
    fn drop(&mut self) {
        let mut pending = std::mem::take(&mut self.children);
        while let Some(mut node) = pending.pop() {
            pending.append(&mut node.children);
        }
    }
}

fn axis_name(axis: Axis) -> &'static str {
    match axis {
        Axis::Child => "child",
        Axis::Descendant => "descendant",
        Axis::DescendantOrSelf => "descendant-or-self",
        Axis::Parent => "parent",
        Axis::Ancestor => "ancestor",
        Axis::AncestorOrSelf => "ancestor-or-self",
        Axis::FollowingSibling => "following-sibling",
        Axis::PrecedingSibling => "preceding-sibling",
        Axis::Following => "following",
        Axis::Preceding => "preceding",
        Axis::Attribute => "attribute",
        Axis::Namespace => "namespace",
        Axis::SelfAxis => "self",
        Axis::Top => "top",
        Axis::AttributeTop => "attribute-top",
        Axis::NamespaceTop => "namespace-top",
    }
}

fn quoted(value: &str) -> String {
    let mut s = String::with_capacity(value.len() + 2);
    s.push('"');
    for c in value.chars() {
        if c == '"' || c == '\\' {
            s.push('\\');
        }
        s.push(c);
    }
    s.push('"');
    s
}

/// What follows the opening parenthesis: the node's name and its own fields.
fn head(a: &Ast) -> String {
    use AstKind as K;
    match a.kind {
        K::Integer => format!("integer {}", a.text),
        K::Decimal => format!("decimal {}", a.text),
        K::Double => format!("double {}", a.text),
        K::String => format!("string {}", quoted(&a.text)),
        K::VarRef => format!("var {}", a.name),
        K::ContextItem => "context".into(),
        K::Empty => "empty".into(),
        K::FunctionCall => format!("call {}", a.name),
        K::Placeholder => "placeholder".into(),
        K::NamedFunctionRef => format!("ref {} {}", a.name, a.text),
        K::InlineFunction => "function".into(),
        K::Param => match &a.seq_type {
            Some(t) => format!("param {} {t}", a.name),
            None => format!("param {}", a.name),
        },
        K::MapConstructor => "map".into(),
        K::MapEntry => "entry".into(),
        K::SquareArray => "square-array".into(),
        K::CurlyArray => "curly-array".into(),
        K::UnaryLookup => if a.children.is_empty() { format!("unary-lookup {}", a.text) } else { "unary-lookup".into() },
        K::Postfix => "postfix".into(),
        K::Predicate => "predicate".into(),
        K::Arguments => "arguments".into(),
        K::Lookup => if a.children.is_empty() { format!("lookup {}", a.text) } else { "lookup".into() },
        K::Path => "path".into(),
        K::Root => "root".into(),
        K::Step => format!("step {}::{}", axis_name(a.axis), a.test.as_ref().map_or_else(|| "?".to_owned(), |t| t.to_string())),
        K::Sequence => "sequence".into(),
        K::For => format!("for {}", a.name),
        K::Let => format!("let {}", a.name),
        K::Some => format!("some {}", a.name),
        K::Every => format!("every {}", a.name),
        K::If => "if".into(),
        K::Or => "or".into(),
        K::And => "and".into(),
        K::GeneralCompare | K::ValueCompare | K::NodeCompare => a.text.clone(),
        K::Concat => "concat".into(),
        K::Range => "range".into(),
        K::Additive => "additive".into(),
        K::Multiplicative => "multiplicative".into(),
        K::Union => "union".into(),
        K::IntersectExcept => "intersect-except".into(),
        K::InstanceOf => "instance-of".into(),
        K::TreatAs => "treat-as".into(),
        K::CastableAs => "castable-as".into(),
        K::CastAs => "cast-as".into(),
        K::Arrow => "arrow".into(),
        K::Unary => if a.text == "-" { "minus".into() } else { "plus".into() },
        K::SimpleMap => "simple-map".into(),
        K::DynamicCall => "dynamic-call".into(),
        K::Annotation => format!("%{}", a.name),
        K::Flwor => "flwor".into(),
        K::ForBinding | K::LetBinding | K::GroupingSpec => {
            let word = match a.kind {
                K::ForBinding => "for",
                K::LetBinding => "let",
                _ => "group",
            };
            let mut h = format!("{word} {}", a.name);
            if let Some(t) = &a.seq_type {
                h += &format!(" as {t}");
            }
            if !a.text.is_empty() {
                h += &format!(" {}", if a.kind == K::GroupingSpec { quoted(&a.text) } else { a.text.clone() });
            }
            h
        }
        K::Window => format!("window {} {}{}", a.text, a.name, a.seq_type.as_ref().map_or_else(String::new, |t| format!(" as {t}"))),
        K::WindowStart => "start".into(),
        K::WindowEnd => if a.text.is_empty() { "end".into() } else { "only-end".into() },
        K::WindowVar => format!("{} {}", a.text, a.name),
        K::Where => "where".into(),
        K::Count => format!("count {}", a.name),
        K::GroupBy => "group-by".into(),
        K::OrderBy => if a.text.is_empty() { "order-by".into() } else { "stable-order-by".into() },
        K::OrderSpec => {
            let mut h = "key".to_owned();
            for op in &a.ops {
                h += &format!(" {op}");
            }
            if !a.text.is_empty() {
                h += &format!(" collation {}", quoted(&a.text));
            }
            h
        }
        K::Switch => "switch".into(),
        K::SwitchCase => "case".into(),
        K::Typeswitch => "typeswitch".into(),
        K::TypeswitchCase => if a.name.local.is_empty() { "case".into() } else { format!("case {}", a.name) },
        K::TypeAlt => a.seq_type.as_ref().map_or_else(|| "?".to_owned(), |t| format!("type {t}")),
        K::TryCatch => "try".into(),
        K::Catch => "catch".into(),
        K::CatchName => a.test.as_ref().map_or_else(|| "?".to_owned(), |t| format!("error {t}")),
        K::Extension => "extension".into(),
        K::Pragma => format!("pragma {} {}", a.name, quoted(&a.text)),
        K::Validate => match a.text.as_str() {
            "" => "validate".into(),
            "type" => format!("validate type {}", a.name),
            mode => format!("validate {mode}"),
        },
        K::Ordered => a.text.clone(),
        K::DirElement => format!("element <{}>", a.name),
        K::DirNamespace => format!("xmlns {} {}", a.name.local, quoted(&a.text)),
        K::DirAttribute => format!("attribute {}", a.name),
        K::DirComment => format!("comment {}", quoted(&a.text)),
        K::DirPi => format!("pi {} {}", a.name.local, quoted(&a.text)),
        K::Enclosed => "enclosed".into(),
        K::CompDocument => "document".into(),
        K::CompElement | K::CompAttribute | K::CompNamespace | K::CompPi => {
            let word = match a.kind {
                K::CompElement => "element",
                K::CompAttribute => "attribute",
                K::CompNamespace => "namespace",
                _ => "processing-instruction",
            };
            if a.name.local.is_empty() { format!("computed-{word}") } else { format!("computed-{word} {}", a.name) }
        }
        K::CompText => "computed-text".into(),
        K::CompComment => "computed-comment".into(),
        K::StringConstructor => "string-constructor".into(),
        K::Insert => format!("insert {}", a.text),
        K::Delete => "delete".into(),
        K::Replace => if a.text.is_empty() { "replace".into() } else { "replace-value".into() },
        K::Rename => "rename".into(),
        K::CopyModify => "copy-modify".into(),
        K::TransformWith => "transform-with".into(),
        K::InvokeUpdating => "invoke-updating".into(),
    }
}

/// What stands between the head (or the previous child) and child i: an operator, an inline function's result type.
fn before(a: &Ast, i: usize) -> String {
    if i > 0 && i - 1 < a.ops.len() {
        return format!(" {}", a.ops[i - 1]);
    }
    if a.kind == AstKind::InlineFunction
        && i + 1 == a.children.len()
        && let Some(t) = &a.seq_type
    {
        return format!(" (as {t})");
    }
    String::new()
}

/// What comes after the children: a type written after the operand.
fn tail(a: &Ast) -> String {
    match (a.kind, &a.seq_type) {
        (AstKind::InstanceOf | AstKind::TreatAs | AstKind::CastableAs | AstKind::CastAs, Some(t)) => format!(" {t}"),
        _ => String::new(),
    }
}

/// The tree as an S-expression, for tests and diagnostics: "(additive (integer 1) + (integer 2))". Not recursive.
pub fn dump_ast(ast: &Ast) -> String {
    let mut out = format!("({}", head(ast));
    let mut stack: Vec<(&Ast, usize)> = vec![(ast, 0)];
    while let Some(top) = stack.last_mut() {
        let (node, i) = *top;
        if i < node.children.len() {
            top.1 += 1;
            let child = &node.children[i];
            out += &before(node, i);
            out += " (";
            out += &head(child);
            stack.push((child, 0));
            continue;
        }
        out += &tail(node);
        out.push(')');
        stack.pop();
    }
    out
}
