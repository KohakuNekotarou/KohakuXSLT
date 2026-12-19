//! XSLT 3.0: a stylesheet compiled (compile) into an immutable Stylesheet, and run (Transformer) - the instructions
//! evaluated against an Out (out), their XPath expressions in XSLT's static and dynamic contexts. Independent of the
//! host: what a transformation may read comes from its DynamicContext.

mod accumulators;
mod associated;
mod analyze;
mod character_maps;
mod attribute_table;
mod compile;
mod conditional;
mod copying;
mod declarations;
mod embedded;
pub(crate) mod eval;
mod evaluate;
mod flow;
mod functions;
mod globals;
mod group;
mod instructions;
mod iterate;
mod keys;
mod maps;
mod modules;
mod number;
mod out;
pub(crate) use instructions::OutName;
pub(crate) use out::{Out, Rules, SequenceOut, TreeOut};
mod output;
mod build;
mod package_version;
mod overrides;
mod packages;
mod patterns;
mod record;
mod result_document;
mod source_document;
mod stream_merge;
mod stream_modes;
mod stream_project;
mod streamability;
mod streamability_table;
mod sort;
mod static_eval;
mod strip;
mod templates;
mod transform_fn;
mod try_catch;
#[cfg(test)]
mod test_helpers;
#[cfg(test)]
mod tests_accumulators;
#[cfg(test)]
mod tests_stream_accumulators;
#[cfg(test)]
mod tests_character_maps;
#[cfg(test)]
mod tests_backwards;
#[cfg(test)]
mod tests_base_uri;
#[cfg(test)]
mod tests_compile;
#[cfg(test)]
mod tests_evaluate;
#[cfg(test)]
mod tests_output_escaping;
#[cfg(test)]
mod tests_globals;
#[cfg(test)]
mod tests_group_merge;
#[cfg(test)]
mod tests_instructions;
#[cfg(test)]
mod tests_keys;
#[cfg(test)]
mod tests_compile_limits;
#[cfg(test)]
mod tests_made_bytes;
#[cfg(test)]
mod tests_number;
#[cfg(test)]
mod tests_copying;
#[cfg(test)]
mod tests_package_version;
#[cfg(test)]
mod tests_overrides;
#[cfg(test)]
mod tests_package_local;
#[cfg(test)]
mod tests_packages;
#[cfg(test)]
mod tests_unparsed_entities;
#[cfg(test)]
mod tests_use_package;
#[cfg(test)]
mod tests_variable_picks;
#[cfg(test)]
mod tests_parentless;
#[cfg(test)]
mod tests_regex_iterate;
#[cfg(test)]
mod tests_result_document;
#[cfg(test)]
mod tests_flow;
#[cfg(test)]
mod tests_source_document;
#[cfg(test)]
mod tests_burst;
#[cfg(test)]
mod tests_stream_merge;
#[cfg(test)]
mod tests_stream_modes;
#[cfg(test)]
mod tests_stream_project;
#[cfg(test)]
mod tests_streamability;
#[cfg(test)]
mod tests_try_conditional;
#[cfg(test)]
mod tests_associated;
#[cfg(test)]
mod tests_embedded;
#[cfg(test)]
mod tests_modules;
#[cfg(test)]
mod tests_modes;
#[cfg(test)]
mod tests_strip_alias_sets;
#[cfg(test)]
mod tests_sort;
#[cfg(test)]
mod tests_static;
#[cfg(test)]
mod tests_error_places;
#[cfg(test)]
mod tests_templates;
#[cfg(test)]
mod tests_transform_fn;
#[cfg(test)]
mod tests_rest;

pub use associated::{associated_module, associated_stylesheet};
pub use compile::{CompileOptions, compile};
pub(crate) use compile::compile_within;
pub use embedded::{embedded_module, stylesheet_module_at};
pub use packages::{MAX_INSTANCES, MAX_USE_DEPTH, PackageSource};
pub use eval::{Initial, Message, OutputFormat, Results, SecondaryResult, StreamedSource, Transformer};
pub use flow::{ResultSink, ResultWriter};
pub use instructions::Stylesheet;
pub use transform_fn::TransformFn;

/// The XSLT namespace.
pub const XSLT_NAMESPACE: &str = "http://www.w3.org/1999/XSL/Transform";
