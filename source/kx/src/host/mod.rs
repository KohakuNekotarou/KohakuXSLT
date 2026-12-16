//! What the processor needs of the machine it runs on: whole files by UTF-8 path, external entities fetched from
//! files under rules that keep a document from reaching other machines or devices, and threads of a known stack.

pub mod files;
pub mod resolver;
pub mod thread;

pub use files::{files_under, read_file, read_file_start, secondary_result_path, write_file, xml_files_under};
pub use resolver::{FileEntityResolver, MAX_ENTITY_FILE_BYTES, file_uri_of, file_uri_path, lexically_normal, may_read_entity_file, may_read_named_file};
pub use thread::run_with_stack;
