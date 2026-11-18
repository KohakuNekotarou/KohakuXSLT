// Fetching external entities and DTDs from files (the only kind of URI it reads).
#pragma once

#include "xml/XmlParser.h"

namespace kx::host
{

// The largest file FileEntityResolver reads unless told otherwise.
constexpr uint64_t kMaxEntityFileBytes = 64ull << 20;

// An EntityResolver over the file system: a system identifier is a path or a file: URI, a relative one
// taken from the referring entity's base (a path or a file: URI). http:, https: and every other scheme
// are refused, and so is whatever MayReadEntityFile refuses. Only regular files of at most maxBytes are read.
EntityResolver FileEntityResolver(uint64_t maxBytes = kMaxEntityFileBytes);

// Whether a document whose base is base may have target (both paths, UTF-8) read for it. False, with why, for a
// device - \\.\..., \\?\..., or a reserved name (CON, PRN, AUX, NUL, COM1-9, LPT1-9, CONIN$, CONOUT$, with any
// extension) in any folder - and for another machine's share: \\server\... is read only when base is on
// \\server too, so a document cannot make Windows contact a machine of its choosing.
bool MayReadEntityFile(const std::string& target, const std::string& base, std::string& why);

}	// namespace kx::host
