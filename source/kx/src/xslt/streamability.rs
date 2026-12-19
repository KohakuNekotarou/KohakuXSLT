//! Streamability analysis (XSLT 3.0 chapter 19, sections 18.2.9 and 15.4): whether each construct the stylesheet
//! declares streamable (section 19.10) is guaranteed streamable. A construct that is not is XTSE3430, unless the host
//! chooses to run the stylesheet without streaming (CompileOptions::allow_unstreamable).
//!
//! The analysis reads the stylesheet's elements and parses their expressions again: each construct gets a posture
//! (grounded, climbing, striding, crawling, roaming), a sweep (motionless, consuming, free-ranging) and a static type
//! (a U-type, as a set of bits), by the rules of section 19.8. The usages of the built-in functions' operands come
//! from the table in streamability_table. Where the analysis cannot tell (an expression it cannot parse, a function
//! it does not know), it takes the lenient view: a construct is only refused on a rule it has applied.
//!
//! The walk follows the nesting of the stylesheet's sequence constructors and expressions, which their readers bound
//! (MAX_NESTING), so its depth is bounded too.

use std::rc::Rc;

use super::XSLT_NAMESPACE;
use super::compile::{Compiler, static_error};
use super::declarations::RuleModes;
use super::modules::Decl;
use super::streamability_table::BUILTINS;
use crate::core::error::XPathError;
use crate::core::xmlchars;
use crate::tree::{Axis, NodeKind};
use crate::xpath::ast::{Ast, AstKind as K, NodeTest, NodeTestKind as NK, QName, SequenceType, SequenceTypeKind as SK};
use crate::xpath::context::FN_NAMESPACE;
use crate::xpath::parser::{parse_sequence_type, parse_xpath};

const XS: &str = "http://www.w3.org/2001/XMLSchema";

/// U-types (section 19.1) as sets of bits: the node kinds, the atomic types the analysis tells apart, and function
/// items (maps and arrays among them).
pub(super) mod ty {
    pub const DOC: u16 = 1;
    pub const ELEM: u16 = 1 << 1;
    pub const ATTR: u16 = 1 << 2;
    pub const TEXT: u16 = 1 << 3;
    pub const COMMENT: u16 = 1 << 4;
    pub const PI: u16 = 1 << 5;
    pub const NSNODE: u16 = 1 << 6;
    /// xs:decimal, xs:double, xs:float and the types derived from them.
    pub const NUMERIC: u16 = 1 << 7;
    pub const STRING: u16 = 1 << 8;
    pub const BOOLEAN: u16 = 1 << 9;
    /// Every other atomic type (xs:untypedAtomic among them).
    pub const OTHER_ATOMIC: u16 = 1 << 10;
    pub const FUNCTION: u16 = 1 << 11;
    pub const NODE: u16 = DOC | ELEM | ATTR | TEXT | COMMENT | PI | NSNODE;
    pub const ATOMIC: u16 = NUMERIC | STRING | BOOLEAN | OTHER_ATOMIC;
    pub const ANY: u16 = NODE | ATOMIC | FUNCTION;
    /// What the child and descendant axes can reach.
    pub const CHILDREN: u16 = ELEM | TEXT | COMMENT | PI;
}
use ty::*;

/// A built-in function's entry in the table: its operands' usages (A, I, T or N), the usage of the context item it
/// takes when called without the argument that defaults to "." (empty: none), its result type and flags.
pub(super) struct Builtin {
    pub(super) ns: &'static str,
    pub(super) local: &'static str,
    pub(super) arity: usize,
    pub(super) usages: &'static str,
    pub(super) implicit: &'static str,
    pub(super) result: u16,
    pub(super) flags: u8,
}

/// Focus-dependent.
pub(super) const F_FOCUS: u8 = 1;
/// Has rules of its own (section 19.8.9).
pub(super) const F_SPECIAL: u8 = 2;
/// Its result has at most one item.
pub(super) const F_ONE: u8 = 4;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Posture {
    Grounded,
    Climbing,
    Striding,
    Crawling,
    Roaming,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Sweep {
    Motionless,
    Consuming,
    FreeRanging,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Usage {
    Absorption,
    Inspection,
    Transmission,
    Navigation,
}

use Posture::{Climbing, Crawling, Grounded, Roaming, Striding};
use Sweep::{Consuming, FreeRanging, Motionless};
use Usage::{Absorption, Inspection, Navigation, Transmission};

fn posture_name(p: Posture) -> &'static str {
    match p {
        Grounded => "grounded",
        Climbing => "climbing",
        Striding => "striding",
        Crawling => "crawling",
        Roaming => "roaming",
    }
}

/// A construct's posture, sweep and static type; why: what made it roaming or free-ranging, when it is.
#[derive(Clone, Debug)]
struct Ps {
    p: Posture,
    s: Sweep,
    t: u16,
    why: Option<Rc<str>>,
}

impl Ps {
    fn new(p: Posture, s: Sweep, t: u16) -> Ps {
        Ps { p, s, t, why: None }
    }

    fn grounded(t: u16) -> Ps {
        Ps::new(Grounded, Motionless, t)
    }

    fn roaming(why: impl Into<Rc<str>>) -> Ps {
        Ps { p: Roaming, s: FreeRanging, t: ANY, why: Some(why.into()) }
    }

    fn bad(&self) -> bool {
        self.p == Roaming || self.s == FreeRanging
    }
}

/// An operand of a construct for the general rules (section 19.8.1): group is its choice operand group (0: none).
struct Opd {
    ps: Ps,
    u: Usage,
    higher: bool,
    group: u32,
}

impl Opd {
    fn of(ps: Ps, u: Usage) -> Opd {
        Opd { ps, u, higher: false, group: 0 }
    }
}

/// The adjusted sweep of an operand (section 19.8.1).
fn adjusted(o: &Opd) -> Sweep {
    if o.ps.s == FreeRanging || o.ps.p == Roaming {
        return FreeRanging;
    }
    if o.ps.p == Grounded {
        return o.ps.s;
    }
    let u = if o.u == Absorption && o.ps.t & (ELEM | DOC) == 0 { Inspection } else { o.u };
    match (o.ps.p, u) {
        (Climbing, Absorption) | (_, Navigation) => FreeRanging,
        (_, Absorption) => Consuming,
        _ => o.ps.s,
    }
}

/// The combined posture of operands in a choice operand group (section 19.8.1).
fn combined(a: Posture, b: Posture) -> Posture {
    match (a, b) {
        (Roaming, _) | (_, Roaming) => Roaming,
        (Grounded, x) | (x, Grounded) => x,
        (x, y) if x == y => x,
        (Striding, Crawling) | (Crawling, Striding) => Crawling,
        _ => Roaming,
    }
}

/// The usage a declared type gives an operand (type-determined usage, section 19.3).
fn usage_of_type(t: u16) -> Usage {
    if t != 0 && t & !FUNCTION == 0 {
        Inspection
    } else if t != 0 && t & !ATOMIC == 0 {
        Absorption
    } else {
        Navigation
    }
}

/// The kinds of node a node test can select on an axis (section 19.1.1).
fn test_type(axis: Axis, test: Option<&NodeTest>) -> u16 {
    let principal = match axis {
        Axis::Attribute | Axis::AttributeTop => ATTR,
        Axis::Namespace | Axis::NamespaceTop => NSNODE,
        _ => ELEM,
    };
    match test.map(|t| t.kind) {
        None | Some(NK::AnyKind) => NODE,
        Some(NK::Name | NK::Wildcard) => principal,
        Some(NK::Document) => DOC,
        Some(NK::Element | NK::SchemaElement) => ELEM,
        Some(NK::Attribute | NK::SchemaAttribute) => ATTR,
        Some(NK::Pi) => PI,
        Some(NK::Comment) => COMMENT,
        Some(NK::Text) => TEXT,
        Some(NK::NamespaceNode) => NSNODE,
    }
}

/// The static type of an axis step from a context item of type ctx (section 19.1.1).
fn step_type(axis: Axis, test: Option<&NodeTest>, ctx: u16) -> u16 {
    let cit = ctx & NODE;
    if cit == 0 {
        return 0;
    }
    let down = if cit & (ELEM | DOC) != 0 { CHILDREN } else { 0 };
    let up = if cit == DOC { 0 } else { ELEM | DOC };
    let reach = match axis {
        Axis::SelfAxis => cit,
        Axis::Attribute => {
            if cit & ELEM != 0 { ATTR } else { 0 }
        }
        Axis::Namespace => {
            if cit & ELEM != 0 { NSNODE } else { 0 }
        }
        Axis::Child | Axis::Descendant => down,
        Axis::DescendantOrSelf => down | cit,
        Axis::Parent | Axis::Ancestor => up,
        Axis::AncestorOrSelf => up | cit,
        Axis::FollowingSibling | Axis::PrecedingSibling | Axis::Following | Axis::Preceding => {
            if cit == DOC {
                0
            } else {
                CHILDREN
            }
        }
        _ => NODE,
    };
    reach & test_type(axis, test)
}

/// The type an atomic type name stands for.
fn atomic_type(uri: &str, local: &str) -> u16 {
    if uri != XS {
        return ATOMIC;
    }
    match local {
        "decimal" | "integer" | "nonPositiveInteger" | "negativeInteger" | "long" | "int" | "short" | "byte" | "nonNegativeInteger" | "unsignedLong" | "unsignedInt" | "unsignedShort"
        | "unsignedByte" | "positiveInteger" | "double" | "float" | "numeric" => NUMERIC,
        "string" | "normalizedString" | "token" | "language" | "NMTOKEN" | "NMTOKENS" | "Name" | "NCName" | "ID" | "IDREF" | "IDREFS" | "ENTITY" | "ENTITIES" => STRING,
        "boolean" => BOOLEAN,
        "anyAtomicType" | "anySimpleType" => ATOMIC,
        "error" => 0,
        _ => OTHER_ATOMIC,
    }
}

/// The streamability category of a stylesheet function (section 19.8.5).
#[derive(Clone, Copy, PartialEq, Eq)]
enum Category {
    Unclassified,
    Absorbing,
    Inspection,
    Filter,
    ShallowDescent,
    DeepDescent,
    Ascent,
}

struct FunctionInfo {
    category: Category,
    /// Each parameter's type, and whether it allows more than one item.
    params: Vec<(u16, bool)>,
    result: u16,
}

struct TemplateInfo {
    /// The type of the context item it takes (None: use="prohibited").
    context: Option<u16>,
    params: Vec<((String, String), u16)>,
}

/// What the stylesheet declares, read before any construct is assessed.
#[derive(Default)]
struct Index {
    functions: Vec<((String, String, usize), FunctionInfo)>,
    templates: Vec<((String, String), TemplateInfo)>,
    /// Each attribute set, and whether it is declared streamable.
    sets: Vec<((String, String), bool)>,
    /// By mode: whether it is declared streamable.
    modes: Vec<bool>,
}

/// A variable in scope; stream: how a reference to it is classified, when it is a streaming parameter.
struct Var {
    uri: String,
    local: String,
    t: u16,
    stream: Option<(Posture, Sweep)>,
}

/// The context a construct is assessed in.
#[derive(Clone)]
struct Cx {
    p: Posture,
    t: u16,
    /// The context of the outermost expression the construct is in (current()).
    outer_p: Posture,
    outer_t: u16,
    /// Inside a higher-order operand of the outermost expression.
    higher: bool,
    /// The focus differs from the innermost instruction's.
    moved: bool,
    /// What current-group() is, where it can be used.
    group: Option<Ps>,
    /// Inside a pattern.
    pattern: bool,
    /// Inside an accumulator rule: Some(true) phase="start", Some(false) phase="end".
    phase: Option<bool>,
    /// Some enclosing node is part of a sequence constructor; some enclosing node has a consuming preceding sibling.
    in_sc: bool,
    after: bool,
}

impl Cx {
    fn new(p: Posture, t: u16) -> Cx {
        Cx { p, t, outer_p: p, outer_t: t, higher: false, moved: false, group: None, pattern: false, phase: None, in_sc: false, after: false }
    }

    /// For an operand evaluated with another focus (a predicate, the right-hand side of a path or of "!").
    fn focus(&self, p: Posture, t: u16) -> Cx {
        Cx { p, t, higher: true, moved: true, group: self.kept_group(), ..self.clone() }
    }

    /// For a higher-order operand with the same focus.
    fn higher(&self) -> Cx {
        Cx { higher: true, group: self.kept_group(), ..self.clone() }
    }

    /// For a sequence constructor evaluated with a new focus (a loop's body).
    fn body(&self, p: Posture, t: u16, group: Option<Ps>) -> Cx {
        Cx { p, t, outer_p: p, outer_t: t, higher: false, moved: false, group: group.or_else(|| self.kept_group()), ..self.clone() }
    }

    /// current-group() where it stays usable inside a nested focus: a group that is grounded (a group of copies)
    /// can be read any number of times.
    fn kept_group(&self) -> Option<Ps> {
        self.group.clone().filter(|g| g.p == Grounded && g.s == Motionless)
    }

    fn context_item(&self) -> Ps {
        if self.p == Roaming { Ps::roaming("the context item is not streamable here") } else { Ps::new(self.p, Motionless, self.t) }
    }
}

/// Checks the stylesheet's declared-streamable constructs (section 19.10), the declarations decls being its own.
pub(super) fn check(c: &mut Compiler, decls: &[Decl]) -> Result<(), XPathError> {
    let mut a = An { c, ix: Index::default(), vars: Vec::new(), ns: Vec::new(), here: String::new(), expr: None, stream_refs: 0, groups: 0 };
    a.index(decls)?;
    for d in decls {
        if d.simplified {
            continue;
        }
        a.c.enter(d.module);
        let e = d.element;
        if a.c.doc.kind_of(e) != NodeKind::Element || a.c.name(e).0 != XSLT_NAMESPACE {
            continue;
        }
        let local = a.c.name(e).1.to_owned();
        let result = match local.as_str() {
            "template" => a.template(e),
            "function" => a.function(e),
            "accumulator" => a.accumulator(e),
            "attribute-set" => a.attribute_set(e),
            _ => Ok(()),
        };
        result?;
        a.nested(e)?;
    }
    a.c.enter(0);
    Ok(())
}

struct An<'c> {
    c: &'c mut Compiler,
    ix: Index,
    vars: Vec<Var>,
    /// The namespaces in scope at the element being read.
    ns: Vec<(String, String)>,
    /// The element being read, and the expression, as an error names them.
    here: String,
    expr: Option<String>,
    /// References to a streaming parameter seen so far.
    stream_refs: usize,
    /// Choice operand groups numbered so far.
    groups: u32,
}

impl An<'_> {
    // ---- what the stylesheet declares

    fn index(&mut self, decls: &[Decl]) -> Result<(), XPathError> {
        for m in 0..self.c.mode_names.len() {
            let v = super::declarations::effective(&self.c.mode_decls, m, "streamable").ok().flatten().map(str::trim);
            self.ix.modes.push(matches!(v, Some("yes" | "true" | "1")));
        }
        for d in decls {
            if d.simplified {
                continue;
            }
            self.c.enter(d.module);
            let e = d.element;
            if self.c.doc.kind_of(e) != NodeKind::Element || self.c.name(e).0 != XSLT_NAMESPACE {
                continue;
            }
            match self.c.name(e).1 {
                "function" => {
                    let Some(name) = self.c.owned(e, "name") else { continue };
                    let Ok(name) = self.c.qname(e, &name) else { continue };
                    let category = match self.c.attribute(e, "streamability").map(str::trim) {
                        Some("absorbing") => Category::Absorbing,
                        Some("inspection") => Category::Inspection,
                        Some("filter") => Category::Filter,
                        Some("shallow-descent") => Category::ShallowDescent,
                        Some("deep-descent") => Category::DeepDescent,
                        Some("ascent") => Category::Ascent,
                        _ => Category::Unclassified,
                    };
                    let mut params = Vec::new();
                    for p in self.xsl_children(e, "param") {
                        params.push(self.declared(p));
                    }
                    let result = self.declared(e).0;
                    self.ix.functions.push(((name.uri, name.local, params.len()), FunctionInfo { category, params, result }));
                }
                "template" => {
                    let Some(name) = self.c.owned(e, "name") else { continue };
                    let Ok(name) = self.c.qname(e, &name) else { continue };
                    let mut context = Some(ANY);
                    if let Some(ci) = self.xsl_children(e, "context-item").first().copied() {
                        if matches!(self.c.attribute(ci, "use").map(str::trim), Some("prohibited" | "absent")) {
                            context = None;
                        } else {
                            context = Some(self.declared(ci).0);
                        }
                    }
                    let mut params = Vec::new();
                    for p in self.xsl_children(e, "param") {
                        if let Some(n) = self.c.owned(p, "name")
                            && let Ok(n) = self.c.qname(p, &n)
                        {
                            params.push(((n.uri, n.local), self.declared(p).0));
                        }
                    }
                    self.ix.templates.push(((name.uri, name.local), TemplateInfo { context, params }));
                }
                "attribute-set" => {
                    let Some(name) = self.c.owned(e, "name") else { continue };
                    let Ok(name) = self.c.qname(e, &name) else { continue };
                    let yes = self.c.yes_no(e, "streamable", false).unwrap_or(false);
                    let key = (name.uri, name.local);
                    match self.ix.sets.iter_mut().find(|(k, _)| *k == key) {
                        Some((_, s)) => *s &= yes,
                        None => self.ix.sets.push((key, yes)),
                    }
                }
                _ => {}
            }
        }
        Ok(())
    }

    /// The type an element's as attribute declares (item()* when it has none), and whether it allows more than one
    /// item.
    fn declared(&self, e: u32) -> (u16, bool) {
        match self.c.attribute(e, "as") {
            Some(text) => self.sequence_type(e, text),
            None => (ANY, true),
        }
    }

    fn sequence_type(&self, e: u32, text: &str) -> (u16, bool) {
        let Ok(st) = parse_sequence_type(text) else { return (ANY, true) };
        let many = matches!(st.occurrence, Some('*' | '+'));
        (self.type_of(e, &st), many)
    }

    fn type_of(&self, e: u32, st: &SequenceType) -> u16 {
        match st.kind {
            SK::EmptySequence => 0,
            SK::Item => ANY,
            SK::KindTest => test_type(Axis::SelfAxis, st.kind_test.as_deref()),
            SK::Atomic => {
                let uri = self.uri_at(e, &st.atomic);
                atomic_type(&uri, &st.atomic.local)
            }
            _ => FUNCTION,
        }
    }

    /// The namespace URI of a name written at element e (an unprefixed name: none).
    fn uri_at(&self, e: u32, q: &QName) -> String {
        if q.braced {
            return q.uri.clone();
        }
        if q.prefix.is_empty() {
            return String::new();
        }
        if q.prefix == "xml" {
            return crate::xml::XML_NAMESPACE.to_owned();
        }
        self.c.bindings(e).into_iter().find(|(p, _)| *p == q.prefix).map(|(_, u)| u).unwrap_or_default()
    }

    /// The namespace URI of a name written in the expression being read; function: an unprefixed function name.
    fn uri(&self, q: &QName, function: bool) -> String {
        if q.braced {
            return q.uri.clone();
        }
        if q.prefix.is_empty() {
            return if function { FN_NAMESPACE.to_owned() } else { String::new() };
        }
        if q.prefix == "xml" {
            return crate::xml::XML_NAMESPACE.to_owned();
        }
        self.ns.iter().find(|(p, _)| *p == q.prefix).map(|(_, u)| u.clone()).unwrap_or_default()
    }

    fn xsl_children(&self, e: u32, local: &str) -> Vec<u32> {
        self.c.children(e).into_iter().filter(|&c| self.c.doc.kind_of(c) == NodeKind::Element && self.c.name(c) == (XSLT_NAMESPACE, local)).collect()
    }

    fn is_xsl(&self, e: u32, local: &str) -> bool {
        self.c.doc.kind_of(e) == NodeKind::Element && self.c.name(e) == (XSLT_NAMESPACE, local)
    }

    // ---- the declared-streamable constructs

    /// Element e is read: errors and reasons name it.
    fn at(&mut self, e: u32) {
        let (uri, local) = self.c.name(e);
        let name = if uri == XSLT_NAMESPACE { format!("xsl:{local}") } else { format!("<{local}>") };
        self.here = format!("{name} on line {}", self.c.doc.line_of(e));
        self.ns = self.c.bindings(e);
        self.expr = None;
    }

    /// Where a reason arises: the expression and the element.
    fn place(&self) -> String {
        match &self.expr {
            Some(x) => format!("\"{x}\" in {}", self.here),
            None => self.here.clone(),
        }
    }

    /// A static error of section 19's own (not XTSE3430) at element e.
    fn static_error(&self, e: u32, code: &str, text: &str) -> XPathError {
        let (module, line) = self.c.place_of(e);
        static_error(code, text).in_module(&module, line)
    }

    fn refuse(&self, e: u32, what: &str, ps: &Ps) -> XPathError {
        let why = ps.why.as_deref().map_or_else(|| format!("it is {} and {}", posture_name(ps.p), sweep_name(ps.s)), str::to_owned);
        let (module, line) = self.c.place_of(e);
        static_error(
            "XTSE3430",
            format!("{what} is declared streamable but is not guaranteed streamable (XSLT 3.0 section 19): {why}. To run the stylesheet without streaming instead, the host can set allow_unstreamable in its compile options"),
        )
        .in_module(&module, line)
    }

    fn template(&mut self, e: u32) -> Result<(), XPathError> {
        let Some(pattern) = self.c.owned(e, "match") else { return Ok(()) };
        let streamable = match self.c.template_modes(e) {
            Ok(RuleModes::All) => self.ix.modes.iter().any(|&s| s),
            Ok(RuleModes::Some(modes)) => modes.iter().any(|&m| self.ix.modes.get(m).copied().unwrap_or(false)),
            Err(_) => false,
        };
        if !streamable {
            return Ok(());
        }
        self.at(e);
        let (motionless, t) = self.pattern(&pattern);
        if let Err(why) = motionless {
            return Err(self.refuse(e, "a template rule in a streamable mode", &Ps::roaming(why)));
        }
        let cx = Cx { in_sc: true, ..Cx::new(Striding, t) };
        let mark = self.vars.len();
        for p in self.xsl_children(e, "param") {
            let ps = self.variable(p, &cx);
            self.vars.truncate(mark);
            if ps.s != Motionless || ps.p == Roaming {
                let ps = if ps.why.is_some() { ps } else { Ps::roaming(format!("{}: the default value of a parameter reads the streamed input", self.here)) };
                return Err(self.refuse(e, "a template rule in a streamable mode", &ps));
            }
        }
        let body = self.sequence_constructor(e, &cx);
        self.vars.truncate(mark);
        let (as_type, _) = self.declared(e);
        let adjusted = self.type_adjusted(body, as_type);
        self.at(e);
        if adjusted.p != Grounded || adjusted.s == FreeRanging {
            let adjusted = if adjusted.why.is_some() { adjusted } else { Ps::roaming(format!("{}: the template returns nodes of the streamed document", self.here)) };
            return Err(self.refuse(e, "a template rule in a streamable mode", &adjusted));
        }
        Ok(())
    }

    /// The type-adjusted posture and sweep of a construct for a declared type (section 19.8.1).
    fn type_adjusted(&mut self, ps: Ps, t: u16) -> Ps {
        let rt = ps.t & t;
        // Nodes a result passes on unchanged: transmission (a navigation usage would make every function that
        // returns a streamed node free-ranging, which the rules of the categories filter and descent rule out).
        let u = match usage_of_type(t) {
            Navigation => Transmission,
            u => u,
        };
        self.general(vec![Opd::of(ps, u)], false, rt)
    }

    fn function(&mut self, e: u32) -> Result<(), XPathError> {
        let Some(name) = self.c.owned(e, "name") else { return Ok(()) };
        let Ok(name) = self.c.qname(e, &name) else { return Ok(()) };
        let params = self.xsl_children(e, "param");
        let key = (name.uri, name.local, params.len());
        let Some(info) = self.ix.functions.iter().find(|(k, _)| *k == key).map(|(_, i)| (i.category, i.params.clone(), i.result)) else { return Ok(()) };
        let (category, types, result) = info;
        if category == Category::Unclassified {
            return Ok(());
        }
        self.at(e);
        let what = "a stylesheet function with a streamability category";
        let Some(&first) = params.first() else {
            return Err(self.static_error(e, "XTSE3155", &format!("{}: a function with no parameter has no streamability category", self.here)));
        };
        let (pt, many) = types[0];
        let single = !many;
        if category != Category::Absorbing && !single {
            return Err(self.refuse(e, what, &Ps::roaming(format!("{}: its streaming parameter's type allows more than one node", self.here))));
        }
        let stream = match category {
            Category::Absorbing => (Striding, if many { Consuming } else { Motionless }),
            Category::Ascent => (Climbing, Motionless),
            _ => (Striding, Motionless),
        };
        let mark = self.vars.len();
        for (i, &p) in params.iter().enumerate() {
            let Some(n) = self.c.owned(p, "name") else { continue };
            let Ok(n) = self.c.qname(p, &n) else { continue };
            let t = types.get(i).map_or(ANY, |t| t.0);
            self.vars.push(Var { uri: n.uri, local: n.local, t, stream: if p == first { Some(stream) } else { None } });
        }
        let _ = pt;
        let cx = Cx { in_sc: true, ..Cx::new(Grounded, 0) };
        let refs = self.stream_refs;
        let body = self.sequence_constructor(e, &cx);
        self.vars.truncate(mark);
        // Each reference to a consuming streaming parameter reads the input, so there can be one only (xslt30-test
        // su-absorbing-205: the specification misses this rule, qtspecs issue 15).
        if many && self.stream_refs - refs > 1 {
            return Err(self.refuse(e, what, &Ps::roaming(format!("{}: its streaming parameter is referred to more than once", self.here))));
        }
        let ps = self.type_adjusted(body, result);
        self.at(e);
        let ok = match category {
            Category::Absorbing => ps.p == Grounded && ps.s != FreeRanging,
            Category::Inspection => ps.p == Grounded && ps.s == Motionless,
            Category::Filter => ps.p == Striding && ps.s == Motionless,
            Category::ShallowDescent => ps.p == Striding && ps.s != FreeRanging,
            Category::DeepDescent => ps.p == Crawling && ps.s != FreeRanging,
            Category::Ascent => matches!(ps.p, Climbing | Grounded) && ps.s == Motionless,
            Category::Unclassified => true,
        };
        if !ok {
            let ps = if ps.why.is_some() {
                ps
            } else {
                Ps::roaming(format!("{}: its body is {} and {}, which its streamability category does not allow", self.here, posture_name(ps.p), sweep_name(ps.s)))
            };
            return Err(self.refuse(e, what, &ps));
        }
        Ok(())
    }

    fn accumulator(&mut self, e: u32) -> Result<(), XPathError> {
        if !self.c.yes_no(e, "streamable", false).unwrap_or(false) {
            return Ok(());
        }
        let what = "an accumulator";
        self.at(e);
        if let Some(text) = self.c.owned(e, "initial-value") {
            // Its focus is the streamed document's root, so a path from it reads the input (accumulator-019s).
            let ps = self.xpath(&text, &Cx::new(Striding, DOC));
            if ps.p != Grounded || ps.s != Motionless {
                return Err(self.refuse(e, what, &self.or_reason(ps, "its initial value reads the streamed input")));
            }
        }
        for rule in self.xsl_children(e, "accumulator-rule") {
            self.at(rule);
            let (motionless, t) = match self.c.owned(rule, "match") {
                Some(p) => self.pattern(&p),
                None => (Ok(()), ANY),
            };
            if let Err(why) = motionless {
                return Err(self.refuse(e, what, &Ps::roaming(why)));
            }
            let start = self.c.attribute(rule, "phase").map(str::trim) != Some("end");
            let cx = Cx { phase: Some(start), in_sc: true, ..Cx::new(Striding, t) };
            let value_type = self.declared(e).0;
            self.vars.push(Var { uri: String::new(), local: "value".to_owned(), t: value_type, stream: None });
            let ps = match self.c.owned(rule, "select") {
                Some(text) => self.xpath(&text, &cx),
                None => self.sequence_constructor(rule, &cx),
            };
            self.vars.pop();
            // The value is converted to the accumulator's type (atomized for an atomic type).
            let ps = self.type_adjusted(ps, value_type);
            if ps.p != Grounded || ps.s != Motionless {
                self.at(rule);
                return Err(self.refuse(e, what, &self.or_reason(ps, "a rule reads the streamed input")));
            }
        }
        Ok(())
    }

    fn or_reason(&self, ps: Ps, text: &str) -> Ps {
        if ps.why.is_some() { ps } else { Ps::roaming(format!("{}: {text}", self.place())) }
    }

    fn attribute_set(&mut self, e: u32) -> Result<(), XPathError> {
        if !self.c.yes_no(e, "streamable", false).unwrap_or(false) {
            return Ok(());
        }
        self.at(e);
        let what = "an attribute set";
        if let Err(why) = self.sets_streamable(e, "use-attribute-sets") {
            return Err(self.static_error(e, "XTSE0730", &format!("a streamable attribute set uses one that is not: {why}")));
        }
        for a in self.xsl_children(e, "attribute") {
            let cx = Cx { in_sc: true, ..Cx::new(Striding, ELEM) };
            let ps = self.instruction(a, &cx);
            if ps.p == Roaming || ps.s != Motionless {
                self.at(a);
                return Err(self.refuse(e, what, &self.or_reason(ps, "an attribute's value reads the streamed input")));
            }
        }
        Ok(())
    }

    /// Whether the attribute sets an element's attribute local names are all declared streamable.
    fn sets_streamable(&self, e: u32, local: &str) -> Result<(), String> {
        let value = if self.c.name(e).0 == XSLT_NAMESPACE { self.c.attribute(e, local) } else { self.c.xsl_attribute(e, local) };
        let Some(list) = value else { return Ok(()) };
        for name in list.split(xmlchars::is_whitespace).filter(|n| !n.is_empty()) {
            let Ok(q) = self.c.qname(e, name) else { continue };
            let key = (q.uri, q.local);
            if let Some((_, false)) = self.ix.sets.iter().find(|(k, _)| *k == key) {
                return Err(format!("{}: the attribute set {name} is not declared streamable", self.here));
            }
        }
        Ok(())
    }

    /// The xsl:source-document and xsl:merge-source elements declared streamable anywhere in declaration e.
    fn nested(&mut self, e: u32) -> Result<(), XPathError> {
        let mut pending = self.c.children(e);
        while let Some(x) = pending.pop() {
            if self.c.doc.kind_of(x) != NodeKind::Element {
                continue;
            }
            pending.extend(self.c.children(x));
            if self.is_xsl(x, "source-document") && self.c.yes_no(x, "streamable", false).unwrap_or(false) {
                self.at(x);
                // current-group() of an outer xsl:for-each-group: where it may be used here at all (a grounded group),
                // xsl:source-document's own assessment within the outer construct has said so.
                let cx = Cx { in_sc: true, group: Some(Ps::grounded(ANY)), ..Cx::new(Striding, DOC) };
                let mark = self.vars.len();
                let ps = self.sequence_constructor(x, &cx);
                self.vars.truncate(mark);
                if ps.p != Grounded || ps.s == FreeRanging {
                    self.at(x);
                    let ps = self.or_reason(ps, "its content returns nodes of the streamed document");
                    return Err(self.refuse(x, "xsl:source-document", &ps));
                }
            }
            if self.is_xsl(x, "merge-source") && self.c.yes_no(x, "streamable", false).unwrap_or(false) {
                self.at(x);
                if let Err(ps) = self.merge_source(x) {
                    return Err(self.refuse(x, "xsl:merge-source", &ps));
                }
            }
        }
        Ok(())
    }

    fn merge_source(&mut self, x: u32) -> Result<(), Ps> {
        if self.c.attribute(x, "for-each-source").is_none() {
            return Err(Ps::roaming(format!("{}: a streamable merge source needs for-each-source", self.here)));
        }
        if self.c.yes_no(x, "sort-before-merge", false).unwrap_or(false) {
            return Err(Ps::roaming(format!("{}: a streamable merge source cannot be sorted before merging", self.here)));
        }
        let cx = Cx::new(Striding, DOC);
        let select = match self.c.owned(x, "select") {
            Some(text) => self.xpath(&text, &cx),
            None => return Ok(()),
        };
        if !matches!(select.p, Striding | Grounded) || select.s == FreeRanging {
            return Err(self.or_reason(select, "the select expression is not striding"));
        }
        // Merge keys are computed on a snapshot of each item (section 15.4).
        let kcx = Cx::new(Grounded, select.t);
        for k in self.xsl_children(x, "merge-key") {
            self.at(k);
            let ps = match self.c.owned(k, "select") {
                Some(text) => self.xpath(&text, &kcx),
                None => self.sequence_constructor(k, &kcx),
            };
            if ps.s != Motionless || ps.p == Roaming {
                return Err(self.or_reason(ps, "a merge key reads the streamed input"));
            }
        }
        Ok(())
    }

    // ---- patterns (section 19.8.10)

    /// Whether a pattern is motionless (or why not), and its match type.
    fn pattern(&mut self, text: &str) -> (Result<(), String>, u16) {
        let Ok(ast) = parse_xpath(text) else { return (Ok(()), ANY) };
        self.expr = Some(text.to_owned());
        let mut branches = vec![&*ast];
        let mut result = Ok(());
        let mut t = 0;
        while let Some(b) = branches.pop() {
            match b.kind {
                K::Union => branches.extend(b.children.iter().map(|c| &**c)),
                K::IntersectExcept => branches.extend(b.children.iter().map(|c| &**c)),
                K::Root => t |= DOC,
                K::Path | K::Step => {
                    let steps: Vec<&Ast> = if b.kind == K::Path { b.children.iter().map(|c| &**c).collect() } else { vec![b] };
                    if matches!(steps[0].kind, K::VarRef | K::FunctionCall | K::Postfix) {
                        if result.is_ok() {
                            result = Err(format!("{}: the pattern starts from a variable or a function call", self.place()));
                        }
                        t |= NODE;
                        continue;
                    }
                    let last = steps[steps.len() - 1];
                    t |= match last.kind {
                        K::Step => pattern_step_type(last),
                        K::Root => DOC,
                        _ => ANY,
                    };
                    for s in steps {
                        if s.kind == K::Step
                            && let Err(why) = self.pattern_predicates(s, pattern_step_type(s))
                            && result.is_ok()
                        {
                            result = Err(why);
                        }
                    }
                }
                K::Postfix if b.children.first().is_some_and(|c| c.kind == K::ContextItem) => {
                    t |= ANY;
                    for pred in b.children.iter().skip(1) {
                        if let Err(why) = self.pattern_predicate(pred, ANY)
                            && result.is_ok()
                        {
                            result = Err(why);
                        }
                    }
                }
                // A parenthesized pattern with predicates, as (* except xsl:*)[@xsl:use-when].
                K::Postfix if b.children.first().is_some_and(|c| matches!(c.kind, K::Union | K::IntersectExcept | K::Path | K::Step)) => {
                    branches.push(&b.children[0]);
                    for pred in b.children.iter().skip(1) {
                        if let Err(why) = self.pattern_predicate(pred, ANY)
                            && result.is_ok()
                        {
                            result = Err(why);
                        }
                    }
                }
                K::VarRef | K::FunctionCall | K::Postfix => {
                    if result.is_ok() {
                        result = Err(format!("{}: the pattern starts from a variable or a function call", self.place()));
                    }
                    t |= NODE;
                }
                _ => t |= ANY,
            }
        }
        self.expr = None;
        (result, t)
    }

    fn pattern_predicates(&mut self, step: &Ast, t: u16) -> Result<(), String> {
        for pred in &step.children {
            self.pattern_predicate(pred, t)?;
        }
        Ok(())
    }

    fn pattern_predicate(&mut self, pred: &Ast, t: u16) -> Result<(), String> {
        let Some(p) = pred.children.first() else { return Ok(()) };
        let cx = Cx { pattern: true, outer_t: t, ..Cx::new(Striding, t) };
        let refs = self.stream_refs;
        let ps = self.expr(p, &cx);
        let pt = predicate_type(p, &ps);
        if self.stream_refs != refs {
            return Err(format!("{}: the pattern refers to a streaming parameter", self.place()));
        }
        if ps.p == Roaming || ps.s != Motionless {
            return Err(ps.why.as_deref().map_or_else(|| format!("{}: a predicate of the pattern reads the streamed input", self.place()), str::to_owned));
        }
        if pt & NUMERIC != 0 || calls_positional(p) {
            return Err(format!("{}: a predicate of the pattern may be positional (it may be numeric, or calls position() or last())", self.place()));
        }
        Ok(())
    }

    // ---- sequence constructors and instructions (sections 19.8.3 and 19.8.4)

    /// A sequence constructor: e's children that are instructions, literal result elements and text.
    fn sequence_constructor(&mut self, e: u32, cx: &Cx) -> Ps {
        let saved = (self.here.clone(), self.ns.clone(), self.expr.clone());
        let mark = self.vars.len();
        let mut ops = Vec::new();
        let mut consumed = false;
        for child in self.c.children(e) {
            match self.c.doc.kind_of(child) {
                NodeKind::Text => {
                    if self.is_xsl(e, "text") {
                        continue;
                    }
                    let text = self.c.doc.text_of(child).to_owned();
                    if text.chars().all(xmlchars::is_whitespace) || !self.expands_text(e) {
                        continue;
                    }
                    self.at(e);
                    let ccx = Cx { in_sc: true, after: cx.after || consumed, ..cx.clone() };
                    let ps = self.avt(&text, &ccx);
                    consumed |= ps.s == Consuming;
                    ops.push(Opd::of(ps, Transmission));
                }
                NodeKind::Element => {
                    if self.c.name(child).0 == XSLT_NAMESPACE
                        && matches!(
                            self.c.name(child).1,
                            "param" | "sort" | "with-param" | "context-item" | "on-completion" | "catch" | "matching-substring" | "non-matching-substring" | "merge-source" | "merge-action" | "merge-key" | "fallback" | "accumulator-rule"
                        )
                    {
                        continue;
                    }
                    let ccx = Cx { in_sc: true, after: cx.after || consumed, moved: false, ..cx.clone() };
                    let ps = self.instruction(child, &ccx);
                    consumed |= ps.s == Consuming;
                    ops.push(Opd::of(ps, Transmission));
                }
                _ => {}
            }
        }
        self.vars.truncate(mark);
        (self.here, self.ns, self.expr) = saved;
        self.general(ops, false, ANY)
    }

    fn expands_text(&self, e: u32) -> bool {
        matches!(self.c.inherited(e, "expand-text").map(str::trim), Some("yes" | "true" | "1"))
    }

    /// An instruction, a literal result element or an extension instruction.
    fn instruction(&mut self, e: u32, cx: &Cx) -> Ps {
        if self.c.version_1_0(e) {
            self.at(e);
            return self.roam("an instruction processed with XSLT 1.0 behavior (section 3.9.1)");
        }
        let (uri, local) = self.c.name(e);
        if uri != XSLT_NAMESPACE {
            return self.literal_element(e, cx);
        }
        let local = local.to_owned();
        self.at(e);
        let a = |s: &mut Self, attr: &str, cx: &Cx| s.attr_xpath(e, attr, cx);
        match local.as_str() {
            "analyze-string" => {
                let mut ops = vec![self.op(e, "select", Absorption, cx), self.avt_op(e, "regex", cx), self.avt_op(e, "flags", cx)];
                for b in self.c.children(e) {
                    if self.is_xsl(b, "matching-substring") || self.is_xsl(b, "non-matching-substring") {
                        let ps = self.sequence_constructor(b, &cx.body(Grounded, STRING, None));
                        ops.push(Opd::of(ps, Navigation));
                    }
                }
                self.general(ops, false, ANY)
            }
            "apply-imports" | "next-match" => {
                let mut ops = vec![Opd::of(cx.context_item(), Absorption)];
                ops.extend(self.with_params(e, cx, None));
                self.general(ops, false, ANY)
            }
            "apply-templates" => self.apply_templates(e, cx),
            "assert" => {
                let ops = vec![self.op(e, "test", Inspection, cx), self.op(e, "select", Absorption, cx), self.avt_op(e, "error-code", cx), self.body_op(e, Absorption, cx)];
                self.general(ops, false, ANY)
            }
            "attribute" => {
                let ops = vec![self.avt_op(e, "name", cx), self.avt_op(e, "namespace", cx), self.op(e, "select", Absorption, cx), self.avt_op(e, "separator", cx), self.body_op(e, Absorption, cx)];
                self.general(ops, false, ATTR)
            }
            "break" | "on-empty" | "on-non-empty" | "sequence" => {
                let ops = vec![self.op(e, "select", Transmission, cx), self.body_op(e, Transmission, cx)];
                self.general(ops, false, ANY)
            }
            "call-template" => self.call_template(e, cx),
            "choose" => {
                let group = self.group();
                let mut ops = Vec::new();
                for b in self.c.children(e) {
                    if self.is_xsl(b, "when") {
                        self.at(b);
                        ops.push(self.op(b, "test", Inspection, cx));
                    }
                    if self.is_xsl(b, "when") || self.is_xsl(b, "otherwise") {
                        let ps = self.body_or_select(b, cx);
                        ops.push(Opd { ps, u: Transmission, higher: false, group });
                    }
                }
                self.general(ops, false, ANY)
            }
            "comment" | "processing-instruction" | "namespace" | "message" | "value-of" | "document" | "result-document" => {
                let mut ops = vec![self.op(e, "select", Absorption, cx)];
                for avt in ["name", "separator", "terminate", "error-code", "href", "format"] {
                    ops.push(self.avt_op(e, avt, cx));
                }
                ops.push(self.body_op(e, Absorption, cx));
                self.general(ops, false, ANY)
            }
            "copy" => {
                let has_select = self.c.attribute(e, "select").is_some();
                if let Err(why) = self.sets_streamable(e, "use-attribute-sets") {
                    return Ps::roaming(why);
                }
                if !has_select {
                    let ops = vec![Opd::of(cx.context_item(), Inspection), self.body_op(e, Absorption, cx)];
                    return self.general(ops, false, NODE);
                }
                // With a select attribute the rules make the content a higher-order operand; like Saxon, it is taken
                // as xsl:for-each over the one selected item, whose content is absorbed.
                let select = a(self, "select", cx);
                if select.p == Grounded {
                    let body = self.sequence_constructor(e, &cx.body(Grounded, select.t, None));
                    let ops = vec![Opd::of(select, Inspection), Opd { ps: body, u: Absorption, higher: true, group: 0 }];
                    return self.general(ops, false, NODE);
                }
                if select.bad() {
                    return select;
                }
                let body = self.sequence_constructor(e, &cx.body(select.p, select.t, None));
                self.at(e);
                let body = self.general(vec![Opd::of(body, Absorption)], false, NODE);
                if body.bad() {
                    return body;
                }
                if select.p == Crawling && body.s == Consuming {
                    return Ps::roaming(format!("{}: its content reads the subtree of a node that may nest", self.here));
                }
                Ps::new(Grounded, select.s.max(body.s), NODE)
            }
            "copy-of" => {
                let ops = vec![self.op(e, "select", Absorption, cx)];
                self.general(ops, false, NODE)
            }
            "element" => {
                if let Err(why) = self.sets_streamable(e, "use-attribute-sets") {
                    return Ps::roaming(why);
                }
                let ops = vec![self.avt_op(e, "name", cx), self.avt_op(e, "namespace", cx), self.body_op(e, Absorption, cx)];
                self.general(ops, false, ELEM)
            }
            "evaluate" => {
                let mut ops = vec![
                    self.op(e, "xpath", Absorption, cx),
                    self.op(e, "context-item", Navigation, cx),
                    self.op(e, "with-params", Navigation, cx),
                    self.avt_op(e, "base-uri", cx),
                    self.op(e, "namespace-context", Inspection, cx),
                    self.avt_op(e, "schema-aware", cx),
                ];
                ops.extend(self.with_params(e, cx, None));
                self.general(ops, false, ANY)
            }
            "fallback" | "text" => Ps::grounded(ANY),
            "for-each" => self.for_each(e, cx),
            "for-each-group" => self.for_each_group(e, cx),
            "fork" => self.fork(e, cx),
            "if" => {
                let ops = vec![self.op(e, "test", Inspection, cx), self.body_op(e, Transmission, cx)];
                self.general(ops, false, ANY)
            }
            "iterate" => self.iterate(e, cx),
            "map" => {
                let children: Vec<u32> = self.c.children(e).into_iter().filter(|&c| self.c.doc.kind_of(c) == NodeKind::Element).collect();
                if !children.is_empty() && children.iter().all(|&c| self.is_xsl(c, "map-entry")) {
                    let mut widest = Motionless;
                    for c in children {
                        let ccx = Cx { in_sc: true, ..cx.clone() };
                        let ps = self.instruction(c, &ccx);
                        if ps.p == Roaming {
                            return ps;
                        }
                        widest = widest.max(ps.s);
                    }
                    let mut ps = Ps::new(Grounded, widest, FUNCTION);
                    if widest == FreeRanging {
                        ps = Ps::roaming(format!("{}: a map entry reads the streamed input freely", self.here));
                    }
                    ps
                } else {
                    let ps = self.sequence_constructor(e, cx);
                    Ps { t: FUNCTION, ..ps }
                }
            }
            "map-entry" => {
                let ops = vec![self.op(e, "key", Absorption, cx), self.op(e, "select", Navigation, cx), self.body_op(e, Navigation, cx)];
                self.general(ops, false, FUNCTION)
            }
            "merge" => self.merge(e, cx),
            "next-iteration" => {
                let ops = self.with_params(e, cx, None);
                self.general(ops, false, ANY)
            }
            "number" => {
                let mut ops = Vec::new();
                if self.c.attribute(e, "value").is_some() {
                    ops.push(self.op(e, "value", Absorption, cx));
                } else if self.c.attribute(e, "select").is_some() {
                    ops.push(self.op(e, "select", Navigation, cx));
                } else {
                    ops.push(Opd::of(cx.context_item(), Navigation));
                }
                for avt in ["format", "lang", "letter-value", "ordinal", "start-at", "grouping-separator", "grouping-size"] {
                    ops.push(self.avt_op(e, avt, cx));
                }
                self.general(ops, false, STRING)
            }
            "perform-sort" => {
                let select = a(self, "select", cx);
                let mut ops = vec![Opd::of(select.clone(), Navigation)];
                ops.extend(self.sorts(e, &cx.focus(select.p, select.t)));
                ops.push(self.body_op(e, Navigation, cx));
                self.general(ops, false, select.t)
            }
            "source-document" => {
                if cx.group.as_ref().is_some_and(|g| g.p != Grounded) && self.mentions(e, "current-group") {
                    return Ps::roaming(format!("{}: it calls current-group() of an outer xsl:for-each-group", self.here));
                }
                let href = self.avt_op(e, "href", cx);
                let ps = self.general(vec![href], false, ANY);
                if ps.bad() { ps } else { Ps::new(Grounded, ps.s, ANY) }
            }
            "try" => {
                let group = self.group();
                let body = self.body_or_select(e, cx);
                let mut ops = vec![Opd { ps: body, u: Transmission, higher: false, group }];
                for c in self.xsl_children(e, "catch") {
                    let ps = self.body_or_select(c, cx);
                    ops.push(Opd { ps, u: Transmission, higher: false, group });
                }
                self.general(ops, false, ANY)
            }
            "variable" | "param" => self.variable(e, cx),
            "where-populated" => self.sequence_constructor(e, cx),
            _ => {
                // Unknown in this version (forwards compatible behavior): its xsl:fallback children.
                let mut ops = Vec::new();
                for f in self.xsl_children(e, "fallback") {
                    let ps = self.sequence_constructor(f, cx);
                    ops.push(Opd::of(ps, Transmission));
                }
                self.general(ops, false, ANY)
            }
        }
    }

    fn group(&mut self) -> u32 {
        self.groups += 1;
        self.groups
    }

    fn literal_element(&mut self, e: u32, cx: &Cx) -> Ps {
        self.at(e);
        if let Err(why) = self.sets_streamable(e, "use-attribute-sets") {
            return Ps::roaming(why);
        }
        let mut ops = Vec::new();
        let first = self.c.doc.first_attribute_of(e);
        for at in first..first + self.c.doc.attribute_count_of(e) {
            let name = self.c.doc.attribute_name(at);
            if self.c.doc.names().uri(name.fp) == XSLT_NAMESPACE {
                continue;
            }
            let value = self.c.doc.attribute_value(at).to_owned();
            self.at(e);
            ops.push(Opd::of(self.avt(&value, cx), Absorption));
        }
        let body = self.sequence_constructor(e, cx);
        ops.push(Opd::of(body, Absorption));
        self.general(ops, false, ELEM)
    }

    /// Whether some attribute in e's content mentions a function name (a lenient textual test).
    fn mentions(&self, e: u32, name: &str) -> bool {
        let mut pending = vec![e];
        while let Some(x) = pending.pop() {
            if self.c.doc.kind_of(x) != NodeKind::Element {
                continue;
            }
            let first = self.c.doc.first_attribute_of(x);
            if (first..first + self.c.doc.attribute_count_of(x)).any(|a| self.c.doc.attribute_value(a).contains(name)) {
                return true;
            }
            pending.extend(self.c.children(x));
        }
        false
    }

    /// The expression of e's attribute attr, assessed in cx (grounded and motionless when e has none).
    fn attr_xpath(&mut self, e: u32, attr: &str, cx: &Cx) -> Ps {
        self.at(e);
        match self.c.owned(e, attr) {
            Some(text) => self.xpath(&text, cx),
            None => Ps::grounded(0),
        }
    }

    fn op(&mut self, e: u32, attr: &str, u: Usage, cx: &Cx) -> Opd {
        Opd::of(self.attr_xpath(e, attr, cx), u)
    }

    fn avt_op(&mut self, e: u32, attr: &str, cx: &Cx) -> Opd {
        self.at(e);
        let ps = match self.c.owned(e, attr) {
            Some(text) => self.avt(&text, cx),
            None => Ps::grounded(0),
        };
        Opd::of(ps, Absorption)
    }

    fn body_op(&mut self, e: u32, u: Usage, cx: &Cx) -> Opd {
        let ps = self.sequence_constructor(e, cx);
        Opd::of(ps, u)
    }

    /// The select attribute of e, or its sequence constructor.
    fn body_or_select(&mut self, e: u32, cx: &Cx) -> Ps {
        if self.c.attribute(e, "select").is_some() { self.attr_xpath(e, "select", cx) } else { self.sequence_constructor(e, cx) }
    }

    /// The xsl:with-param children of e, each with the usage its type gives it (or the target's parameter's).
    fn with_params(&mut self, e: u32, cx: &Cx, target: Option<&[((String, String), u16)]>) -> Vec<Opd> {
        let mut ops = Vec::new();
        for w in self.xsl_children(e, "with-param") {
            self.at(w);
            let mut t = self.declared(w).0;
            if let Some(params) = target
                && let Some(n) = self.c.owned(w, "name")
                && let Ok(n) = self.c.qname(w, &n)
                && let Some((_, pt)) = params.iter().find(|(k, _)| k.0 == n.uri && k.1 == n.local)
            {
                // The more restrictive of the two: an atomic or a function type over item()*.
                if usage_of_type(t) == Navigation {
                    t = *pt;
                }
            }
            let ps = self.body_or_select(w, cx);
            ops.push(Opd::of(ps, usage_of_type(t)));
        }
        ops
    }

    /// The xsl:sort children of e: their select expressions and attribute value templates.
    fn sorts(&mut self, e: u32, cx: &Cx) -> Vec<Opd> {
        let mut ops = Vec::new();
        for s in self.xsl_children(e, "sort") {
            self.at(s);
            let ps = self.body_or_select(s, cx);
            ops.push(Opd { ps, u: Absorption, higher: true, group: 0 });
            for avt in ["lang", "order", "collation", "stable", "case-order", "data-type"] {
                ops.push(self.avt_op(s, avt, cx));
            }
        }
        ops
    }

    fn apply_templates(&mut self, e: u32, cx: &Cx) -> Ps {
        let select = match self.c.owned(e, "select") {
            Some(text) => self.xpath(&text, cx),
            None => self.xpath("child::node()", cx),
        };
        self.at(e);
        let has_sort = !self.xsl_children(e, "sort").is_empty();
        if select.p == Grounded {
            let mut ops = vec![Opd::of(select, Absorption)];
            ops.extend(self.with_params(e, cx, None));
            ops.extend(self.sorts(e, &cx.focus(Grounded, ANY)));
            return self.general(ops, false, ANY);
        }
        if select.bad() {
            return select;
        }
        if has_sort {
            return Ps::roaming(format!("{}: it sorts streamed nodes", self.here));
        }
        let streamable = match self.c.attribute(e, "mode").map(str::trim) {
            Some("#current") => true,
            Some("#unnamed") => self.ix.modes.first().copied().unwrap_or(false),
            None | Some("#default") => self.c.default_mode(e).ok().and_then(|m| self.ix.modes.get(m).copied()).unwrap_or(false),
            Some(name) => {
                let name = name.to_owned();
                match self.c.qname(e, &name) {
                    Ok(q) => self.c.mode_names.iter().position(|m| m.as_ref().is_some_and(|n| n.uri == q.uri && n.local == q.local)).and_then(|m| self.ix.modes.get(m).copied()).unwrap_or(false),
                    Err(_) => false,
                }
            }
        };
        self.at(e);
        if !streamable {
            return Ps::roaming(format!("{}: it applies templates to streamed nodes in a mode that is not declared streamable", self.here));
        }
        if matches!(select.p, Climbing | Crawling) {
            return Ps::roaming(format!("{}: it applies templates to {} nodes (ancestors, or nodes that may nest)", self.here, posture_name(select.p)));
        }
        let mut ops = vec![Opd::of(select, Absorption)];
        ops.extend(self.with_params(e, cx, None));
        self.general(ops, false, ANY)
    }

    fn call_template(&mut self, e: u32, cx: &Cx) -> Ps {
        let target = self.c.owned(e, "name").and_then(|n| self.c.qname(e, &n).ok());
        let info = target.and_then(|q| self.ix.templates.iter().position(|(k, _)| k.0 == q.uri && k.1 == q.local));
        let mut ops = Vec::new();
        let params = match info {
            Some(i) => {
                if let Some(t) = self.ix.templates[i].1.context {
                    ops.push(Opd::of(cx.context_item(), usage_of_type(t)));
                }
                Some(self.ix.templates[i].1.params.clone())
            }
            None => None,
        };
        ops.extend(self.with_params(e, cx, params.as_deref()));
        self.general(ops, false, ANY)
    }

    fn for_each(&mut self, e: u32, cx: &Cx) -> Ps {
        let select = self.attr_xpath(e, "select", cx);
        if select.p == Grounded {
            let body = self.sequence_constructor(e, &cx.body(Grounded, select.t, None));
            let mut ops = vec![Opd::of(select, Inspection), Opd { ps: body, u: Transmission, higher: true, group: 0 }];
            ops.extend(self.sorts(e, &cx.focus(Grounded, ANY)));
            return self.general(ops, false, ANY);
        }
        if select.bad() {
            return select;
        }
        self.at(e);
        if !self.xsl_children(e, "sort").is_empty() {
            return Ps::roaming(format!("{}: it sorts streamed nodes", self.here));
        }
        let body = self.sequence_constructor(e, &cx.body(select.p, select.t, None));
        self.at(e);
        if select.p == Crawling && body.s == Consuming {
            return Ps::roaming(format!("{}: its body reads the subtrees of nodes that may nest", self.here));
        }
        if body.bad() {
            return body;
        }
        Ps::new(body.p, select.s.max(body.s), body.t)
    }

    fn for_each_group(&mut self, e: u32, cx: &Cx) -> Ps {
        let select = self.attr_xpath(e, "select", cx);
        let in_fork = self.is_xsl(self.c.doc.parent_of(e), "fork");
        let keys = ["group-by", "group-adjacent"];
        if select.p == Grounded {
            let mut ops = vec![Opd::of(select.clone(), Inspection)];
            for k in keys {
                let ps = self.attr_xpath(e, k, &cx.focus(Grounded, select.t));
                ops.push(Opd { ps, u: Absorption, higher: true, group: 0 });
            }
            let body = self.sequence_constructor(e, &cx.body(Grounded, select.t, Some(Ps::grounded(select.t))));
            ops.push(Opd { ps: body, u: Transmission, higher: true, group: 0 });
            ops.extend(self.sorts(e, &cx.focus(Grounded, ANY)));
            return self.general(ops, false, ANY);
        }
        if select.bad() {
            return select;
        }
        self.at(e);
        if self.c.attribute(e, "group-by").is_some() && !in_fork {
            return Ps::roaming(format!("{}: group-by on streamed nodes needs xsl:fork", self.here));
        }
        for k in keys {
            if self.c.attribute(e, k).is_some() {
                let ps = self.attr_xpath(e, k, &cx.focus(select.p, select.t));
                if ps.p == Roaming || ps.s != Motionless {
                    return self.or_reason(ps, "the grouping key reads the streamed input");
                }
            }
        }
        for attr in ["group-starting-with", "group-ending-with"] {
            if let Some(text) = self.c.owned(e, attr) {
                self.at(e);
                if let (Err(why), _) = self.pattern(&text) {
                    return Ps::roaming(why);
                }
            }
        }
        self.at(e);
        if !self.xsl_children(e, "sort").is_empty() && !in_fork {
            return Ps::roaming(format!("{}: it sorts groups of streamed nodes", self.here));
        }
        let body = self.sequence_constructor(e, &cx.body(select.p, select.t, Some(select.clone())));
        self.at(e);
        if select.p == Crawling && body.s == Consuming {
            return Ps::roaming(format!("{}: its body reads the subtrees of nodes that may nest", self.here));
        }
        if body.bad() {
            return body;
        }
        Ps::new(body.p, select.s.max(body.s), body.t)
    }

    fn iterate(&mut self, e: u32, cx: &Cx) -> Ps {
        let select = self.attr_xpath(e, "select", cx);
        let mark = self.vars.len();
        let mut ops = vec![Opd::of(select.clone(), Inspection)];
        let mut init_bad = None;
        for p in self.xsl_children(e, "param") {
            let ps = self.variable(p, cx);
            if init_bad.is_none() && (ps.p != Grounded || ps.s != Motionless) {
                init_bad = Some(ps.clone());
            }
            ops.push(Opd::of(ps, Navigation));
        }
        let mut completion = None;
        for oc in self.xsl_children(e, "on-completion") {
            let ps = self.body_or_select(oc, &cx.body(Grounded, 0, None));
            completion = Some(ps);
        }
        let result = if select.p == Grounded {
            let body = self.sequence_constructor(e, &cx.body(Grounded, select.t, None));
            ops.push(Opd { ps: body, u: Transmission, higher: true, group: 0 });
            if let Some(c) = completion {
                ops.push(Opd::of(c, Transmission));
            }
            self.general(ops, false, ANY)
        } else if select.bad() {
            select
        } else if let Some(ps) = init_bad.or_else(|| completion.filter(|c| c.p != Grounded || c.s != Motionless)) {
            self.at(e);
            self.or_reason(ps, "a parameter's initial value or xsl:on-completion reads the streamed input")
        } else {
            let body = self.sequence_constructor(e, &cx.body(select.p, select.t, None));
            self.at(e);
            if select.p == Crawling && body.s == Consuming {
                Ps::roaming(format!("{}: its body reads the subtrees of nodes that may nest", self.here))
            } else if body.bad() {
                body
            } else {
                Ps::new(body.p, select.s.max(body.s), body.t)
            }
        };
        self.vars.truncate(mark);
        result
    }

    fn fork(&mut self, e: u32, cx: &Cx) -> Ps {
        let mut widest = Motionless;
        let mut any = false;
        for c in self.c.children(e) {
            if self.is_xsl(c, "for-each-group") {
                return self.instruction(c, cx);
            }
            if self.is_xsl(c, "sequence") {
                any = true;
                let ps = self.instruction(c, cx);
                if ps.p != Grounded {
                    return self.or_reason(ps, "a branch of xsl:fork returns streamed nodes");
                }
                widest = widest.max(ps.s);
            }
        }
        if !any {
            return Ps::grounded(ANY);
        }
        if widest == FreeRanging {
            return Ps::roaming(format!("{}: a branch reads the streamed input freely", self.here));
        }
        Ps::new(Grounded, widest, ANY)
    }

    fn merge(&mut self, e: u32, cx: &Cx) -> Ps {
        for s in self.xsl_children(e, "merge-source") {
            self.at(s);
            let mut fine = true;
            let mut given = false;
            for attr in ["for-each-item", "for-each-source"] {
                if self.c.attribute(s, attr).is_some() {
                    given = true;
                    let ps = self.attr_xpath(s, attr, cx);
                    fine &= ps.p == Grounded && ps.s == Motionless;
                }
            }
            if !given {
                let ps = self.attr_xpath(s, "select", cx);
                fine &= ps.p == Grounded && ps.s == Motionless;
            }
            if !fine {
                return Ps::roaming(format!("{}: a merge source reads the streamed input", self.here));
            }
        }
        Ps::grounded(ANY)
    }

    /// xsl:variable, or xsl:param's default value; the variable is then in scope (Var).
    fn variable(&mut self, e: u32, cx: &Cx) -> Ps {
        self.at(e);
        let ps = match self.c.attribute(e, "as") {
            Some(_) => {
                let t = self.declared(e).0;
                let u = usage_of_type(t);
                let ops = vec![self.op(e, "select", u, cx), self.body_op(e, u, cx)];
                self.general(ops, false, t)
            }
            None => {
                let ops = vec![self.op(e, "select", Navigation, cx), self.body_op(e, Absorption, cx)];
                self.general(ops, false, ANY)
            }
        };
        if let Some(n) = self.c.owned(e, "name")
            && let Ok(n) = self.c.qname(e, &n)
        {
            let t = if self.c.attribute(e, "as").is_some() { self.declared(e).0 } else { ANY };
            self.vars.push(Var { uri: n.uri, local: n.local, t, stream: None });
        }
        ps
    }

    // ---- value templates and expressions (sections 19.8.6 to 19.8.9)

    /// An attribute or text value template: its expressions, each with usage absorption.
    fn avt(&mut self, text: &str, cx: &Cx) -> Ps {
        let mut ops = Vec::new();
        for x in avt_expressions(text) {
            let ps = self.xpath(&x, cx);
            ops.push(Opd::of(ps, Absorption));
        }
        self.general(ops, false, STRING)
    }

    /// An XPath expression written at the element being read (an expression that cannot be parsed: grounded and
    /// motionless; compiling it has already been an error, or it is never evaluated).
    fn xpath(&mut self, text: &str, cx: &Cx) -> Ps {
        let Ok(ast) = parse_xpath(text) else { return Ps::grounded(ANY) };
        let shown: String = text.chars().take(80).collect();
        let saved = self.expr.replace(shown);
        let cx = Cx { outer_p: cx.p, outer_t: cx.t, higher: false, moved: false, ..cx.clone() };
        let ps = self.expr(&ast, &cx);
        self.expr = saved;
        ps
    }

    fn roam(&self, text: impl std::fmt::Display) -> Ps {
        Ps::roaming(format!("{}: {text}", self.place()))
    }

    /// The general rules (section 19.8.1); one: the construct is a call of a built-in function whose result has at
    /// most one item; t: the construct's static type.
    fn general(&self, ops: Vec<Opd>, one: bool, t: u16) -> Ps {
        let mut consuming: Vec<(usize, Sweep)> = Vec::new();
        for (i, o) in ops.iter().enumerate() {
            let s = adjusted(o);
            if s == FreeRanging {
                if let Some(why) = &o.ps.why {
                    return Ps { why: Some(why.clone()), ..Ps::roaming("") };
                }
                return match (o.ps.p, o.u) {
                    (_, Navigation) => self.roam("a streamed node is used where it could be navigated in any direction (a variable, a parameter, or an argument that takes nodes)"),
                    (Climbing, Absorption) => self.roam("the content of an ancestor of a streamed node would be needed"),
                    _ => self.roam(format!("an operand is {} and {}", posture_name(o.ps.p), sweep_name(o.ps.s))),
                };
            }
            if s == Consuming || (o.u == Transmission && o.ps.p != Grounded) {
                consuming.push((i, s));
            }
        }
        match consuming.len() {
            0 => Ps::grounded(t),
            1 => {
                let (i, s) = consuming[0];
                let o = &ops[i];
                if o.higher {
                    self.roam("an operand that is evaluated repeatedly (a predicate, a loop's body, or a for, some or every clause) reads the streamed input")
                } else if matches!(o.u, Absorption | Inspection) {
                    Ps::new(Grounded, Consuming, t)
                } else if o.ps.p == Crawling && one {
                    Ps::new(Striding, s, t)
                } else {
                    Ps::new(o.ps.p, s, t)
                }
            }
            _ => {
                let group = ops[consuming[0].0].group;
                if group != 0 && consuming.iter().all(|&(i, _)| ops[i].group == group) {
                    let mut p = ops[consuming[0].0].ps.p;
                    let mut s = Motionless;
                    for &(i, si) in &consuming {
                        p = combined(p, ops[i].ps.p);
                        s = s.max(si);
                    }
                    if p == Roaming {
                        return self.roam("the branches return streamed nodes in different ways");
                    }
                    return Ps::new(p, s, t);
                }
                let p0 = ops[consuming[0].0].ps.p;
                if consuming.iter().all(|&(i, s)| s == Motionless && ops[i].ps.p == p0) {
                    return Ps::new(p0, Motionless, t);
                }
                self.roam("more than one operand reads the streamed input")
            }
        }
    }

    fn expr(&mut self, a: &Ast, cx: &Cx) -> Ps {
        match a.kind {
            K::Integer | K::Decimal | K::Double => Ps::grounded(NUMERIC),
            K::String => Ps::grounded(STRING),
            K::Empty => Ps::grounded(0),
            K::Placeholder => Ps::grounded(ANY),
            K::ContextItem => cx.context_item(),
            K::VarRef => {
                let uri = self.uri(&a.name, false);
                match self.vars.iter().rev().find(|v| v.uri == uri && v.local == a.name.local) {
                    Some(v) => match v.stream {
                        Some((p, s)) => {
                            self.stream_refs += 1;
                            if cx.higher || cx.moved {
                                self.roam("the streaming parameter is referred to where it would be read more than once")
                            } else {
                                Ps::new(p, s, v.t)
                            }
                        }
                        None => Ps::grounded(v.t),
                    },
                    None => Ps::grounded(ANY),
                }
            }
            K::FunctionCall => {
                let mut args = Vec::new();
                for x in &a.children {
                    args.push((self.expr(x, cx), x.kind == K::Placeholder));
                }
                self.call(&a.name, args, cx)
            }
            K::NamedFunctionRef => {
                let uri = self.uri(&a.name, true);
                let arity: usize = a.text.parse().unwrap_or(0);
                let focus = BUILTINS.iter().any(|b| b.ns == uri && b.local == a.name.local && b.arity == arity && b.flags & F_FOCUS != 0);
                if focus && cx.p != Grounded { self.roam(format!("a reference to the focus-dependent function {}#{arity}", a.name)) } else { Ps::grounded(FUNCTION) }
            }
            K::InlineFunction => {
                let mark = self.vars.len();
                let refs = self.stream_refs;
                let n = a.children.len();
                for p in &a.children[..n.saturating_sub(1)] {
                    let t = p.seq_type.as_deref().map_or(ANY, |st| self.type_of_here(st));
                    let uri = self.uri(&p.name, false);
                    self.vars.push(Var { uri, local: p.name.local.clone(), t, stream: None });
                }
                if let Some(body) = a.children.last() {
                    let bcx = Cx { higher: true, moved: true, group: None, ..Cx::new(Grounded, 0) };
                    let _ = self.expr(body, &bcx);
                }
                self.vars.truncate(mark);
                if self.stream_refs != refs { self.roam("an inline function refers to the streaming parameter") } else { Ps::grounded(FUNCTION) }
            }
            K::MapConstructor => {
                // As the equivalent xsl:map of xsl:map-entry instructions (section 19.8.8.19): each entry grounded,
                // the widest sweep of them.
                let mut widest = Motionless;
                for entry in &a.children {
                    if entry.children.len() == 2 {
                        let ops = vec![Opd::of(self.expr(c(entry, 0), cx), Absorption), Opd::of(self.expr(c(entry, 1), cx), Navigation)];
                        let ps = self.general(ops, false, FUNCTION);
                        if ps.bad() {
                            return ps;
                        }
                        widest = widest.max(ps.s);
                    }
                }
                Ps::new(Grounded, widest, FUNCTION)
            }
            K::SquareArray | K::CurlyArray => {
                let mut ops = Vec::new();
                for x in &a.children {
                    ops.push(Opd::of(self.expr(x, cx), Navigation));
                }
                self.general(ops, false, FUNCTION)
            }
            K::UnaryLookup => {
                let mut ops = vec![Opd::of(cx.context_item(), Inspection)];
                if let Some(k) = a.children.first() {
                    ops.push(Opd::of(self.expr(k, cx), Absorption));
                }
                self.general(ops, false, ANY)
            }
            K::Postfix => self.postfix(a, cx),
            K::Path => self.path(a, cx),
            K::Root => {
                let root = self.root_of(cx.context_item());
                self.general(vec![Opd::of(root, Transmission)], false, DOC)
            }
            K::Step => self.step(a, cx),
            K::Sequence => {
                let mut ops = Vec::new();
                let mut t = 0;
                for x in &a.children {
                    let ps = self.expr(x, cx);
                    t |= ps.t;
                    ops.push(Opd::of(ps, Transmission));
                }
                self.general(ops, false, t)
            }
            K::For | K::Let | K::Some | K::Every => {
                let seq = self.expr(c(a, 0), cx);
                if a.kind == K::For && seq.p != Grounded {
                    return if seq.bad() { seq } else { self.roam("a for expression binds its variable to streamed nodes") };
                }
                let uri = self.uri(&a.name, false);
                self.vars.push(Var { uri, local: a.name.local.clone(), t: seq.t, stream: None });
                let higher = a.kind != K::Let;
                let bcx = if higher { cx.higher() } else { cx.clone() };
                let body = self.expr(c(a, 1), &bcx);
                self.vars.pop();
                let (u, t) = match a.kind {
                    K::Some | K::Every => (Inspection, BOOLEAN),
                    _ => (Transmission, body.t),
                };
                let ops = vec![Opd::of(seq, Navigation), Opd { ps: body, u, higher, group: 0 }];
                self.general(ops, false, t)
            }
            K::If => {
                let group = self.group();
                let cond = self.expr(c(a, 0), cx);
                let then = self.expr(c(a, 1), cx);
                let other = self.expr(c(a, 2), cx);
                let t = then.t | other.t;
                let ops = vec![Opd::of(cond, Inspection), Opd { ps: then, u: Transmission, higher: false, group }, Opd { ps: other, u: Transmission, higher: false, group }];
                self.general(ops, false, t)
            }
            K::Or | K::And => self.operands(a, cx, Inspection, BOOLEAN),
            K::GeneralCompare | K::ValueCompare => self.operands(a, cx, Absorption, BOOLEAN),
            K::NodeCompare => self.operands(a, cx, Inspection, BOOLEAN),
            K::Concat => self.operands(a, cx, Absorption, STRING),
            K::Range | K::Unary => self.operands(a, cx, Absorption, NUMERIC),
            K::Additive | K::Multiplicative => self.operands(a, cx, Absorption, ATOMIC),
            K::CastableAs => self.operands(a, cx, Absorption, BOOLEAN),
            K::CastAs => {
                let t = a.seq_type.as_deref().map_or(ATOMIC, |st| self.type_of_here(st));
                self.operands(a, cx, Absorption, t)
            }
            K::InstanceOf => {
                let u = if a.seq_type.as_deref().is_some_and(document_element) { Absorption } else { Inspection };
                self.operands(a, cx, u, BOOLEAN)
            }
            K::TreatAs => {
                if a.seq_type.as_deref().is_some_and(document_element) {
                    return self.roam("treat as document-node(element(...)) needs the whole document");
                }
                let t = a.seq_type.as_deref().map_or(ANY, |st| self.type_of_here(st));
                self.operands(a, cx, Transmission, t)
            }
            K::Union | K::IntersectExcept => {
                let mut acc = self.expr(c(a, 0), cx);
                for (i, x) in a.children.iter().enumerate().skip(1) {
                    let right = self.expr(x, cx);
                    let op = if a.kind == K::Union { "union" } else { a.ops.get(i - 1).map_or("intersect", String::as_str) };
                    acc = self.union(acc, right, op);
                }
                acc
            }
            K::SimpleMap => {
                let mut acc = self.expr(c(a, 0), cx);
                for x in a.children.iter().skip(1) {
                    if acc.bad() {
                        return acc;
                    }
                    let right = self.expr(x, &cx.focus(acc.p, acc.t));
                    if right.bad() {
                        return right;
                    }
                    acc = Ps::new(right.p, acc.s.max(right.s), right.t);
                }
                acc
            }
            K::Arrow => {
                let mut acc = self.expr(c(a, 0), cx);
                for call in a.children.iter().skip(1) {
                    if call.kind == K::FunctionCall {
                        let mut args = vec![(acc, false)];
                        for x in &call.children {
                            args.push((self.expr(x, cx), x.kind == K::Placeholder));
                        }
                        acc = self.call(&call.name, args, cx);
                    } else {
                        let mut ops = Vec::new();
                        if let Some(f) = call.children.first() {
                            ops.push(Opd::of(self.expr(f, cx), Inspection));
                        }
                        ops.push(Opd::of(acc, Absorption));
                        for x in call.children.iter().skip(1) {
                            ops.push(Opd::of(self.expr(x, cx), Absorption));
                        }
                        acc = self.general(ops, false, ANY);
                    }
                }
                acc
            }
            K::DynamicCall => {
                let mut ops = Vec::new();
                for (i, x) in a.children.iter().enumerate() {
                    // The arguments' usages come from the function's signature, which the analysis does not
                    // track: taken as absorption (the lenient view, as for a map or array lookup).
                    ops.push(Opd::of(self.expr(x, cx), if i == 0 { Inspection } else { Absorption }));
                }
                self.general(ops, false, ANY)
            }
            K::Param | K::MapEntry | K::Predicate | K::Arguments | K::Lookup => Ps::grounded(ANY),
            // XQuery's own expressions: not in a stylesheet's XPath.
            _ => self.roam("an expression of XQuery"),
        }
    }

    fn type_of_here(&self, st: &SequenceType) -> u16 {
        match st.kind {
            SK::Atomic => atomic_type(&self.uri(&st.atomic, false), &st.atomic.local),
            SK::EmptySequence => 0,
            SK::Item => ANY,
            SK::KindTest => test_type(Axis::SelfAxis, st.kind_test.as_deref()),
            _ => FUNCTION,
        }
    }

    /// The general rules with each child of a an operand with usage u.
    fn operands(&mut self, a: &Ast, cx: &Cx, u: Usage, t: u16) -> Ps {
        let mut ops = Vec::new();
        for x in &a.children {
            ops.push(Opd::of(self.expr(x, cx), u));
        }
        self.general(ops, false, t)
    }

    /// union, intersect and except (section 19.8.8.4).
    fn union(&self, l: Ps, r: Ps, op: &str) -> Ps {
        let t = match op {
            "union" => l.t | r.t,
            "intersect" => l.t & r.t,
            _ => l.t,
        };
        if l.bad() {
            return l;
        }
        if r.bad() {
            return r;
        }
        if l.p == Grounded && l.s == Motionless {
            return Ps { t, ..r };
        }
        if r.p == Grounded && r.s == Motionless {
            return Ps { t, ..l };
        }
        match (l.p, r.p) {
            (Climbing, Climbing) => Ps::new(Climbing, l.s.max(r.s), t),
            (Striding | Crawling, Striding | Crawling) => Ps::new(Crawling, l.s.max(r.s), t),
            _ => self.roam(format!("{op} joins {} and {} nodes", posture_name(l.p), posture_name(r.p))),
        }
    }

    /// root(x) (section 19.8.9.20), the root also being what a leading "/" starts from.
    fn root_of(&self, x: Ps) -> Ps {
        if x.bad() {
            return x;
        }
        if x.p == Grounded {
            return Ps::new(Grounded, x.s, DOC);
        }
        if x.t & NODE == DOC && x.p == Striding {
            return Ps::new(Striding, x.s, DOC);
        }
        Ps::new(Climbing, x.s, DOC)
    }

    fn postfix(&mut self, a: &Ast, cx: &Cx) -> Ps {
        let mut acc = self.expr(&a.children[0], cx);
        for x in a.children.iter().skip(1) {
            match x.kind {
                K::Predicate => {
                    let Some(p) = x.children.first() else { continue };
                    if acc.bad() {
                        return acc;
                    }
                    let ps = self.expr(p, &cx.focus(acc.p, acc.t));
                    let pt = predicate_type(p, &ps);
                    if acc.p == Crawling && pt != 0 && pt & !NUMERIC == 0 && focus_independent(p) {
                        acc = Ps::new(Striding, acc.s, acc.t);
                    } else if ps.p != Roaming && ps.s == Motionless {
                        // The posture and sweep of the base.
                    } else if ps.why.is_some() {
                        return ps;
                    } else {
                        return self.roam("a predicate reads the streamed input");
                    }
                }
                K::Arguments => {
                    let mut ops = vec![Opd::of(acc, Inspection)];
                    for y in &x.children {
                        ops.push(Opd::of(self.expr(y, cx), Absorption));
                    }
                    acc = self.general(ops, false, ANY);
                }
                K::Lookup => {
                    let mut ops = vec![Opd::of(acc, Inspection)];
                    if let Some(k) = x.children.first() {
                        ops.push(Opd::of(self.expr(k, cx), Absorption));
                    }
                    acc = self.general(ops, false, ANY);
                }
                _ => {}
            }
        }
        acc
    }

    /// A path expression (section 19.8.8.9), taken as binary and left-associative.
    fn path(&mut self, a: &Ast, cx: &Cx) -> Ps {
        let ch = &a.children;
        let (mut acc, start) = if ch[0].kind == K::Root { (self.root_of(cx.context_item()), 1) } else { (self.expr(&ch[0], cx), 0) };
        let mut i = 0;
        while i + 1 < ch.len() {
            i += 1;
            if acc.bad() {
                return acc;
            }
            // descendant-or-self::node()/child::X is descendant::X when X has no positional predicate (the
            // rewrite of "//" that section 19.8.8.9 expects to be made before the analysis).
            let right = if any_node_step(&ch[i]) && ch.get(i + 1).is_some_and(|n| n.kind == K::Step && n.axis == Axis::Child && !n.children.iter().any(|p| positional(p))) {
                i += 1;
                self.step_on(&ch[i], Axis::Descendant, &cx.focus(acc.p, acc.t))
            } else {
                self.expr(&ch[i], &cx.focus(acc.p, acc.t))
            };
            let mut ps = Ps { p: right.p, s: acc.s.max(right.s), t: right.t, why: right.why.clone() };
            if right.p == Roaming && i > start && self.scanning(&ch[start..=i]) {
                ps = Ps::new(if right.t & ELEM != 0 { Crawling } else { Striding }, Consuming, right.t);
            }
            acc = ps;
        }
        acc
    }

    /// Whether steps form a scanning expression: a relative path that is a motionless pattern (section 19.8.8.9).
    fn scanning(&mut self, steps: &[Box<Ast>]) -> bool {
        for (i, s) in steps.iter().enumerate() {
            match s.kind {
                K::ContextItem if i == 0 => {}
                K::Step => {
                    if !matches!(s.axis, Axis::Child | Axis::Descendant | Axis::DescendantOrSelf | Axis::Attribute | Axis::SelfAxis | Axis::Namespace) {
                        return false;
                    }
                    let saved = self.expr.clone();
                    let ok = self.pattern_predicates(s, pattern_step_type(s)).is_ok();
                    self.expr = saved;
                    if !ok {
                        return false;
                    }
                }
                _ => return false,
            }
        }
        true
    }

    /// An axis step (section 19.8.8.10).
    fn step(&mut self, a: &Ast, cx: &Cx) -> Ps {
        self.step_on(a, a.axis, cx)
    }

    /// An axis step taken on the given axis.
    fn step_on(&mut self, a: &Ast, axis: Axis, cx: &Cx) -> Ps {
        let t = step_type(axis, a.test.as_deref(), cx.t);
        if cx.p == Grounded {
            for pred in &a.children {
                if let Some(p) = pred.children.first() {
                    let ps = self.expr(p, &cx.focus(Grounded, t));
                    if ps.bad() {
                        return ps;
                    }
                    if ps.s != Motionless {
                        return self.roam("a predicate reads the streamed input");
                    }
                }
            }
            return Ps::grounded(t);
        }
        if cx.p == Roaming {
            return self.roam(format!("the {} axis is used from a node that is not streamable here", axis_name(axis)));
        }
        if t == 0 {
            return Ps::grounded(0);
        }
        if cx.p == Striding && matches!(axis, Axis::Descendant | Axis::DescendantOrSelf) {
            for pred in &a.children {
                if let Some(p) = pred.children.first() {
                    let ps = self.expr(p, &cx.focus(Crawling, t));
                    let pt = predicate_type(p, &ps);
                    if pt != 0 && pt & !NUMERIC == 0 && focus_independent(p) {
                        return Ps::new(Striding, Consuming, t);
                    }
                }
            }
        }
        let elements = t & ELEM != 0;
        let (p, s) = match (cx.p, axis) {
            (Climbing, Axis::SelfAxis | Axis::Parent | Axis::Ancestor | Axis::AncestorOrSelf) => (Climbing, Motionless),
            (Climbing | Striding | Crawling, Axis::Attribute | Axis::Namespace) => (Striding, Motionless),
            (Striding | Crawling, Axis::Parent | Axis::Ancestor | Axis::AncestorOrSelf) => (Climbing, Motionless),
            (Striding, Axis::SelfAxis) => (Striding, Motionless),
            (Striding, Axis::Child) => (Striding, Consuming),
            (Striding, Axis::Descendant | Axis::DescendantOrSelf) => (if elements { Crawling } else { Striding }, Consuming),
            (Crawling, Axis::SelfAxis) => (if elements { Crawling } else { Striding }, Motionless),
            _ => return self.roam(format!("the {} axis cannot be followed from a {} node", axis_name(axis), posture_name(cx.p))),
        };
        for pred in &a.children {
            if let Some(x) = pred.children.first() {
                let ps = self.expr(x, &cx.focus(p, t));
                if ps.bad() {
                    return ps;
                }
                if ps.s != Motionless {
                    return self.roam("a predicate reads the streamed input");
                }
            }
        }
        Ps::new(p, s, t)
    }

    /// A static function call (section 19.8.8.14); args: each argument's posture and sweep, and whether it is a
    /// placeholder ("?").
    fn call(&mut self, name: &QName, args: Vec<(Ps, bool)>, cx: &Cx) -> Ps {
        let uri = self.uri(name, true);
        let local = name.local.as_str();
        let arity = args.len();
        let partial = args.iter().any(|(_, ph)| *ph);
        if uri == XS && arity == 1 {
            let t = atomic_type(XS, local);
            return self.general(args.into_iter().map(|(ps, _)| Opd::of(ps, Absorption)).collect(), true, t);
        }
        if let Some(i) = self.ix.functions.iter().position(|(k, _)| k.0 == uri && k.1 == local && k.2 == arity) {
            return self.user_call(i, args, partial);
        }
        let Some(b) = BUILTINS.iter().find(|b| b.ns == uri && b.local == local && b.arity == arity) else {
            // A function the analysis does not know (an extension function): its arguments inspected.
            let ops = args.into_iter().map(|(ps, _)| Opd::of(ps, Inspection)).collect();
            return self.general(ops, false, ANY);
        };
        if partial && b.flags & F_FOCUS != 0 && cx.p != Grounded {
            return self.roam(format!("a partial application of the focus-dependent function {name}"));
        }
        if b.flags & F_SPECIAL != 0 && uri == FN_NAMESPACE
            && let Some(ps) = self.special(local, &args, cx)
        {
            return ps;
        }
        let mut ops = Vec::new();
        let mut transmitted = 0;
        let mut any_transmitted = false;
        for (i, (ps, ph)) in args.into_iter().enumerate() {
            if ph {
                continue;
            }
            let u = usage_letter(b.usages.as_bytes().get(i).copied());
            if u == Transmission {
                transmitted |= ps.t;
                any_transmitted = true;
            }
            ops.push(Opd::of(ps, u));
        }
        if !b.implicit.is_empty() {
            let u = usage_letter(b.implicit.as_bytes().first().copied());
            ops.push(Opd::of(cx.context_item(), u));
        }
        let t = if partial { FUNCTION } else if any_transmitted { b.result & transmitted } else { b.result };
        self.general(ops, b.flags & F_ONE != 0, t)
    }

    /// The built-in functions with rules of their own (section 19.8.9); None: the general rules apply.
    fn special(&mut self, local: &str, args: &[(Ps, bool)], cx: &Cx) -> Option<Ps> {
        let first = args.first().map(|(ps, _)| ps.clone());
        Some(match local {
            "current" => {
                if cx.pattern {
                    Ps::new(Climbing, Motionless, cx.outer_t)
                } else if cx.outer_p == Grounded {
                    Ps::grounded(cx.outer_t)
                } else if cx.higher {
                    Ps::new(Climbing, Motionless, cx.outer_t)
                } else if cx.outer_p == Roaming {
                    self.roam("current() is not streamable here")
                } else {
                    Ps::new(cx.p, Motionless, cx.outer_t)
                }
            }
            "current-group" => match &cx.group {
                Some(g) => g.clone(),
                None => self.roam("current-group() is used where it would be read more than once, or outside xsl:for-each-group"),
            },
            "current-grouping-key" | "current-merge-key" | "current-merge-group" => Ps::grounded(ANY),
            "accumulator-before" => {
                let name = first.unwrap_or_else(|| Ps::grounded(STRING));
                if name.s != Motionless || name.p == Roaming {
                    return Some(self.roam("the accumulator's name is read from the streamed input"));
                }
                Ps::grounded(ANY)
            }
            "accumulator-after" => {
                let name = first.unwrap_or_else(|| Ps::grounded(STRING));
                let s = if name.s != Motionless || name.p == Roaming {
                    FreeRanging
                } else if cx.p == Grounded || cx.t & (DOC | ELEM) == 0 {
                    Motionless
                } else if cx.phase == Some(true) {
                    FreeRanging
                } else if cx.phase == Some(false) {
                    Motionless
                } else if !cx.in_sc || cx.moved {
                    FreeRanging
                } else if cx.after {
                    Motionless
                } else {
                    Consuming
                };
                if s == FreeRanging {
                    return Some(self.roam("accumulator-after() is called where the accumulator's value after the node is not yet known"));
                }
                Ps::new(Grounded, s, ANY)
            }
            "last" => {
                if matches!(cx.p, Striding | Crawling | Roaming) {
                    return Some(self.roam("last() needs the length of a sequence of streamed nodes"));
                }
                Ps::grounded(NUMERIC)
            }
            "position" => Ps::grounded(NUMERIC),
            "outermost" => {
                let x = first?;
                let ps = self.general(vec![Opd::of(x.clone(), Transmission)], false, x.t);
                if ps.p == Crawling { Ps { p: Striding, ..ps } } else { ps }
            }
            "innermost" | "reverse" => {
                let x = first?;
                let t = x.t;
                self.general(vec![Opd::of(x, Navigation)], false, t)
            }
            "root" => {
                let x = match first {
                    Some(x) => x,
                    None => cx.context_item(),
                };
                let root = self.root_of(x);
                Ps { t: NODE, ..root }
            }
            _ => return None,
        })
    }

    /// A call of a stylesheet function (section 19.8.5): the rules of its category.
    fn user_call(&mut self, i: usize, args: Vec<(Ps, bool)>, partial: bool) -> Ps {
        let info = &self.ix.functions[i].1;
        let category = info.category;
        let params = info.params.clone();
        let result = info.result;
        let Some(first) = args.first().map(|a| a.0.clone()) else { return Ps::grounded(result) };
        if partial {
            if category != Category::Unclassified && !args[0].1 && first.p != Grounded {
                return self.roam("a partial application of a streamable function to streamed nodes");
            }
            let ops = args.into_iter().enumerate().filter(|(_, (_, ph))| !ph).map(|(j, (ps, _))| Opd::of(ps, usage_of_type(params.get(j).map_or(ANY, |p| p.0)))).collect();
            return self.general(ops, false, FUNCTION);
        }
        let rest = |s: &Self, first_usage: Option<Usage>| -> Vec<Opd> {
            let _ = s;
            args.iter()
                .enumerate()
                .filter(|(j, _)| first_usage.is_some() || *j > 0)
                .map(|(j, (ps, _))| {
                    let u = if j == 0 { first_usage.unwrap_or(Navigation) } else { usage_of_type(params.get(j).map_or(ANY, |p| p.0)) };
                    Opd::of(ps.clone(), u)
                })
                .collect()
        };
        match category {
            Category::Unclassified => {
                let ops = args.iter().enumerate().map(|(j, (ps, _))| Opd::of(ps.clone(), usage_of_type(params.get(j).map_or(ANY, |p| p.0)))).collect();
                self.general(ops, false, result)
            }
            Category::Absorbing => {
                if first.p == Crawling {
                    return self.roam("an absorbing function is given nodes that may nest");
                }
                let ops = rest(self, Some(Absorption));
                self.general(ops, false, result)
            }
            Category::Inspection => {
                let ops = rest(self, Some(Inspection));
                self.general(ops, false, result)
            }
            Category::Filter => {
                let ops = rest(self, Some(Transmission));
                self.general(ops, false, result)
            }
            Category::ShallowDescent | Category::DeepDescent => {
                let t0 = params.first().map_or(ANY, |p| p.0);
                let p0 = self.type_adjusted(first.clone(), t0);
                if !matches!(p0.p, Striding | Grounded) {
                    return if p0.why.is_some() { p0 } else { self.roam("a descent function is given nodes that are not striding") };
                }
                let others = rest(self, None);
                let p1 = if others.is_empty() { Ps::grounded(ANY) } else { self.general(others, false, ANY) };
                if p1.p != Grounded {
                    return self.roam("the other arguments of a descent function return streamed nodes");
                }
                if (p0.s == Consuming && p1.s == Consuming) || p0.s == FreeRanging || p1.s == FreeRanging {
                    return self.roam("more than one argument of a descent function reads the streamed input");
                }
                if p0.p == Grounded {
                    return Ps::new(Grounded, p0.s.max(p1.s), result);
                }
                let s = if t0 & (DOC | ELEM) == 0 || first.t & (DOC | ELEM) == 0 { p0.s } else { Consuming };
                Ps::new(if category == Category::DeepDescent { Crawling } else { p0.p }, s, result)
            }
            Category::Ascent => {
                let ops = rest(self, Some(Inspection));
                let ps = self.general(ops, false, result);
                if ps.bad() {
                    return ps;
                }
                if ps.s != Motionless {
                    return self.roam("an ascent function's arguments read the streamed input");
                }
                // The general rules make the call grounded, yet the body may return the ancestors it climbs to: the
                // call is climbing when it is given streamed nodes and may return nodes (xslt30-test su-ascent-903).
                if ps.p == Grounded && (first.p == Grounded || result & NODE == 0) { Ps::grounded(result) } else { Ps::new(Climbing, Motionless, result) }
            }
        }
    }
}

/// Child i of an expression.
fn c(a: &Ast, i: usize) -> &Ast {
    &a.children[i]
}

fn sweep_name(s: Sweep) -> &'static str {
    match s {
        Motionless => "motionless",
        Consuming => "consuming",
        FreeRanging => "free-ranging",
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
        Axis::Attribute | Axis::AttributeTop => "attribute",
        Axis::Namespace | Axis::NamespaceTop => "namespace",
        Axis::SelfAxis => "self",
        Axis::Top => "top",
    }
}

fn usage_letter(b: Option<u8>) -> Usage {
    match b {
        Some(b'A') => Absorption,
        Some(b'T') => Transmission,
        Some(b'N') => Navigation,
        _ => Inspection,
    }
}

/// Whether a step is descendant-or-self::node() with no predicate.
fn any_node_step(s: &Ast) -> bool {
    s.kind == K::Step && s.axis == Axis::DescendantOrSelf && s.children.is_empty() && s.test.as_deref().is_none_or(|t| t.kind == NK::AnyKind)
}

/// Whether a predicate may select by position (a numeric expression, or one that calls position() or last()).
fn positional(pred: &Ast) -> bool {
    pred.children.first().is_none_or(|p| matches!(p.kind, K::Integer | K::Decimal | K::Double | K::Additive | K::Multiplicative | K::Unary | K::VarRef) || calls_positional(p))
}

/// The type of a step in a pattern: what it can match.
fn pattern_step_type(s: &Ast) -> u16 {
    let test = s.test.as_deref();
    match s.axis {
        Axis::Attribute => ATTR & test_type(Axis::Attribute, test),
        Axis::Namespace => NSNODE & test_type(Axis::Namespace, test),
        Axis::Child | Axis::Descendant => match test.map(|t| t.kind) {
            None | Some(NK::AnyKind) => CHILDREN,
            _ => test_type(Axis::Child, test),
        },
        _ => test_type(s.axis, test),
    }
}

/// The static type of a predicate's expression: an arithmetic expression in a predicate is numeric (section 19.1).
fn predicate_type(p: &Ast, ps: &Ps) -> u16 {
    if matches!(p.kind, K::Additive | K::Multiplicative | K::Unary) { NUMERIC } else { ps.t }
}

/// Whether a type is document-node(element(...)) (sections 19.8.8.5 and 19.8.8.6).
fn document_element(st: &SequenceType) -> bool {
    st.kind == SK::KindTest && st.kind_test.as_deref().is_some_and(|t| t.kind == NK::Document && t.document_element.is_some())
}

/// Whether an expression depends on the focus it is evaluated with: neither it nor an operand with the same focus is
/// ".", an axis step or a call of a focus-dependent function.
fn focus_independent(a: &Ast) -> bool {
    let mut pending = vec![a];
    while let Some(x) = pending.pop() {
        match x.kind {
            K::ContextItem | K::Step | K::Root | K::UnaryLookup => return false,
            K::FunctionCall | K::NamedFunctionRef => {
                let arity = if x.kind == K::FunctionCall { x.children.len() } else { x.text.parse().unwrap_or(0) };
                let local = x.name.local.as_str();
                if (x.name.prefix.is_empty() || x.name.prefix == "fn") && BUILTINS.iter().any(|b| b.ns == FN_NAMESPACE && b.local == local && b.arity == arity && b.flags & F_FOCUS != 0) {
                    return false;
                }
                pending.extend(x.children.iter().map(|c| &**c));
            }
            K::Path | K::SimpleMap | K::Postfix => {
                if let Some(f) = x.children.first() {
                    pending.push(f);
                }
                if x.kind == K::Postfix {
                    for y in x.children.iter().skip(1) {
                        if y.kind != K::Predicate {
                            pending.extend(y.children.iter().map(|c| &**c));
                        }
                    }
                }
            }
            K::InlineFunction => {}
            _ => pending.extend(x.children.iter().map(|c| &**c)),
        }
    }
    true
}

/// Whether an expression calls position(), last() or function-lookup() other than in a nested predicate.
fn calls_positional(a: &Ast) -> bool {
    let mut pending = vec![a];
    while let Some(x) = pending.pop() {
        match x.kind {
            K::FunctionCall | K::NamedFunctionRef if matches!(x.name.local.as_str(), "position" | "last" | "function-lookup") && (x.name.prefix.is_empty() || x.name.prefix == "fn") => return true,
            K::Predicate => {}
            K::Step => {}
            _ => pending.extend(x.children.iter().map(|c| &**c)),
        }
    }
    false
}

/// The expressions in an attribute or text value template ("{{" and "}}" stand for braces).
fn avt_expressions(text: &str) -> Vec<String> {
    let chars: Vec<char> = text.chars().collect();
    let mut out = Vec::new();
    let mut i = 0;
    while i < chars.len() {
        match chars[i] {
            '{' if chars.get(i + 1) == Some(&'{') => i += 2,
            '}' if chars.get(i + 1) == Some(&'}') => i += 2,
            '{' => {
                let mut depth = 0;
                let mut quote: Option<char> = None;
                let mut j = i + 1;
                let mut expr = String::new();
                while j < chars.len() {
                    let ch = chars[j];
                    if let Some(q) = quote {
                        if ch == q {
                            quote = None;
                        }
                    } else if ch == '"' || ch == '\'' {
                        quote = Some(ch);
                    } else if ch == '{' {
                        depth += 1;
                    } else if ch == '}' {
                        if depth == 0 {
                            break;
                        }
                        depth -= 1;
                    }
                    expr.push(ch);
                    j += 1;
                }
                out.push(expr);
                i = j + 1;
            }
            _ => i += 1,
        }
    }
    out
}
