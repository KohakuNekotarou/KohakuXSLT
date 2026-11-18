// Fetching external entities and DTDs from files (the only kind of URI it reads).
#pragma once

#include "xml/XmlParser.h"

namespace kx::host
{

// An EntityResolver over the file system: a system identifier is a path or a file: URI, a relative one
// taken from the referring entity's base (a path or a file: URI). http:, https: and every other scheme
// are refused.
EntityResolver FileEntityResolver();

}	// namespace kx::host
