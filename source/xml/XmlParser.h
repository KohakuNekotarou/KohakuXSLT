// The XML 1.0 parser. It never recurses: an element's depth costs heap, not stack.
#pragma once

#include "xml/Receiver.h"

#include <cstdint>
#include <string>
#include <string_view>

namespace kx
{

struct ParseOptions
{
	std::string baseUri;
	// The most characters entity references may expand to in one document (XML-LIMIT beyond it).
	uint64_t maxEntityExpansion = 10'000'000;
	bool loadExternalDtd = false;
};

// Parses a whole document that is already UTF-8 and delivers it to out.
// Throws XmlError when the document is not well-formed.
void ParseXml(std::string_view utf8, const ParseOptions& options, Receiver& out);

}	// namespace kx
