//! XPath 3.1: the lexer, the syntax tree and the parser.

pub mod ast;
pub mod lexer;
pub mod parser;
#[cfg(test)]
mod tests_lexer;
#[cfg(test)]
mod tests_parser_expr;
#[cfg(test)]
mod tests_parser_path;
