//! Compiling the syntax tree into the expression tree - names resolved in the static context (namespace prefixes,
//! variables to slots, function names to their definitions), literals made values, the static errors raised - and
//! evaluating it. What this version does not do yet is KXNI0001.

use std::sync::Arc;

use super::ast::{Ast, AstKind, NodeTestKind, SequenceType};
use super::context::{DynamicContext, Focus, StaticContext};
use super::expr::{ExprPtr, NamespacesPtr, StaticNamespaces};
use super::expr_call::{ArrowCall, make_arrow_chain, make_function_call};
use super::expr_core::*;
use super::expr_maps::{KeySpec, PostfixOp, make_curly_array, make_map_constructor, make_postfix, make_square_array, make_unary_lookup};
use super::expr_path::{NodeOp, SetOp, make_axis_step, make_intersect_except, make_node_compare, make_path, make_root, make_union};
use super::expr_types::{CastTarget, CastTargetKind, make_cast, make_instance_of, make_treat_as};
use super::functions::{CallSite, FunctionDef, canonical_name, core_functions, is_spec_function};
use super::node_test::{NodeTestC, resolve_node_test, resolve_uri};
use super::parser::parse_xpath;
use super::sequence_types::{is_list_type, is_pending_atomic_type, resolve_sequence_type};
use crate::core::decimal::Decimal;
use crate::core::double::parse_double;
use crate::core::error::{Place, XPathError};
use crate::core::integer::Integer;
use crate::tree::Axis;
use crate::xdm::item::{Atomic, Sequence};
use crate::xdm::operators::{ArithOp, CompareOp};
use crate::xdm::types::{Type, XS_NAMESPACE};
use crate::xml::XML_NAMESPACE;

/// An expression compiled against a static context: immutable, so one may be evaluated any number of times, and in
/// several dynamic contexts at once (it is Send and Sync).
pub struct CompiledXPath {
    root: ExprPtr,
    slot_count: u32,
    external_count: usize,
}

fn place_of(ast: &Ast) -> Place {
    Place { line: ast.line, column: ast.column }
}

fn static_error(code: &str, message: impl Into<String>, at: &Ast) -> XPathError {
    XPathError::at(code, message, place_of(at))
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
}

struct Compiler<'a> {
    sc: &'a StaticContext,
    namespaces: NamespacesPtr,
    /// The local variables in scope, innermost last.
    scope: Vec<Binding>,
    slot_count: u32,
}

type C = Result<ExprPtr, XPathError>;

impl<'a> Compiler<'a> {
    fn new(sc: &'a StaticContext) -> Self {
        let mut bindings = sc.namespaces.clone();
        bindings.insert("xml".to_owned(), XML_NAMESPACE.to_owned());
        let namespaces = Arc::new(StaticNamespaces { bindings, default_element_namespace: sc.default_element_namespace.clone() });
        Self { sc, namespaces, scope: Vec::new(), slot_count: 0 }
    }

    fn compile(&mut self, ast: &Ast) -> C {
        match ast.kind {
            AstKind::Integer | AstKind::Decimal | AstKind::Double | AstKind::String => self.literal(ast),
            AstKind::VarRef => self.variable(ast),
            AstKind::ContextItem => Ok(make_context_item(place_of(ast))),
            AstKind::Empty => Ok(make_empty(place_of(ast))),
            AstKind::Sequence => Ok(make_sequence(self.compile_all(&ast.children)?, place_of(ast))),
            AstKind::For | AstKind::Let | AstKind::Some | AstKind::Every => self.binding(ast),
            AstKind::If => self.conditional(ast),
            AstKind::Or | AstKind::And => Ok(make_logical(ast.kind == AstKind::And, self.compile_all(&ast.children)?, place_of(ast))),
            AstKind::GeneralCompare | AstKind::ValueCompare => self.comparison(ast),
            AstKind::Concat => Ok(make_concat(self.compile_all(&ast.children)?, place_of(ast))),
            AstKind::Range => self.range(ast),
            AstKind::Additive | AstKind::Multiplicative => self.arithmetic(ast),
            AstKind::Unary => self.unary(ast),
            AstKind::SimpleMap => Ok(make_simple_map(self.compile_all(&ast.children)?, place_of(ast))),
            AstKind::Postfix => self.postfix(ast),
            AstKind::InstanceOf | AstKind::TreatAs | AstKind::CastableAs | AstKind::CastAs => self.type_expression(ast),
            AstKind::FunctionCall => self.function_call(ast),
            AstKind::Arrow => self.arrow(ast),
            AstKind::Root => Ok(make_root(place_of(ast))),
            AstKind::Step => self.step(ast, ast.axis),
            AstKind::Path => self.path(ast),
            AstKind::Union => Ok(make_union(self.compile_all(&ast.children)?, place_of(ast))),
            AstKind::IntersectExcept => self.intersect_except(ast),
            AstKind::NodeCompare => self.node_comparison(ast),
            AstKind::MapConstructor => self.map_constructor(ast),
            AstKind::SquareArray => Ok(make_square_array(self.compile_all(&ast.children)?, place_of(ast))),
            AstKind::CurlyArray => {
                let content = match ast.children.first() {
                    Some(child) => Some(self.compile(child)?),
                    None => None,
                };
                Ok(make_curly_array(content, place_of(ast)))
            }
            AstKind::UnaryLookup => Ok(make_unary_lookup(self.key_spec(ast)?, place_of(ast))),
            _ => Err(Self::not_yet_kind(ast)),
        }
    }

    fn compile_all(&mut self, children: &[Box<Ast>]) -> Result<Vec<ExprPtr>, XPathError> {
        children.iter().map(|child| self.compile(child)).collect()
    }

    fn uri_of(&self, name: &super::ast::QName, unprefixed_uri: &str, at: &Ast) -> Result<String, XPathError> {
        resolve_uri(name, self.sc, unprefixed_uri, place_of(at))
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
                _ if is_pending_atomic_type(local) || is_list_type(local) => return Err(not_yet(&format!("casts to xs:{local} are"), at)),
                _ => {}
            }
        }
        Err(static_error("XPST0051", format!("the type {} is not an atomic type", ty.atomic), at))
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

    #[inline(never)]
    fn variable(&self, ast: &Ast) -> C {
        let uri = self.uri_of(&ast.name, "", ast)?;
        if let Some(b) = self.scope.iter().rev().find(|b| b.local == ast.name.local && b.uri == uri) {
            return Ok(make_local_variable(b.slot, place_of(ast)));
        }
        if let Some(i) = self.sc.variables.iter().position(|v| v.local == ast.name.local && v.uri == uri) {
            return Ok(make_external_variable(i, place_of(ast)));
        }
        Err(static_error("XPST0008", format!("the variable ${} is not declared", ast.name), ast))
    }

    /// for / let / some / every with one binding: the bound expression is compiled outside the variable's scope, the
    /// body inside it.
    fn binding(&mut self, ast: &Ast) -> C {
        let bound = self.compile(&ast.children[0])?;
        let uri = self.uri_of(&ast.name, "", ast)?;
        let slot = self.slot_count;
        self.slot_count += 1;
        self.scope.push(Binding { uri, local: ast.name.local.clone(), slot });
        let body = self.compile(&ast.children[1]);
        self.scope.pop();
        let body = body?;
        let at = place_of(ast);
        Ok(match ast.kind {
            AstKind::For => make_for(slot, bound, body, at),
            AstKind::Let => make_let(slot, bound, body, at),
            _ => make_quantified(ast.kind == AstKind::Every, slot, bound, body, at),
        })
    }

    fn conditional(&mut self, ast: &Ast) -> C {
        let condition = self.compile(&ast.children[0])?;
        let then = self.compile(&ast.children[1])?;
        let otherwise = self.compile(&ast.children[2])?;
        Ok(make_if(condition, then, otherwise, place_of(ast)))
    }

    fn comparison(&mut self, ast: &Ast) -> C {
        let left = self.compile(&ast.children[0])?;
        let right = self.compile(&ast.children[1])?;
        let op = compare_op_of(&ast.text);
        if ast.kind == AstKind::ValueCompare {
            return Ok(make_value_compare(op, left, right, place_of(ast)));
        }
        Ok(make_general_compare(op, left, right, self.namespaces.clone(), place_of(ast)))
    }

    fn range(&mut self, ast: &Ast) -> C {
        let from = self.compile(&ast.children[0])?;
        let to = self.compile(&ast.children[1])?;
        Ok(make_range(from, to, place_of(ast)))
    }

    fn arithmetic(&mut self, ast: &Ast) -> C {
        let ops = ast.ops.iter().map(|op| arith_op_of(op)).collect();
        Ok(make_arithmetic(self.compile_all(&ast.children)?, ops, place_of(ast)))
    }

    fn unary(&mut self, ast: &Ast) -> C {
        Ok(make_unary(ast.text == "-", self.compile(&ast.children[0])?, place_of(ast)))
    }

    /// A primary followed by predicates and lookups, one node applying them in turn (argument lists: the dynamic
    /// calls of function items, M1d Task 3).
    fn postfix(&mut self, ast: &Ast) -> C {
        let base = self.compile(&ast.children[0])?;
        let mut ops = Vec::with_capacity(ast.children.len() - 1);
        for part in &ast.children[1..] {
            ops.push(match part.kind {
                AstKind::Predicate => PostfixOp::Predicate(self.compile(&part.children[0])?),
                AstKind::Lookup => PostfixOp::Lookup(self.key_spec(part)?),
                _ => return Err(not_yet("dynamic function calls are", part)),
            });
        }
        Ok(make_postfix(base, ops, place_of(ast)))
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

    fn type_expression(&mut self, ast: &Ast) -> C {
        let operand = self.compile(&ast.children[0])?;
        let Some(ty) = &ast.seq_type else {
            return Err(not_yet("this kind of expression is", ast));
        };
        let at = place_of(ast);
        Ok(match ast.kind {
            AstKind::InstanceOf => make_instance_of(operand, resolve_sequence_type(ty, self.sc, at)?, at),
            AstKind::TreatAs => make_treat_as(operand, resolve_sequence_type(ty, self.sc, at)?, at),
            _ => make_cast(operand, self.cast_target_of(ty, ast)?, self.namespaces.clone(), ast.kind == AstKind::CastableAs, at),
        })
    }

    /// A static function call.
    fn function_call(&mut self, call: &Ast) -> C {
        let (def, args, site) = self.resolve_call(call, 0)?;
        Ok(make_function_call(def, args, site, place_of(call)))
    }

    /// The function a static call names and the call's own arguments, compiled; `before` more arguments come ahead
    /// of them (an arrow's operand) and count in the arity the name is looked up with.
    #[inline(never)]
    fn resolve_call(&mut self, call: &Ast, before: usize) -> Result<(Arc<FunctionDef>, Vec<ExprPtr>, CallSite), XPathError> {
        let mut args = Vec::with_capacity(call.children.len());
        for child in &call.children {
            if child.kind == AstKind::Placeholder {
                return Err(not_yet("partial function applications are", child));
            }
            args.push(self.compile(child)?);
        }
        let arity = before + args.len();
        let uri = self.uri_of(&call.name, &self.sc.default_function_namespace, call)?;
        let local = call.name.local.as_str();
        let library = self.sc.functions.as_deref().unwrap_or_else(|| core_functions());
        let Some(def) = library.find(&uri, local, arity) else {
            if is_spec_function(&uri, local, arity) {
                return Err(not_yet(&format!("{}#{arity} is", canonical_name(&uri, &call.name)), call));
            }
            if uri == XS_NAMESPACE && arity == 1 && (is_pending_atomic_type(local) || is_list_type(local)) {
                return Err(not_yet(&format!("xs:{local}#{arity} is"), call));
            }
            return Err(static_error("XPST0017", format!("there is no function {}#{arity}", call.name), call));
        };
        let site = CallSite { namespaces: self.namespaces.clone(), base_uri: self.sc.base_uri.clone(), at: place_of(call) };
        Ok((def.clone(), args, site))
    }

    /// E => f(a) => g(): f(E, a), then g of that - one chain, evaluated call after call.
    fn arrow(&mut self, ast: &Ast) -> C {
        let operand = self.compile(&ast.children[0])?;
        let mut calls = Vec::with_capacity(ast.children.len() - 1);
        for call in &ast.children[1..] {
            if call.kind != AstKind::FunctionCall {
                return Err(not_yet("dynamic function calls are", call));
            }
            let (def, args, site) = self.resolve_call(call, 1)?;
            calls.push(ArrowCall { def, args, site });
        }
        Ok(make_arrow_chain(operand, calls, place_of(ast)))
    }

    /// An axis step along axis (its own, or descendant where "//" and a child step are taken as one): its test
    /// resolved for the axis's principal node kind (an unprefixed name takes the default element namespace unless
    /// the axis is attribute or namespace), its predicates in order.
    #[inline(never)]
    fn step(&mut self, ast: &Ast, axis: Axis) -> C {
        let at = place_of(ast);
        let principal_is_element = !matches!(axis, Axis::Attribute | Axis::Namespace);
        let test = match &ast.test {
            Some(t) => resolve_node_test(t, self.sc, principal_is_element, at)?,
            None => NodeTestC::default(),
        };
        let mut predicates = Vec::with_capacity(ast.children.len());
        for predicate in &ast.children {
            predicates.push(self.compile(&predicate.children[0])?);
        }
        Ok(make_axis_step(axis, test, predicates, at))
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

    fn intersect_except(&mut self, ast: &Ast) -> C {
        let ops = ast.ops.iter().map(|op| if op == "intersect" { SetOp::Intersect } else { SetOp::Except }).collect();
        Ok(make_intersect_except(self.compile_all(&ast.children)?, ops, place_of(ast)))
    }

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
        not_yet(
            match ast.kind {
                AstKind::InlineFunction | AstKind::NamedFunctionRef | AstKind::DynamicCall | AstKind::Placeholder => "function items are",
                _ => "this kind of expression is",
            },
            ast,
        )
    }
}

/// Parses text and compiles it against sc. XPathError for an expression that is not XPath 3.1, or that is not right
/// in sc (XPST0008, XPST0081, XPST0017, ...), and KXNI0001 for what this version does not do yet.
pub fn compile_xpath(text: &str, sc: &StaticContext) -> Result<Arc<CompiledXPath>, XPathError> {
    let ast = parse_xpath(text)?;
    let mut compiler = Compiler::new(sc);
    let root = compiler.compile(&ast)?;
    Ok(Arc::new(CompiledXPath { root, slot_count: compiler.slot_count, external_count: sc.variables.len() }))
}

/// The value of expr in dc. An error that names no place gets the place of the innermost expression being evaluated.
pub fn evaluate(expr: &CompiledXPath, dc: &mut DynamicContext) -> Result<Sequence, XPathError> {
    if dc.variables.len() < expr.external_count {
        return Err(XPathError::new(
            "XPDY0002",
            format!("the expression has {} external variables, {} values were given", expr.external_count, dc.variables.len()),
        ));
    }
    let saved_slots = dc.begin_evaluation(expr.slot_count)?;
    let initial = dc.initial_item().cloned();
    let focus = initial.as_ref().map_or(Focus::ABSENT, |item| Focus::of(item, 1, 1));
    let result = expr.root.evaluate(dc, focus);
    dc.end_evaluation(saved_slots);
    result
}
