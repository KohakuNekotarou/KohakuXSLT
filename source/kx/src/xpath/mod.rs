//! XPath 3.1: the lexer, the syntax tree and the parser; the static and dynamic contexts, the compiler and the
//! evaluator.

pub mod ast;
pub mod compat;
pub mod compiler;
pub mod context;
pub mod describe;
pub mod expr;
pub mod expr_call;
pub mod expr_core;
pub mod expr_functions;
pub mod expr_maps;
pub mod expr_path;
pub mod expr_types;
pub mod focus;
pub mod expath;
pub mod fn_array;
pub mod fn_archive;
pub mod fn_file;
pub mod fn_binary;
pub mod fn_constructors;
pub mod fn_core;
pub mod fn_datetime;
pub mod fn_doc;
pub mod fn_format;
pub mod fn_hof;
pub mod fn_id;
pub mod fn_json;
pub mod fn_map;
pub mod fn_math;
pub mod fn_node;
pub mod fn_parse_xml;
pub mod fn_qname;
pub mod fn_regex;
pub mod fn_serialize;
pub mod fn_string;
pub mod fn_transform;
pub mod fn_uri;
pub mod function_item;
pub mod functions;
pub mod lexer;
pub mod node_test;
pub mod options;
pub mod parser;
pub mod resources;
pub mod sequence_types;
pub mod spec_signatures;
pub mod subtype;
pub mod text_decode;
#[cfg(test)]
mod test_helpers;
#[cfg(test)]
mod tests_compat;
#[cfg(test)]
mod tests_eval_binary;
#[cfg(test)]
mod tests_eval_core;
#[cfg(test)]
mod tests_eval_dates;
#[cfg(test)]
mod tests_eval_functions;
#[cfg(test)]
mod tests_eval_lists;
#[cfg(test)]
mod tests_eval_maps;
#[cfg(test)]
mod tests_eval_path;
#[cfg(test)]
mod tests_eval_types;
#[cfg(test)]
mod tests_fn_collation;
#[cfg(test)]
mod tests_fn_core;
#[cfg(test)]
mod tests_fn_datetime;
#[cfg(test)]
mod tests_fn_doc;
#[cfg(test)]
mod tests_fn_format;
#[cfg(test)]
mod tests_fn_hof;
#[cfg(test)]
mod tests_fn_json;
#[cfg(test)]
mod tests_fn_map_array;
#[cfg(test)]
mod tests_fn_math;
#[cfg(test)]
mod tests_fn_binary;
#[cfg(test)]
mod tests_fn_archive;
#[cfg(test)]
mod tests_fn_file;
#[cfg(test)]
mod tests_fn_node;
#[cfg(test)]
mod tests_fn_node_ids;
#[cfg(test)]
mod tests_fn_parse;
#[cfg(test)]
mod tests_fn_regex;
#[cfg(test)]
mod tests_fn_serialize;
#[cfg(test)]
mod tests_fn_serialize_html;
#[cfg(test)]
mod tests_fn_serialize_methods;
#[cfg(test)]
mod tests_fn_serialize_xml;
#[cfg(test)]
mod tests_fn_string;
#[cfg(test)]
mod tests_fn_text;
#[cfg(test)]
mod tests_fn_transform;
#[cfg(test)]
mod tests_fn_uri;
#[cfg(test)]
mod tests_lexer;
#[cfg(test)]
mod tests_xml_version;
#[cfg(test)]
mod tests_made_bytes;
#[cfg(test)]
mod tests_parser_expr;
#[cfg(test)]
mod tests_parser_path;
#[cfg(test)]
mod tests_predicates;

pub use compiler::{CompiledXPath, compile_xpath, evaluate, evaluate_with_focus};
pub use context::{DynamicContext, Focus, HELD_TIMES, HeldBytes, Limits, Meter, StaticContext, TransformHost};
pub use functions::{FunctionLibrary, core_functions};
pub use describe::describe_sequence;
