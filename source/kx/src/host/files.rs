//! Reading and writing whole files by UTF-8 path.

/// The bytes of the file at `path`, or why they could not be read.
pub fn read_file(path: &str) -> Result<Vec<u8>, String> {
    std::fs::read(path).map_err(|e| format!("cannot read {path}: {e}"))
}

/// Writes `bytes` to the file at `path` (replacing it), or says why it could not.
pub fn write_file(path: &str, bytes: &[u8]) -> Result<(), String> {
    std::fs::write(path, bytes).map_err(|e| format!("cannot write {path}: {e}"))
}
