// A sequence as one line of text, for tests and diagnostics.
#pragma once

#include "xdm/Item.h"

#include <cstddef>
#include <string>

namespace kx::xpath
{

// The items separated by ", ", "()" for none. An atomic value is "<type> <value>": the type's local name, the
// value in its canonical form, in double quotes for strings, untyped atomic values and URIs ("string \"a\""),
// as {uri}prefix:local for QNames ("QName {urn:p}p:a"). A node is "document", "element p:a",
// "attribute id=\"1\"", "text \"x\"", "comment \"c\"", "processing-instruction t" or "namespace p". Past
// maxChars the text is cut and ends in "...".
std::string DescribeSequence(const xdm::Sequence& sequence, size_t maxChars = 300);

}	// namespace kx::xpath
