//! Whether an expression's value can depend on the focus it is evaluated with (XPath 3.1 section 2.1.2). A predicate
//! whose value cannot is asked once, not of every item.

use super::ast::{Ast, AstKind};

/// The functions that read the focus, by local name and number of arguments: those F&O 3.1 calls focus-dependent
/// (the forms that leave the context item out, fn:position and fn:last, fn:lang, fn:id, fn:element-with-id and
/// fn:idref without their node) and XSLT 3.0's (sections 16.3.3, 18.2.2, 18.3.3, 20.2.2, 20.3.2 and 20.3.3). A
/// function of another namespace with one of these names is taken to read it as well: that costs time only.
const READS_FOCUS: &[(&str, usize)] = &[
    ("accumulator-after", 1),
    ("accumulator-before", 1),
    ("base-uri", 0),
    ("copy-of", 0),
    ("data", 0),
    ("document-uri", 0),
    ("element-with-id", 1),
    ("generate-id", 0),
    ("has-children", 0),
    ("id", 1),
    ("idref", 1),
    ("key", 2),
    ("lang", 1),
    ("last", 0),
    ("local-name", 0),
    ("name", 0),
    ("namespace-uri", 0),
    ("nilled", 0),
    ("node-name", 0),
    ("normalize-space", 0),
    ("number", 0),
    ("path", 0),
    ("position", 0),
    ("root", 0),
    ("snapshot", 0),
    ("string", 0),
    ("string-length", 0),
    ("unparsed-entity-public-id", 1),
    ("unparsed-entity-uri", 1),
];

/// Whatever their arguments: fn:function-lookup gives a function that has the focus of the lookup, and XSLT's
/// current() is left to every item's turn.
const READS_FOCUS_ALWAYS: &[&str] = &["current", "function-lookup"];

fn function_reads_focus(local: &str, arity: usize) -> bool {
    READS_FOCUS_ALWAYS.contains(&local) || READS_FOCUS.contains(&(local, arity))
}

/// Whether the value of ast may depend on the focus ast is evaluated with. Only the parts that have that focus
/// count: the steps after a path's first, the right-hand side of "!" and a predicate have one of their own, and the
/// body of an inline function has none.
pub fn reads_focus(ast: &Ast) -> bool {
    let mut pending = vec![ast];
    while let Some(a) = pending.pop() {
        let children = a.children.iter().map(|c| c.as_ref());
        // Every kind is named: a new one is to be thought about here.
        match a.kind {
            AstKind::ContextItem | AstKind::Root | AstKind::Step | AstKind::UnaryLookup => return true,
            // Only met under a postfix expression or a step, which do not hand it on.
            AstKind::Predicate => return true,
            AstKind::Integer | AstKind::Decimal | AstKind::Double | AstKind::String | AstKind::VarRef | AstKind::Empty | AstKind::Placeholder | AstKind::Param | AstKind::InlineFunction => {}
            AstKind::FunctionCall => {
                if function_reads_focus(&a.name.local, a.children.len()) {
                    return true;
                }
                pending.extend(children);
            }
            AstKind::NamedFunctionRef => {
                if a.text.parse().map_or(true, |arity| function_reads_focus(&a.name.local, arity)) {
                    return true;
                }
            }
            AstKind::Path | AstKind::SimpleMap => pending.extend(children.take(1)),
            AstKind::Postfix => pending.extend(children.filter(|c| c.kind != AstKind::Predicate)),
            AstKind::Arrow => {
                for (i, part) in children.enumerate() {
                    // The operand is the first argument of the function a step names.
                    if i > 0 && part.kind == AstKind::FunctionCall {
                        if function_reads_focus(&part.name.local, part.children.len() + 1) {
                            return true;
                        }
                        pending.extend(part.children.iter().map(|c| c.as_ref()));
                    } else {
                        pending.push(part);
                    }
                }
            }
            AstKind::MapConstructor
            | AstKind::MapEntry
            | AstKind::SquareArray
            | AstKind::CurlyArray
            | AstKind::Arguments
            | AstKind::Lookup
            | AstKind::Sequence
            | AstKind::For
            | AstKind::Let
            | AstKind::Some
            | AstKind::Every
            | AstKind::If
            | AstKind::Or
            | AstKind::And
            | AstKind::GeneralCompare
            | AstKind::ValueCompare
            | AstKind::NodeCompare
            | AstKind::Concat
            | AstKind::Range
            | AstKind::Additive
            | AstKind::Multiplicative
            | AstKind::Union
            | AstKind::IntersectExcept
            | AstKind::InstanceOf
            | AstKind::TreatAs
            | AstKind::CastableAs
            | AstKind::CastAs
            | AstKind::Unary
            | AstKind::DynamicCall => pending.extend(children),
            // XQuery's expressions are not compiled yet: everything under them counts until they are.
            AstKind::Annotation
            | AstKind::Flwor
            | AstKind::ForBinding
            | AstKind::LetBinding
            | AstKind::Window
            | AstKind::WindowStart
            | AstKind::WindowEnd
            | AstKind::WindowVar
            | AstKind::Where
            | AstKind::Count
            | AstKind::GroupBy
            | AstKind::GroupingSpec
            | AstKind::OrderBy
            | AstKind::OrderSpec
            | AstKind::Switch
            | AstKind::SwitchCase
            | AstKind::Typeswitch
            | AstKind::TypeswitchCase
            | AstKind::TypeAlt
            | AstKind::TryCatch
            | AstKind::Catch
            | AstKind::CatchName
            | AstKind::Extension
            | AstKind::Pragma
            | AstKind::Validate
            | AstKind::Ordered
            | AstKind::DirElement
            | AstKind::DirNamespace
            | AstKind::DirAttribute
            | AstKind::DirComment
            | AstKind::DirPi
            | AstKind::Enclosed
            | AstKind::CompDocument
            | AstKind::CompElement
            | AstKind::CompAttribute
            | AstKind::CompNamespace
            | AstKind::CompText
            | AstKind::CompComment
            | AstKind::CompPi
            | AstKind::StringConstructor
            | AstKind::Insert
            | AstKind::Delete
            | AstKind::Replace
            | AstKind::Rename
            | AstKind::CopyModify
            | AstKind::TransformWith
            | AstKind::InvokeUpdating => pending.extend(children),
        }
    }
    false
}
