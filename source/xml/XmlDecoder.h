// Working out a document's encoding and turning it into UTF-8 (XML 1.0 Appendix F).
#pragma once

#include "xml/XmlParser.h"

#include <string>
#include <string_view>

namespace kx
{

// The document as UTF-8. The byte-order mark decides first, then the first four bytes, then the
// encoding named by the XML declaration. Throws XmlError (XML-ENC) when the encoding is not
// supported, the bytes are not valid in it, or the byte-order mark and the declaration disagree.
// UTF-8 input is returned as it is (the parser checks it); a byte-order mark is dropped.
std::string DecodeXmlBytes(std::string_view bytes, const ParseOptions& options);

}	// namespace kx
