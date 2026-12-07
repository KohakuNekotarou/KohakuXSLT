//! fn:transform (F&O 3.1 section 16.3.2): the transformation is the host's to run (DynamicContext::transform_host).
//! Without a host the function is disabled, FOXT0004: an XPath expression evaluated on its own has no XSLT
//! processor to call.

use super::context::FN_NAMESPACE;
use super::functions::{CallContext, FunctionLibrary, define};
use super::options::options_map;
use crate::core::error::XPathError;
use crate::xdm::item::Sequence;

fn transform(call: &mut CallContext<'_>, a: &[Sequence]) -> Result<Sequence, XPathError> {
    let options = options_map(&a[0])?;
    let Some(host) = call.dynamic.transform_host.clone() else {
        return Err(XPathError::new("FOXT0004", "fn:transform is disabled: nothing here runs a transformation"));
    };
    call.dynamic.enter_transform()?;
    let result = host.transform(options, &call.site.base_uri, call.dynamic);
    call.dynamic.leave_transform();
    result
}

pub fn register_transform_functions(lib: &mut FunctionLibrary) {
    define(lib, FN_NAMESPACE, "transform", &["map(*)"], |call, a| transform(call, a));
}
