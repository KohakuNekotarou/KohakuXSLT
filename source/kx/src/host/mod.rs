//! What the processor needs of the machine it runs on: whole files by UTF-8 path, external entities fetched from
//! files under rules that keep a document from reaching other machines or devices, and threads of a known stack.

pub mod files;
pub mod resolver;
pub mod thread;

pub use files::{read_file, write_file};
pub use resolver::{FileEntityResolver, MAX_ENTITY_FILE_BYTES, may_read_entity_file};
pub use thread::run_with_stack;
