//! Compiling XQuery 3.1: a main module's prolog (the settings it declares, its variables as lets around the body),
//! and the expressions XQuery adds to XPath's - into the same expression tree, by the same compiler.

use std::sync::Arc;

use super::{C, CompiledXPath, Compiler, ExprPtr, not_yet, place_of, static_error};
use crate::core::error::XPathError;
use crate::core::uri::resolve_reference;
use crate::xpath::ast::{Ast, AstKind};
use crate::xpath::context::{ERR_NAMESPACE, StaticContext};
use crate::xpath::expr_core::{make_empty, make_external_variable};
use crate::xpath::expr_functions::make_raise;
use crate::xpath::node_test::{resolve_node_test, resolve_uri};
use crate::xpath::sequence_types::{SeqTypeC, resolve_sequence_type};
use crate::xquery::expressions::{Catch, ERROR_VARIABLES, Part, TypeCase, make_each_typed, make_string_constructor, make_switch, make_try_catch, make_typeswitch};
use crate::xquery::flwor::{Clause, Flwor, GroupingSpec, OrderSpec, Window, WindowCondition, WindowVars, make_flwor};
use crate::xquery::{DeclKind, parse_xquery};

/// The namespace of local:, bound in every XQuery module (XQuery 3.1 section 4.13).
pub const LOCAL_NAMESPACE: &str = "http://www.w3.org/2005/xquery-local-functions";

impl Compiler<'_> {
    /// The expressions only XQuery has.
    #[inline(never)]
    pub(super) fn xquery_expression(&mut self, ast: &Ast) -> C {
        let at = place_of(ast);
        match ast.kind {
            AstKind::Flwor => {
                let base = self.frame().scope.len();
                let flwor = self.flwor(ast, base);
                self.frame().scope.truncate(base);
                flwor
            }
            AstKind::Switch => self.switch(ast),
            AstKind::Typeswitch => self.typeswitch(ast),
            AstKind::TryCatch => self.try_catch(ast),
            AstKind::StringConstructor => {
                let mut parts = Vec::with_capacity(ast.children.len());
                for part in &ast.children {
                    parts.push(match (part.kind, part.children.first()) {
                        (AstKind::String, _) => Part::Text(part.text.clone()),
                        (_, Some(e)) => Part::Interpolation(self.compile(e)?),
                        (_, None) => continue,
                    });
                }
                Ok(make_string_constructor(parts, at))
            }
            AstKind::Ordered => match ast.children.first() {
                Some(e) => self.compile(e),
                None => Ok(make_empty(at)),
            },
            AstKind::Extension => {
                // No pragma is known: each is checked for its name, the expression is evaluated.
                for pragma in ast.children.iter().filter(|c| c.kind == AstKind::Pragma) {
                    self.uri_of(&pragma.name, "", pragma)?;
                }
                match ast.children.last().filter(|c| c.kind != AstKind::Pragma) {
                    Some(e) => self.compile(e),
                    None => Err(static_error("XQST0079", "an extension expression with no pragma this processor knows needs an expression", ast)),
                }
            }
            AstKind::Validate => Err(static_error("XQST0075", "this processor does not validate (the Schema Validation Feature)", ast)),
            _ => Err(not_yet("this kind of expression is", ast)),
        }
    }

    fn declared_type(&self, ast: &Ast) -> Result<Option<SeqTypeC>, XPathError> {
        ast.seq_type.as_deref().map(|t| resolve_sequence_type(t, self.sc, place_of(ast))).transpose()
    }

    /// A new variable named as ast names it: its slot.
    fn bind_named(&mut self, ast: &Ast) -> Result<u32, XPathError> {
        let uri = self.uri_of(&ast.name, "", ast)?;
        Ok(self.bind(uri, ast.name.local.clone()))
    }

    /// A collation URI as written (relative: against the static base URI); None when none is.
    fn collation_uri(&self, written: &str) -> Option<String> {
        (!written.is_empty()).then(|| resolve_reference(written, &self.sc.base_uri).unwrap_or_else(|| written.to_owned()))
    }

    /// The slots of the FLWOR's variables bound so far (base: where they start in the scope).
    fn live(&mut self, base: usize) -> Vec<u32> {
        self.frame().scope[base..].iter().map(|b| b.slot).collect()
    }

    /// The clauses in order, each bound expression compiled before its variables are in scope, then the return.
    fn flwor(&mut self, ast: &Ast, base: usize) -> C {
        let (clauses_ast, ret) = ast.children.split_at(ast.children.len() - 1);
        let mut clauses = Vec::with_capacity(clauses_ast.len());
        for c in clauses_ast {
            clauses.push(match c.kind {
                AstKind::ForBinding => {
                    let sequence = self.compile(&c.children[0])?;
                    let ty = self.declared_type(c)?;
                    if let Some(p) = c.children.get(1)
                        && self.uri_of(&p.name, "", p)? == self.uri_of(&c.name, "", c)?
                        && p.name.local == c.name.local
                    {
                        return Err(static_error("XQST0089", format!("the positional variable has the name of its for variable ${}", c.name), p));
                    }
                    let slot = self.bind_named(c)?;
                    let position = match c.children.get(1) {
                        Some(p) => Some(self.bind_named(p)?),
                        None => None,
                    };
                    Clause::For { slot, position, sequence, allowing_empty: !c.text.is_empty(), ty }
                }
                AstKind::LetBinding => {
                    let value = self.compile(&c.children[0])?;
                    let ty = self.declared_type(c)?;
                    Clause::Let { slot: self.bind_named(c)?, value, ty }
                }
                AstKind::Window => self.window(c)?,
                AstKind::Where => Clause::Where(self.compile(&c.children[0])?),
                AstKind::Count => Clause::Count(self.bind_named(c)?),
                AstKind::GroupBy => self.group_by(c, base)?,
                AstKind::OrderBy => {
                    let mut specs = Vec::with_capacity(c.children.len());
                    for spec in &c.children {
                        let has = |word: &str| spec.ops.iter().any(|o| o == word);
                        specs.push(OrderSpec {
                            key: self.compile(&spec.children[0])?,
                            descending: has("descending"),
                            empty_greatest: has("empty greatest") || (!has("empty least") && self.empty_greatest),
                            collation: self.collation_uri(&spec.text),
                        });
                    }
                    Clause::OrderBy { specs, live: self.live(base) }
                }
                _ => return Err(not_yet("this clause is", c)),
            });
        }
        let ret = self.compile(&ret[0])?;
        Ok(make_flwor(Flwor { clauses, ret, default_collation: self.sc.default_collation.clone() }, place_of(ast)))
    }

    /// for tumbling / sliding window: the start condition's variables in scope in its "when", the end condition's
    /// too in its own, then the window variable.
    fn window(&mut self, ast: &Ast) -> Result<Clause, XPathError> {
        let sequence = self.compile(&ast.children[0])?;
        let ty = self.declared_type(ast)?;
        let mut names: Vec<(String, &str)> = vec![(self.uri_of(&ast.name, "", ast)?, ast.name.local.as_str())];
        let mut conditions = Vec::with_capacity(2);
        for condition in &ast.children[1..] {
            let (when, vars_ast) = condition.children.split_last().expect("a window condition has its when");
            let mut vars = WindowVars::default();
            for v in vars_ast {
                let name = (self.uri_of(&v.name, "", v)?, v.name.local.as_str());
                if names.contains(&name) {
                    return Err(static_error("XQST0103", format!("the window clause binds ${} twice", v.name), v));
                }
                names.push(name);
                let slot = Some(self.bind_named(v)?);
                match v.text.as_str() {
                    "current" => vars.current = slot,
                    "at" => vars.position = slot,
                    "previous" => vars.previous = slot,
                    _ => vars.next = slot,
                }
            }
            conditions.push(WindowCondition { vars, when: self.compile(when)? });
        }
        let only = ast.children.get(2).is_some_and(|end| end.text == "only");
        let mut conditions = conditions.into_iter();
        let start = conditions.next().expect("a window has its start");
        let end = conditions.next();
        let slot = self.bind_named(ast)?;
        Ok(Clause::Window(Box::new(Window { sliding: ast.text == "sliding", slot, ty, sequence, start, end, only })))
    }

    /// group by: a spec with an expression binds a new variable (a let before the grouping); then each spec's
    /// grouping variable is the last of its name in the FLWOR's (XQST0094 when there is none).
    fn group_by(&mut self, ast: &Ast, base: usize) -> Result<Clause, XPathError> {
        let mut bindings = Vec::with_capacity(ast.children.len());
        for spec in &ast.children {
            bindings.push(match spec.children.first() {
                Some(e) => {
                    let value = self.compile(e)?;
                    Some((self.bind_named(spec)?, value))
                }
                None => None,
            });
        }
        let mut specs = Vec::with_capacity(ast.children.len());
        for (spec, binding) in ast.children.iter().zip(bindings) {
            let uri = self.uri_of(&spec.name, "", spec)?;
            let found = self.frame().scope[base..].iter().rev().find(|b| b.uri == uri && b.local == spec.name.local).map(|b| b.slot);
            let Some(slot) = found else {
                return Err(static_error("XQST0094", format!("the grouping variable ${} is not a variable of the FLWOR expression", spec.name), spec));
            };
            specs.push(GroupingSpec { slot, binding, ty: self.declared_type(spec)?, collation: self.collation_uri(&spec.text) });
        }
        Ok(Clause::GroupBy { specs, live: self.live(base) })
    }

    fn switch(&mut self, ast: &Ast) -> C {
        let operand = self.compile(&ast.children[0])?;
        let (default, cases_ast) = ast.children[1..].split_last().expect("a switch has its default");
        let mut cases = Vec::with_capacity(cases_ast.len());
        for case in cases_ast {
            let (result, operands) = case.children.split_last().expect("a case has its return");
            cases.push((self.compile_all(operands)?, self.compile(result)?));
        }
        let default = self.compile(default)?;
        Ok(make_switch(operand, cases, default, self.sc.default_collation.clone(), place_of(ast)))
    }

    fn typeswitch(&mut self, ast: &Ast) -> C {
        let operand = self.compile(&ast.children[0])?;
        let mut cases = Vec::with_capacity(ast.children.len() - 1);
        for case in &ast.children[1..] {
            let (result, alternatives) = case.children.split_last().expect("a case has its return");
            let mut types = Vec::with_capacity(alternatives.len());
            for alternative in alternatives {
                types.extend(self.declared_type(alternative)?);
            }
            let slot = if case.name.local.is_empty() { None } else { Some(self.bind_named(case)?) };
            let result = self.compile(result);
            if slot.is_some() {
                self.frame().scope.pop();
            }
            cases.push(TypeCase { types, slot, result: result? });
        }
        Ok(make_typeswitch(operand, cases, place_of(ast)))
    }

    /// try / catch: the error variables bound in every catch's handler, in slots the catches share.
    fn try_catch(&mut self, ast: &Ast) -> C {
        let body = self.compile(&ast.children[0])?;
        let base = self.frame().scope.len();
        let slots: Vec<u32> = ERROR_VARIABLES.iter().map(|local| self.bind(ERR_NAMESPACE.to_owned(), (*local).to_owned())).collect();
        let catches = self.catches(&ast.children[1..]);
        self.frame().scope.truncate(base);
        Ok(make_try_catch(body, catches?, slots[0], place_of(ast)))
    }

    fn catches(&mut self, catches_ast: &[Box<Ast>]) -> Result<Vec<Catch>, XPathError> {
        let mut catches = Vec::with_capacity(catches_ast.len());
        for catch in catches_ast {
            let (handler, names) = catch.children.split_last().expect("a catch has its handler");
            let mut tests = Vec::with_capacity(names.len());
            for name in names {
                let test = name.test.as_deref().expect("a catch name has its test");
                // Error names are not element names: an unprefixed one is in no namespace.
                tests.push(resolve_node_test(test, self.sc, false, place_of(name))?.name);
            }
            catches.push(Catch { tests, handler: self.compile(handler)? });
        }
        Ok(catches)
    }

    /// some / every's sequence, each item checked against the variable's declared type (XQuery only).
    pub(super) fn typed_binding(&self, sequence: ExprPtr, ast: &Ast) -> C {
        Ok(match self.declared_type(ast)? {
            Some(ty) => make_each_typed(sequence, ty, place_of(ast)),
            None => sequence,
        })
    }
}

/// Parses text as an XQuery 3.1 main module and compiles it against sc, as its prolog changes sc: XPathError for a
/// query that is not right, KXNI0001 for what this version does not do yet (functions declared, modules imported,
/// constructors ...). The prolog's variables become lets around the body; an external one takes the host's value of
/// the variable of its name (sc.variables), or its default.
pub fn compile_xquery(text: &str, sc: &StaticContext) -> Result<Arc<CompiledXPath>, XPathError> {
    let module = parse_xquery(text)?;
    let at = |line, column| crate::core::error::Place { line, column };
    if module.library.is_some() {
        return Err(XPathError::at("XPST0003", "a library module is not a query: it has no query body", at(1, 1)));
    }
    let mut sc = sc.clone();
    sc.namespaces.insert("local".into(), LOCAL_NAMESPACE.into());
    let mut empty_greatest = false;
    for decl in &module.prolog {
        let place = at(decl.line, decl.column);
        match &decl.kind {
            DeclKind::Namespace { prefix, uri } => {
                if matches!(prefix.as_str(), "xml" | "xmlns") || uri == crate::xml::XML_NAMESPACE {
                    return Err(XPathError::at("XQST0070", format!("the prefix {prefix} may not be bound to {uri}"), place));
                }
                sc.namespaces.insert(prefix.clone(), uri.clone());
            }
            DeclKind::DefaultNamespace { function: true, uri } => sc.default_function_namespace.clone_from(uri),
            DeclKind::DefaultNamespace { function: false, uri } => sc.default_element_namespace.clone_from(uri),
            DeclKind::DefaultCollation(uri) => sc.default_collation = resolve_reference(uri, &sc.base_uri).unwrap_or_else(|| uri.clone()),
            DeclKind::BaseUri(uri) => sc.base_uri = resolve_reference(uri, &sc.base_uri).unwrap_or_else(|| uri.clone()),
            DeclKind::EmptyOrder { greatest } => empty_greatest = *greatest,
            DeclKind::BoundarySpace { .. } | DeclKind::Ordering { .. } | DeclKind::DeclareOption { .. } | DeclKind::Variable { .. } => {}
            DeclKind::ContextItem { value: None, external: true, .. } => {}
            DeclKind::ImportSchema { .. } => return Err(XPathError::at("XQST0009", "this processor does not import schemas (the Schema Aware Feature)", place)),
            _ => return Err(XPathError::at("KXNI0001", "this declaration is not implemented yet", place)),
        }
    }
    let Some(body) = &module.body else {
        return Err(XPathError::at("XPST0003", "a main module needs a query body", at(1, 1)));
    };
    let mut compiler = Compiler::new(&sc);
    compiler.empty_greatest = empty_greatest;
    let mut clauses = Vec::new();
    for decl in &module.prolog {
        let DeclKind::Variable { name, seq_type, value, external, .. } = &decl.kind else {
            continue;
        };
        let place = at(decl.line, decl.column);
        let uri = resolve_uri(name, &sc, "", place)?;
        let host = sc.variables.iter().position(|v| v.local == name.local && v.uri == uri);
        let value = match (host, value) {
            (Some(i), _) if *external => {
                compiler.used_externals.insert(i);
                make_external_variable(i, place)
            }
            (_, Some(v)) => compiler.compile(v)?,
            _ => make_raise(XPathError::new("XPDY0002", format!("the external variable ${name} has no value")), place),
        };
        let ty = seq_type.as_ref().map(|t| resolve_sequence_type(t, &sc, place)).transpose()?;
        clauses.push(Clause::Let { slot: compiler.bind(uri, name.local.clone()), value, ty });
    }
    let mut root = compiler.compile(body)?;
    if !clauses.is_empty() {
        root = make_flwor(Flwor { clauses, ret: root, default_collation: sc.default_collation.clone() }, at(body.line, body.column));
    }
    let used_externals = compiler.used_externals.into_iter().collect();
    Ok(Arc::new(CompiledXPath { root, slot_count: compiler.frames[0].slot_count, external_count: sc.variables.len(), used_externals }))
}
