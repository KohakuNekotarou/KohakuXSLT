//! Compiling the syntax tree into the expression tree - names resolved in the static context (namespace prefixes,
//! variables to slots, function names to their definitions), literals made values, the static errors raised - and
//! evaluating it. What this version does not do yet is KXNI0001.

use std::sync::Arc;

use super::ast::{Ast, AstKind, NodeTestKind, SequenceType};
use super::compat::{converts, make_compat_arithmetic, make_compat_function_call, make_compat_general_compare, make_compat_range, make_compat_unary};
use super::context::{CODEPOINT_COLLATION, DynamicContext, FN_NAMESPACE, Focus, StaticContext};
use super::expr::{ExprPtr, NamespacesPtr, Predicate, PredicateKind, StaticNamespaces};
use super::expr_call::{ArrowStep, make_arrow_chain, make_function_call};
use super::expr_core::*;
use super::expr_functions::{CaptureSource, make_inline_function, make_named_function_ref, make_partial_static_call, make_raise};
use super::expr_maps::{KeySpec, PostfixOp, make_curly_array, make_map_constructor, make_postfix, make_square_array, make_unary_lookup};
use super::expr_path::{NodeOp, SetOp, make_axis_step, make_intersect_except, make_node_compare, make_path, make_root, make_union};
use super::expr_types::{CastTarget, CastTargetKind, make_cast, make_instance_of, make_treat_as};
use super::focus::reads_focus;
use super::function_item::{FunctionSignature, InlineBody};
use super::functions::{CallSite, FunctionDef, core_functions, function_item_name, is_not_built_yet};
use super::node_test::{NodeTestC, resolve_node_test, resolve_uri};
use super::parser::parse_xpath;
use super::sequence_types::{SeqTypeC, list_item_type, resolve_sequence_type};
use crate::core::decimal::Decimal;
use crate::core::double::parse_double;
use crate::core::error::{Place, XPathError};
use crate::core::integer::Integer;
use crate::tree::Axis;
use crate::xdm::item::{Atomic, QNameValue, Sequence};
use crate::xdm::operators::{ArithOp, CompareOp};
use crate::xdm::types::{Type, XS_NAMESPACE};
use crate::xml::XML_NAMESPACE;
use crate::xquery::update::make_updating;

mod prolog;
mod query;
pub use prolog::{LOCAL_NAMESPACE, compile_xquery};
pub(crate) use prolog::{Externals, Query};

/// An expression compiled against a static context: immutable, so one may be evaluated any number of times, and in
/// several dynamic contexts at once (it is Send and Sync).
pub struct CompiledXPath {
    root: ExprPtr,
    slot_count: u32,
    external_count: usize,
    /// The external variables (indexes into StaticContext::variables) the expression refers to, in order.
    used_externals: Vec<usize>,
    /// A query's serialization parameters, from its output declarations (None for an XPath expression).
    output: Option<crate::serialize::SerializationParams>,
    /// A query whose body is an updating expression (XQuery Update Facility 3.0 section 2.4).
    updating: bool,
}

impl CompiledXPath {
    /// The serialization parameters a query's output declarations set (the defaults when it has none); None for an
    /// XPath expression.
    pub fn output(&self) -> Option<&crate::serialize::SerializationParams> {
        self.output.as_ref()
    }

    /// Whether the query's body is an updating expression: what it gives is a pending update list.
    pub fn is_updating(&self) -> bool {
        self.updating
    }

    /// The external variables the expression refers to: a host need give values to these only (XSLT's local and
    /// global variables, of which an expression sees many and uses few).
    pub fn used_externals(&self) -> &[usize] {
        &self.used_externals
    }
}

fn place_of(ast: &Ast) -> Place {
    Place { line: ast.line, column: ast.column }
}

fn static_error(code: &str, message: impl Into<String>, at: &Ast) -> XPathError {
    XPathError::at(code, message, place_of(at))
}

/// XUST0001: an updating expression where none may stand.
fn not_updating(at: Place) -> XPathError {
    XPathError::at("XUST0001", "an updating expression is not allowed here", at)
}

/// Whether an updating expression may stand among ast's operands, making ast one (XQuery Update Facility 3.0 sections
/// 2.2, 5.6, 7): a sequence, a conditional's, switch's, typeswitch's and FLWOR's results (their kinds check the other
/// operands), try/catch, an extension or ordered expression, a call's arguments and an arrow's calls (its operand is
/// checked), the constructors, the update expressions themselves. Every other kind's operands are simple.
fn lets_updates_stand(ast: &Ast) -> bool {
    match ast.kind {
        AstKind::Postfix => ast.children[1..].iter().all(|c| c.kind == AstKind::Arguments),
        AstKind::Sequence
        | AstKind::Arrow
        | AstKind::If
        | AstKind::Switch
        | AstKind::Typeswitch
        | AstKind::Flwor
        | AstKind::TryCatch
        | AstKind::Extension
        | AstKind::Ordered
        | AstKind::FunctionCall
        | AstKind::InvokeUpdating
        | AstKind::DirElement
        | AstKind::CompDocument
        | AstKind::CompElement
        | AstKind::CompAttribute
        | AstKind::CompNamespace
        | AstKind::CompText
        | AstKind::CompComment
        | AstKind::CompPi
        | AstKind::Insert
        | AstKind::Delete
        | AstKind::Replace
        | AstKind::Rename
        | AstKind::CopyModify
        | AstKind::TransformWith => true,
        _ => false,
    }
}

fn not_yet(what: &str, at: &Ast) -> XPathError {
    static_error("KXNI0001", format!("{what} not implemented yet"), at)
}

fn compare_op_of(op: &str) -> CompareOp {
    match op {
        "=" | "eq" => CompareOp::Eq,
        "!=" | "ne" => CompareOp::Ne,
        "<" | "lt" => CompareOp::Lt,
        "<=" | "le" => CompareOp::Le,
        ">" | "gt" => CompareOp::Gt,
        _ => CompareOp::Ge,
    }
}

fn arith_op_of(op: &str) -> ArithOp {
    match op {
        "+" => ArithOp::Add,
        "-" => ArithOp::Subtract,
        "*" => ArithOp::Multiply,
        "div" => ArithOp::Divide,
        "idiv" => ArithOp::IntegerDivide,
        _ => ArithOp::Mod,
    }
}

struct Binding {
    uri: String,
    local: String,
    slot: u32,
    /// Which variable it is (a capture of it in an inner function is found by this).
    id: u32,
}

/// A variable of an outer frame that an inner function's body uses: the slot it takes in the inner frame, and
/// where its value is in the frame around (or the host's variable) when the function is made.
struct Capture {
    id: u32,
    slot: u32,
    source: CaptureSource,
}

/// The variables of the expression itself (the first frame) or of an inline function's body: their slots.
#[derive(Default)]
struct Frame {
    /// The local variables in scope, innermost last.
    scope: Vec<Binding>,
    slot_count: u32,
    captures: Vec<Capture>,
}

/// The binding ids of the host's variables, apart from those of local ones.
const EXTERNAL_IDS: u32 = u32::MAX / 2;

struct Compiler<'a> {
    /// Owned once a direct element constructor's namespace declarations change it, for what is inside it.
    sc: std::borrow::Cow<'a, StaticContext>,
    namespaces: NamespacesPtr,
    /// The expression's frame, then the frame of each inline function being compiled inside it, innermost last.
    frames: Vec<Frame>,
    next_id: u32,
    /// The external variables referred to so far.
    used_externals: std::collections::BTreeSet<usize>,
    /// XQuery's default order for empty keys ("declare default order empty greatest").
    empty_greatest: bool,
    /// XQuery's copy-namespaces modes (preserve, inherit).
    copy_namespaces: (bool, bool),
    /// The namespace declaration attributes of the direct element constructors around what is compiled, outermost
    /// first: the namespaces of an element built inside them (XQuery 3.1 section 3.9.4).
    enclosing_namespaces: Vec<crate::xml::NamespaceDecl>,
    /// Those namespaces, a prefix declared again taking its latest URI, as the element constructors share them;
    /// made again when they change.
    enclosing_shared: Option<Arc<[crate::xml::NamespaceDecl]>>,
    /// Set just before a direct element constructor that is content of another is compiled: built in place, it
    /// takes none of the bindings namespace fixup made for its parent's names (section 3.9.4).
    nested_direct: bool,
    /// An XQuery prolog's global variables in scope, by expanded name, and the prolog they are in; hidden: the one
    /// whose initializer is compiled, which does not see itself.
    globals: Arc<Globals>,
    hidden: Option<u32>,
    /// Whether an XQuery module is compiled (some errors have XQuery's codes).
    xquery: bool,
    prolog: std::sync::Weak<crate::xquery::prolog::Prolog>,
    /// Where the first updating expression compiled since the current kind's compile began is (XQuery Update
    /// Facility 3.0): compile takes it before each kind and gives it back after, with the kind's own.
    updating: Option<Place>,
}

type C = Result<ExprPtr, XPathError>;

/// The global variables an XQuery module sees: their indices in the prolog, by global_key.
pub(crate) type Globals = std::collections::HashMap<String, u32>;

/// An expanded name as one key: Q{uri}local.
pub(crate) fn global_key(uri: &str, local: &str) -> String {
    format!("Q{{{uri}}}{local}")
}

fn any_sequence() -> SeqTypeC {
    super::function_item::any_sequence()
}

/// The statically known namespaces of sc, as evaluation keeps them.
fn static_namespaces(sc: &StaticContext) -> NamespacesPtr {
    let mut bindings = sc.namespaces.clone();
    bindings.insert("xml".to_owned(), XML_NAMESPACE.to_owned());
    Arc::new(StaticNamespaces { bindings, default_element_namespace: sc.default_element_namespace.clone() })
}

impl<'a> Compiler<'a> {
    fn new(sc: &'a StaticContext) -> Self {
        let namespaces = static_namespaces(sc);
        Self {
            sc: std::borrow::Cow::Borrowed(sc),
            namespaces,
            frames: vec![Frame::default()],
            next_id: 0,
            used_externals: std::collections::BTreeSet::new(),
            empty_greatest: false,
            copy_namespaces: (true, true),
            enclosing_namespaces: Vec::new(),
            enclosing_shared: None,
            nested_direct: false,
            globals: Arc::default(),
            hidden: None,
            xquery: false,
            prolog: std::sync::Weak::new(),
            updating: None,
        }
    }

    fn frame(&mut self) -> &mut Frame {
        let last = self.frames.len() - 1;
        &mut self.frames[last]
    }

    /// A new local variable in the current frame: its slot.
    fn bind(&mut self, uri: String, local: String) -> u32 {
        let id = self.next_id;
        self.next_id += 1;
        let frame = self.frame();
        let slot = frame.slot_count;
        frame.slot_count += 1;
        frame.scope.push(Binding { uri, local, slot, id });
        slot
    }

    /// The slot in the current frame of the variable `id`, whose value is at `source` in frame `owner`: each frame
    /// after the owner captures it (once) from the frame before.
    fn capture(&mut self, owner: usize, id: u32, source: CaptureSource) -> u32 {
        let mut source = source;
        let mut slot = match source {
            CaptureSource::Slot(s) => s,
            CaptureSource::External(_) => 0,
        };
        for f in owner + 1..self.frames.len() {
            let frame = &mut self.frames[f];
            slot = match frame.captures.iter().find(|c| c.id == id) {
                Some(c) => c.slot,
                None => {
                    let s = frame.slot_count;
                    frame.slot_count += 1;
                    frame.captures.push(Capture { id, slot: s, source });
                    s
                }
            };
            source = CaptureSource::Slot(slot);
        }
        slot
    }

    /// Compiling recurses once a level of nesting, through compile and the function of the level's kind: compile
    /// only dispatches, and every kind's work is out of line (#[inline(never)]), so that a level costs compile's
    /// thin frame and its own kind's - not the frames of every kind inlined into compile (which took a level to
    /// 2KB, past what eval_deep_nesting's 512KB holds).
    fn compile(&mut self, ast: &Ast) -> C {
        let outer = self.updating.take();
        let compiled = match ast.kind {
            AstKind::Integer | AstKind::Decimal | AstKind::Double | AstKind::String => self.literal(ast),
            AstKind::VarRef => self.variable(ast),
            AstKind::ContextItem | AstKind::Empty | AstKind::Root | AstKind::UnaryLookup => self.leaf(ast),
            AstKind::Sequence
            | AstKind::Or
            | AstKind::And
            | AstKind::Concat
            | AstKind::SimpleMap
            | AstKind::Union
            | AstKind::SquareArray
            | AstKind::CurlyArray => self.listed(ast),
            AstKind::For | AstKind::Let | AstKind::Some | AstKind::Every => self.binding(ast),
            AstKind::If => self.conditional(ast),
            AstKind::GeneralCompare | AstKind::ValueCompare => self.comparison(ast),
            AstKind::Range => self.range(ast),
            AstKind::Additive | AstKind::Multiplicative => self.arithmetic(ast),
            AstKind::Unary => self.unary(ast),
            AstKind::Postfix => self.postfix(ast),
            AstKind::InstanceOf | AstKind::TreatAs | AstKind::CastableAs | AstKind::CastAs => self.type_expression(ast),
            AstKind::FunctionCall => self.function_call(ast),
            AstKind::Arrow => self.arrow(ast),
            AstKind::Step => self.step(ast, ast.axis),
            AstKind::Path => self.path(ast),
            AstKind::IntersectExcept => self.intersect_except(ast),
            AstKind::NodeCompare => self.node_comparison(ast),
            AstKind::MapConstructor => self.map_constructor(ast),
            AstKind::InlineFunction => self.inline_function(ast),
            AstKind::NamedFunctionRef => self.named_function_ref(ast),
            AstKind::Flwor
            | AstKind::Switch
            | AstKind::Typeswitch
            | AstKind::TryCatch
            | AstKind::StringConstructor
            | AstKind::Ordered
            | AstKind::Extension
            | AstKind::Validate
            | AstKind::DirElement
            | AstKind::DirComment
            | AstKind::DirPi
            | AstKind::CompDocument
            | AstKind::CompElement
            | AstKind::CompAttribute
            | AstKind::CompNamespace
            | AstKind::CompText
            | AstKind::CompComment
            | AstKind::CompPi
            | AstKind::Insert
            | AstKind::Delete
            | AstKind::Replace
            | AstKind::Rename
            | AstKind::CopyModify
            | AstKind::TransformWith
            | AstKind::InvokeUpdating => self.xquery_expression(ast),
            _ => Err(Self::not_yet_kind(ast)),
        };
        self.classified(ast, compiled, outer)
    }

    /// What compile gives for ast, classified (XQuery Update Facility 3.0 section 2.2): an updating expression - one
    /// that is, or has an updating expression where its kind lets one stand - is kept from shortcuts and marks the
    /// expression around; XUST0001 where its kind lets none stand.
    #[inline(never)]
    fn classified(&mut self, ast: &Ast, compiled: C, outer: Option<Place>) -> C {
        let compiled = compiled?;
        let Some(at) = self.updating else {
            self.updating = outer;
            return Ok(compiled);
        };
        if !lets_updates_stand(ast) {
            return Err(not_updating(at));
        }
        self.updating = outer.or(Some(at));
        Ok(make_updating(compiled))
    }

    /// XUST0001 if an updating expression was compiled since this kind's compile began: for what is compiled where
    /// none may stand (a FLWOR's clauses, a condition, an operand of switch or typeswitch).
    fn simple_so_far(&mut self) -> Result<(), XPathError> {
        self.updating.take().map_or(Ok(()), |at| Err(not_updating(at)))
    }

    /// ast compiled where no updating expression may stand (XUST0001): a variable's or the context item's initial
    /// value (XQuery Update Facility 3.0 sections 4.3, 4.4).
    fn compile_simple(&mut self, ast: &Ast) -> C {
        let compiled = self.compile(ast)?;
        self.simple_so_far()?;
        Ok(compiled)
    }

    /// Whether an updating expression was compiled since this kind's compile began, forgotten: for what may be one
    /// but does not make the expression around one (the body of an inline function, modify).
    fn took_update(&mut self) -> Option<Place> {
        self.updating.take()
    }

    /// ., (), / and ?key: no subexpression to compile but a lookup's.
    #[inline(never)]
    fn leaf(&mut self, ast: &Ast) -> C {
        Ok(match ast.kind {
            AstKind::ContextItem => make_context_item(place_of(ast)),
            AstKind::Empty => make_empty(place_of(ast)),
            AstKind::Root => make_root(place_of(ast)),
            _ => make_unary_lookup(self.key_spec(ast)?, place_of(ast)),
        })
    }

    /// The kinds made of their children compiled in order: sequences, or, and, ||, !, union, the array
    /// constructors.
    #[inline(never)]
    fn listed(&mut self, ast: &Ast) -> C {
        let at = place_of(ast);
        if ast.kind == AstKind::CurlyArray {
            let content = match ast.children.first() {
                Some(child) => Some(self.compile(child)?),
                None => None,
            };
            return Ok(make_curly_array(content, at));
        }
        let children = self.compile_all(&ast.children)?;
        Ok(match ast.kind {
            AstKind::Sequence => make_sequence(children, at),
            AstKind::Or | AstKind::And => make_logical(ast.kind == AstKind::And, children, at),
            AstKind::Concat => make_concat(children, at),
            AstKind::SimpleMap => make_simple_map(children, at),
            AstKind::Union => make_union(children, at),
            _ => make_square_array(children, at),
        })
    }

    fn compile_all(&mut self, children: &[Box<Ast>]) -> Result<Vec<ExprPtr>, XPathError> {
        children.iter().map(|child| self.compile(child)).collect()
    }

    fn uri_of(&self, name: &super::ast::QName, unprefixed_uri: &str, at: &Ast) -> Result<String, XPathError> {
        resolve_uri(name, &self.sc, unprefixed_uri, place_of(at))
    }

    /// The target type of cast as / castable as: a generalized atomic type (XPath 3.1 section 3.14.2).
    fn cast_target_of(&self, ty: &SequenceType, at: &Ast) -> Result<CastTarget, XPathError> {
        let uri = self.uri_of(&ty.atomic, &self.sc.default_element_namespace, at)?;
        let local = ty.atomic.local.as_str();
        let mut target = CastTarget { kind: CastTargetKind::Atomic, ty: Type::String, allow_empty: ty.occurrence == Some('?') };
        if uri == XS_NAMESPACE {
            if matches!(local, "NOTATION" | "anySimpleType" | "anyAtomicType") {
                return Err(static_error("XPST0080", format!("nothing can be cast to xs:{local}"), at));
            }
            if matches!(local, "anyType" | "untyped") {
                return Err(static_error("XQST0052", format!("xs:{local} is not a simple type"), at));
            }
            if let Some(t) = Type::named(local) {
                target.ty = t;
                return Ok(target);
            }
            match local {
                "numeric" => {
                    target.kind = CastTargetKind::Numeric;
                    return Ok(target);
                }
                "error" => {
                    target.kind = CastTargetKind::Error;
                    return Ok(target);
                }
                _ => {
                    if let Some(item) = list_item_type(local) {
                        target.kind = CastTargetKind::List;
                        target.ty = item;
                        return Ok(target);
                    }
                }
            }
        }
        // XQuery: the type named in a cast must be a simple type in the in-scope schema types (XQuery 3.1 3.14.2).
        Err(static_error(if self.xquery { "XQST0052" } else { "XPST0051" }, format!("the type {} is not an atomic type", ty.atomic), at))
    }

    #[inline(never)]
    fn literal(&self, ast: &Ast) -> C {
        let at = place_of(ast);
        let value = match ast.kind {
            AstKind::Integer => Atomic::integer(Integer::parse(&ast.text).ok_or_else(|| static_error("XPST0003", format!("not an integer: {}", ast.text), ast))?),
            AstKind::Decimal => Atomic::decimal(Decimal::parse(&ast.text).ok_or_else(|| static_error("XPST0003", format!("not a decimal: {}", ast.text), ast))?),
            AstKind::Double => Atomic::double(parse_double(&ast.text).ok_or_else(|| static_error("XPST0003", format!("not a double: {}", ast.text), ast))?),
            _ => Atomic::string(ast.text.clone()),
        };
        Ok(make_literal(value, at))
    }

    /// A variable reference: a local variable of this frame or of a frame around it (captured into this one), or a
    /// variable of the host (captured too, inside an inline function, so a function item needs nothing of the
    /// evaluation it was made in).
    #[inline(never)]
    fn variable(&mut self, ast: &Ast) -> C {
        let uri = self.uri_of(&ast.name, "", ast)?;
        let local = ast.name.local.as_str();
        let innermost = self.frames.len() - 1;
        for f in (0..self.frames.len()).rev() {
            if let Some(b) = self.frames[f].scope.iter().rev().find(|b| b.local == local && b.uri == uri) {
                let (id, slot) = (b.id, b.slot);
                let slot = if f == innermost { slot } else { self.capture(f, id, CaptureSource::Slot(slot)) };
                return Ok(make_local_variable(slot, place_of(ast)));
            }
        }
        if let Some(&index) = self.globals.get(&global_key(&uri, local)).filter(|&&i| Some(i) != self.hidden) {
            return Ok(crate::xquery::prolog::make_global_variable(self.prolog.clone(), index, place_of(ast)));
        }
        if let Some(i) = self.sc.variables.iter().position(|v| v.local == local && v.uri == uri) {
            self.used_externals.insert(i);
            if innermost == 0 {
                return Ok(make_external_variable(i, place_of(ast)));
            }
            let slot = self.capture(0, EXTERNAL_IDS + i as u32, CaptureSource::External(i));
            return Ok(make_local_variable(slot, place_of(ast)));
        }
        Err(static_error("XPST0008", format!("the variable ${} is not declared", ast.name), ast))
    }

    /// for / let / some / every with one binding: the bound expression is compiled outside the variable's scope, the
    /// body inside it.
    fn binding(&mut self, ast: &Ast) -> C {
        let bound = self.compile(&ast.children[0])?;
        let bound = self.typed_binding(bound, ast)?;
        let uri = self.uri_of(&ast.name, "", ast)?;
        let slot = self.bind(uri, ast.name.local.clone());
        let body = self.compile(&ast.children[1]);
        self.frame().scope.pop();
        let body = body?;
        let at = place_of(ast);
        Ok(match ast.kind {
            AstKind::For => make_for(slot, bound, body, at),
            AstKind::Let => make_let(slot, bound, body, at),
            _ => make_quantified(ast.kind == AstKind::Every, slot, bound, body, at),
        })
    }

    #[inline(never)]
    fn conditional(&mut self, ast: &Ast) -> C {
        let condition = self.compile(&ast.children[0])?;
        self.simple_so_far()?;
        let then = self.compile(&ast.children[1])?;
        let otherwise = self.compile(&ast.children[2])?;
        Ok(make_if(condition, then, otherwise, place_of(ast)))
    }

    #[inline(never)]
    fn comparison(&mut self, ast: &Ast) -> C {
        // "=" with a range for an operand does not make the range (RangeComparison).
        if ast.kind == AstKind::GeneralCompare && ast.text == "=" && !self.sc.compatibility {
            if ast.children[1].kind == AstKind::Range {
                let value = self.compile(&ast.children[0])?;
                let (from, to) = (self.compile(&ast.children[1].children[0])?, self.compile(&ast.children[1].children[1])?);
                return Ok(make_range_compare(value, from, to, true, self.namespaces.clone(), place_of(ast)));
            }
            if ast.children[0].kind == AstKind::Range {
                let (from, to) = (self.compile(&ast.children[0].children[0])?, self.compile(&ast.children[0].children[1])?);
                let value = self.compile(&ast.children[1])?;
                return Ok(make_range_compare(value, from, to, false, self.namespaces.clone(), place_of(ast)));
            }
        }
        let left = self.compile(&ast.children[0])?;
        let right = self.compile(&ast.children[1])?;
        let op = compare_op_of(&ast.text);
        // None: the codepoint collation, which needs no looking up.
        let collation = (self.sc.default_collation != CODEPOINT_COLLATION).then(|| Arc::from(self.sc.default_collation.as_str()));
        if ast.kind == AstKind::ValueCompare {
            return Ok(make_value_compare(op, left, right, collation, place_of(ast)));
        }
        if self.sc.compatibility {
            return Ok(make_compat_general_compare(op, left, right, self.namespaces.clone(), collation, place_of(ast)));
        }
        Ok(make_general_compare(op, left, right, self.namespaces.clone(), collation, place_of(ast)))
    }

    #[inline(never)]
    fn range(&mut self, ast: &Ast) -> C {
        let from = self.compile(&ast.children[0])?;
        let to = self.compile(&ast.children[1])?;
        Ok(if self.sc.compatibility { make_compat_range(from, to, place_of(ast)) } else { make_range(from, to, place_of(ast)) })
    }

    #[inline(never)]
    fn arithmetic(&mut self, ast: &Ast) -> C {
        let ops = ast.ops.iter().map(|op| arith_op_of(op)).collect();
        let operands = self.compile_all(&ast.children)?;
        Ok(if self.sc.compatibility { make_compat_arithmetic(operands, ops, place_of(ast)) } else { make_arithmetic(operands, ops, place_of(ast)) })
    }

    #[inline(never)]
    fn unary(&mut self, ast: &Ast) -> C {
        let operand = self.compile(&ast.children[0])?;
        Ok(if self.sc.compatibility { make_compat_unary(ast.text == "-", operand, place_of(ast)) } else { make_unary(ast.text == "-", operand, place_of(ast)) })
    }

    /// A primary followed by predicates, lookups and argument lists (dynamic calls), one node applying them in turn.
    #[inline(never)]
    fn postfix(&mut self, ast: &Ast) -> C {
        let base = self.compile(&ast.children[0])?;
        let mut ops = Vec::with_capacity(ast.children.len() - 1);
        for part in &ast.children[1..] {
            ops.push(match part.kind {
                AstKind::Predicate => PostfixOp::Predicate(self.predicate(part)?),
                AstKind::Lookup => PostfixOp::Lookup(self.key_spec(part)?),
                AstKind::Arguments => PostfixOp::Call(self.arguments(&part.children)?),
                _ => return Err(Self::not_yet_kind(part)),
            });
        }
        Ok(make_postfix(base, ops, place_of(ast)))
    }

    /// A predicate and how it is asked: of every item, unless it is "[last()]" or its value cannot depend on the
    /// focus.
    fn predicate(&mut self, predicate: &Ast) -> Result<Predicate, XPathError> {
        let asked = &predicate.children[0];
        let expr = self.compile(asked)?;
        let is_last = asked.kind == AstKind::FunctionCall && asked.children.is_empty() && asked.name.local == "last" && self.uri_of(&asked.name, &self.sc.default_function_namespace, asked)? == FN_NAMESPACE;
        let kind = if is_last {
            PredicateKind::Last
        } else if reads_focus(asked) {
            PredicateKind::EachItem
        } else {
            PredicateKind::Once
        };
        Ok(Predicate { expr, kind })
    }

    /// The arguments of a call, compiled; a placeholder ("?") is None.
    fn arguments(&mut self, children: &[Box<Ast>]) -> Result<Vec<Option<ExprPtr>>, XPathError> {
        let mut args = Vec::with_capacity(children.len());
        for child in children {
            args.push(if child.kind == AstKind::Placeholder { None } else { Some(self.compile(child)?) });
        }
        Ok(args)
    }

    /// The key specifier of a lookup: "*", an integer literal, an NCName, or a parenthesized expression.
    #[inline(never)]
    fn key_spec(&mut self, lookup: &Ast) -> Result<KeySpec, XPathError> {
        if let Some(e) = lookup.children.first() {
            return Ok(KeySpec::Expr(self.compile(e)?));
        }
        let text = lookup.text.as_str();
        if text == "*" {
            return Ok(KeySpec::Wildcard);
        }
        if text.starts_with(|c: char| c.is_ascii_digit()) {
            let value = Integer::parse(text).ok_or_else(|| static_error("XPST0003", format!("not an integer: {text}"), lookup))?;
            return Ok(KeySpec::Integer(value));
        }
        Ok(KeySpec::Name(text.to_owned()))
    }

    /// map { key: value, ... }
    #[inline(never)]
    fn map_constructor(&mut self, ast: &Ast) -> C {
        let mut entries = Vec::with_capacity(ast.children.len());
        for entry in &ast.children {
            let key = self.compile(&entry.children[0])?;
            let value = self.compile(&entry.children[1])?;
            entries.push((key, value));
        }
        Ok(make_map_constructor(entries, place_of(ast)))
    }

    #[inline(never)]
    fn type_expression(&mut self, ast: &Ast) -> C {
        let operand = self.compile(&ast.children[0])?;
        let Some(ty) = &ast.seq_type else {
            return Err(not_yet("this kind of expression is", ast));
        };
        let at = place_of(ast);
        Ok(match ast.kind {
            AstKind::InstanceOf => make_instance_of(operand, resolve_sequence_type(ty, &self.sc, at)?, at),
            AstKind::TreatAs => make_treat_as(operand, resolve_sequence_type(ty, &self.sc, at)?, at),
            _ => make_cast(operand, self.cast_target_of(ty, ast)?, self.namespaces.clone(), ast.kind == AstKind::CastableAs, at),
        })
    }

    /// A static function call; with a placeholder among its arguments, a partial application.
    #[inline(never)]
    fn function_call(&mut self, call: &Ast) -> C {
        let args = self.arguments(&call.children)?;
        let (def, name, site) = match self.find_function(call, args.len()) {
            Ok(found) => found,
            Err(e) => return self.missing_function(call, e),
        };
        if args.iter().any(Option::is_none) {
            return Ok(make_partial_static_call(def, name, args, site, place_of(call)));
        }
        if def.updating {
            self.updating.get_or_insert(place_of(call));
        }
        let args = args.into_iter().flatten().collect();
        Ok(if self.sc.compatibility && converts(&def) { make_compat_function_call(def, args, site, place_of(call)) } else { make_function_call(def, args, site, place_of(call)) })
    }

    /// What a call of a function that is not there (error: find_function's) compiles to: the error - or, where the
    /// host has it so and the function is outside the fn namespace, an expression that raises the host's error when
    /// it is evaluated (StaticContext::missing_function).
    fn missing_function(&self, call: &Ast, error: XPathError) -> C {
        let Some(code) = self.sc.missing_function.filter(|_| error.code == "XPST0017") else {
            return Err(error);
        };
        if self.uri_of(&call.name, &self.sc.default_function_namespace, call)? == FN_NAMESPACE {
            return Err(error);
        }
        Ok(make_raise(XPathError::new(code, error.message), place_of(call)))
    }

    /// The function name names with arity arguments (the name as the specification's prefix writes it, for a
    /// function item), and the call site: XPST0081, XPST0017, or KXNI0001 for a function of the specifications this
    /// version does not have yet.
    #[inline(never)]
    fn find_function(&self, named: &Ast, arity: usize) -> Result<(Arc<FunctionDef>, QNameValue, CallSite), XPathError> {
        let uri = self.uri_of(&named.name, &self.sc.default_function_namespace, named)?;
        let local = named.name.local.as_str();
        let library = self.sc.functions.as_deref().unwrap_or_else(|| core_functions());
        let name = function_item_name(&uri, local, &named.name.prefix);
        // An updating function of the library (fn:put) is XQuery's alone.
        let Some((def, own_name)) = library.find_static(&uri, local, arity).filter(|(def, _)| self.xquery || !def.updating) else {
            if is_not_built_yet(&uri, local, arity) {
                return Err(not_yet(&format!("{}:{local}#{arity} is", name.prefix), named));
            }
            return Err(static_error("XPST0017", format!("there is no function {}#{arity}", named.name), named));
        };
        let site = CallSite {
            namespaces: self.namespaces.clone(),
            base_uri: self.sc.base_uri.clone(),
            at: place_of(named),
            library: self.sc.functions.clone(),
            decimal_formats: self.sc.decimal_formats.clone(),
            default_collation: Arc::from(self.sc.default_collation.as_str()),
        };
        Ok((def.clone(), own_name.cloned().unwrap_or(name), site))
    }

    /// E => f(a) => $g() => (expr)(b): each step given the value so far as its first argument - one chain,
    /// evaluated step after step.
    #[inline(never)]
    fn arrow(&mut self, ast: &Ast) -> C {
        let operand = self.compile(&ast.children[0])?;
        self.simple_so_far()?;
        let mut steps = Vec::with_capacity(ast.children.len() - 1);
        for call in &ast.children[1..] {
            if call.kind == AstKind::FunctionCall {
                let args = self.arguments(&call.children)?;
                let (def, name, site) = match self.find_function(call, args.len() + 1) {
                    Ok(found) => found,
                    // The whole chain is the error: evaluated, it calls the function.
                    Err(e) => return self.missing_function(call, e),
                };
                if def.updating && args.iter().all(Option::is_some) {
                    self.updating.get_or_insert(place_of(call));
                }
                let compatible = self.sc.compatibility && converts(&def);
                steps.push(ArrowStep::Static { def, name, args, site, compatible });
            } else {
                // DynamicCall: the function expression, then the arguments.
                let function = self.compile(&call.children[0])?;
                let args = self.arguments(&call.children[1..])?;
                steps.push(ArrowStep::Dynamic { function, args, at: place_of(call) });
            }
        }
        Ok(make_arrow_chain(operand, steps, place_of(ast)))
    }

    /// name#arity. An arity past what the processor can count names a function only if it is variadic (it takes
    /// every arity from its least up): FOAR0002, raised when the reference is evaluated.
    #[inline(never)]
    fn named_function_ref(&mut self, ast: &Ast) -> C {
        let at = place_of(ast);
        if let Ok(arity) = ast.text.parse::<usize>() {
            let (def, name, site) = self.find_function(ast, arity)?;
            return Ok(make_named_function_ref(def, name, arity, site, at));
        }
        let uri = self.uri_of(&ast.name, &self.sc.default_function_namespace, ast)?;
        let library = self.sc.functions.as_deref().unwrap_or_else(|| core_functions());
        if library.find_static(&uri, &ast.name.local, usize::MAX).is_none() {
            return Err(static_error("XPST0017", format!("there is no function {}#{}", ast.name, ast.text), ast));
        }
        let error = XPathError::new("FOAR0002", format!("the arity {} of {} is more than this processor can count", ast.text, ast.name));
        Ok(make_raise(error, at))
    }

    /// function($p as T, ...) as R { body }: the body compiled in a frame of its own - the parameters its first
    /// slots, the variables of the frames around that it uses captured into it.
    #[inline(never)]
    fn inline_function(&mut self, ast: &Ast) -> C {
        let at = place_of(ast);
        // XQuery's annotations come first (%public and %private belong to declarations: XQST0125).
        let annotated = ast.children.iter().take_while(|c| c.kind == AstKind::Annotation).count();
        let annotations = prolog::check_annotations(&ast.children[..annotated], &self.sc, "XQST0125")?;
        if let Some((_, place)) = annotations.visibility {
            return Err(XPathError::at("XQST0125", "an inline function may not be %public or %private", place));
        }
        let updating = annotations.updating.is_some_and(|u| u.0);
        let (params_ast, body_ast) = ast.children[annotated..].split_at(ast.children.len() - annotated - 1);
        let mut names: Vec<(String, String)> = Vec::with_capacity(params_ast.len());
        let mut params = Vec::with_capacity(params_ast.len());
        for p in params_ast {
            let uri = self.uri_of(&p.name, "", p)?;
            if names.iter().any(|(u, l)| *u == uri && *l == p.name.local) {
                return Err(static_error("XQST0039", format!("the inline function has two parameters named ${}", p.name), p));
            }
            names.push((uri, p.name.local.clone()));
            params.push(match &p.seq_type {
                Some(t) => resolve_sequence_type(t, &self.sc, place_of(p))?,
                None => any_sequence(),
            });
        }
        let result = match &ast.seq_type {
            Some(t) => resolve_sequence_type(t, &self.sc, at)?,
            None => any_sequence(),
        };
        self.frames.push(Frame::default());
        for (uri, local) in names {
            self.bind(uri, local);
        }
        let body = self.compile(&body_ast[0]);
        let frame = self.frames.pop().unwrap_or_default();
        // A simple function's body is simple (XQuery Update Facility 3.0 section 4.2); the function's own value is.
        if let Some(place) = self.took_update().filter(|_| !updating) {
            return Err(not_updating(place));
        }
        let body = Arc::new(InlineBody { expr: body?, slot_count: frame.slot_count, param_count: params.len() as u32, updating });
        let captures = frame.captures.into_iter().map(|c| (c.slot, c.source)).collect();
        Ok(make_inline_function(FunctionSignature::new(params, result), body, captures, at))
    }

    /// An axis step along axis (its own, or descendant where "//" and a child step are taken as one): its test
    /// resolved for the axis's principal node kind (an unprefixed name takes the default element namespace unless
    /// the axis is attribute or namespace), its predicates in order.
    #[inline(never)]
    fn step(&mut self, ast: &Ast, axis: Axis) -> C {
        let at = place_of(ast);
        let principal_is_element = !matches!(axis, Axis::Attribute | Axis::Namespace);
        let test = match &ast.test {
            Some(t) => resolve_node_test(t, &self.sc, principal_is_element, at)?,
            None => NodeTestC::default(),
        };
        // A FIRST PREDICATE THAT IS A WHOLE NUMBER WRITTEN OUT ("following-sibling::p[1]") is the step's own: it takes
        // the node at that position and walks no further, where a predicate is asked of every node on the axis.
        let nth = ast.children.first().and_then(|p| {
            let e = &p.children[0];
            if e.kind == AstKind::Integer { e.text.parse::<usize>().ok().filter(|n| *n >= 1) } else { None }
        });
        let mut predicates = Vec::with_capacity(ast.children.len());
        for predicate in ast.children.iter().skip(usize::from(nth.is_some())) {
            predicates.push(self.predicate(predicate)?);
        }
        Ok(make_axis_step(axis, test, nth, predicates, at))
    }

    /// The steps of a path, one node. "descendant-or-self::node()/child::T" with no predicates on either step (what
    /// "//T" is) becomes the one step descendant::T: the same nodes, without the sequence of every node in between.
    #[inline(never)]
    fn path(&mut self, ast: &Ast) -> C {
        let is_any_descendant_or_self = |a: &Ast| {
            a.kind == AstKind::Step && a.axis == Axis::DescendantOrSelf && a.children.is_empty() && a.test.as_ref().is_some_and(|t| t.kind == NodeTestKind::AnyKind)
        };
        let is_plain_child_step = |a: &Ast| a.kind == AstKind::Step && a.axis == Axis::Child && a.children.is_empty();
        let mut steps = Vec::with_capacity(ast.children.len());
        let mut i = 0;
        while i < ast.children.len() {
            let child = &ast.children[i];
            if is_any_descendant_or_self(child)
                && let Some(next) = ast.children.get(i + 1)
                && is_plain_child_step(next)
            {
                steps.push(self.step(next, Axis::Descendant)?);
                i += 2;
                continue;
            }
            steps.push(self.compile(child)?);
            i += 1;
        }
        if steps.len() == 1 {
            return Ok(steps.remove(0));
        }
        Ok(make_path(steps, place_of(ast)))
    }

    #[inline(never)]
    fn intersect_except(&mut self, ast: &Ast) -> C {
        let ops = ast.ops.iter().map(|op| if op == "intersect" { SetOp::Intersect } else { SetOp::Except }).collect();
        Ok(make_intersect_except(self.compile_all(&ast.children)?, ops, place_of(ast)))
    }

    #[inline(never)]
    fn node_comparison(&mut self, ast: &Ast) -> C {
        let left = self.compile(&ast.children[0])?;
        let right = self.compile(&ast.children[1])?;
        let op = match ast.text.as_str() {
            "is" => NodeOp::Is,
            "<<" => NodeOp::Precedes,
            _ => NodeOp::Follows,
        };
        Ok(make_node_compare(op, left, right, place_of(ast)))
    }

    #[cold]
    #[inline(never)]
    fn not_yet_kind(ast: &Ast) -> XPathError {
        not_yet("this kind of expression is", ast)
    }
}

/// Parses text and compiles it against sc. XPathError for an expression that is not XPath 3.1, or that is not right
/// in sc (XPST0008, XPST0081, XPST0017, ...), and KXNI0001 for what this version does not do yet.
pub fn compile_xpath(text: &str, sc: &StaticContext) -> Result<Arc<CompiledXPath>, XPathError> {
    let ast = parse_xpath(text)?;
    compile_ast(&ast, sc)
}

/// Compiles a syntax tree (an expression parsed, or a part of one) against sc: XSLT's patterns compile their steps
/// and predicates so.
pub(crate) fn compile_ast(ast: &Ast, sc: &StaticContext) -> Result<Arc<CompiledXPath>, XPathError> {
    let mut compiler = Compiler::new(sc);
    let root = compiler.compile(ast)?;
    let used_externals = compiler.used_externals.into_iter().collect();
    Ok(Arc::new(CompiledXPath { root, slot_count: compiler.frames[0].slot_count, external_count: sc.variables.len(), used_externals, output: None, updating: false }))
}

/// The value of expr in dc. An error that names no place gets the place of the innermost expression being evaluated.
pub fn evaluate(expr: &CompiledXPath, dc: &mut DynamicContext) -> Result<Sequence, XPathError> {
    if dc.variables.len() < expr.external_count {
        return Err(XPathError::new(
            "XPDY0002",
            format!("the expression has {} external variables, {} values were given", expr.external_count, dc.variables.len()),
        ));
    }
    let initial = dc.initial_item().cloned();
    let focus = initial.as_ref().map_or(Focus::ABSENT, |item| Focus::of(item, 1, 1));
    evaluate_with_focus(expr, dc, focus)
}

/// The value of expr in dc with focus as its context item, position and size (XSLT's instructions evaluate their
/// expressions so); the external variables' values are dc.variables'.
pub fn evaluate_with_focus(expr: &CompiledXPath, dc: &mut DynamicContext, focus: Focus<'_>) -> Result<Sequence, XPathError> {
    if dc.variables.len() < expr.external_count {
        return Err(XPathError::new(
            "XPDY0002",
            format!("the expression has {} external variables, {} values were given", expr.external_count, dc.variables.len()),
        ));
    }
    let saved_slots = dc.begin_evaluation(expr.slot_count)?;
    let result = expr.root.evaluate(dc, focus);
    dc.end_evaluation(saved_slots);
    result.and_then(|value| dc.late().map(|()| value))
}
