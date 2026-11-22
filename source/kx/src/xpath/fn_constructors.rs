//! The constructor functions of the atomic types (F&O 3.1 section 18): xs:T($arg as xs:anyAtomicType?) as xs:T?,
//! which casts its argument (a QName's prefix taken from the static context of the call), and those of the union
//! types xs:numeric and xs:error.

use super::functions::{FunctionLibrary, define, optional_atomic};
use crate::core::error::XPathError;
use crate::xdm::cast::cast;
use crate::xdm::item::{Item, Sequence};
use crate::xdm::types::{Type, XS_NAMESPACE};

pub fn register_constructor_functions(lib: &mut FunctionLibrary) {
    for ty in Type::ALL {
        if ty == Type::AnyAtomic || ty == Type::Notation {
            continue; // abstract: no constructor functions (XPST0017)
        }
        define(lib, XS_NAMESPACE, ty.local_name(), &["xs:anyAtomicType?"], move |call, a| {
            let Some(value) = optional_atomic(&a[0]) else {
                return Ok(Sequence::new());
            };
            let namespaces = call.site.namespaces.clone();
            let resolver = move |prefix: &str| namespaces.resolve(prefix);
            Ok(vec![Item::Atomic(cast(value, ty, Some(&resolver))?)])
        });
    }
    define(lib, XS_NAMESPACE, "numeric", &["xs:anyAtomicType?"], |_, a| {
        let Some(value) = optional_atomic(&a[0]) else {
            return Ok(Sequence::new());
        };
        Ok(vec![Item::Atomic(if value.ty().is_numeric() { value.clone() } else { cast(value, Type::Double, None)? })])
    });
    define(lib, XS_NAMESPACE, "error", &["xs:anyAtomicType?"], |_, a| {
        if a[0].is_empty() {
            return Ok(Sequence::new());
        }
        Err(XPathError::new("FORG0001", "no value can be cast to xs:error"))
    });
}
