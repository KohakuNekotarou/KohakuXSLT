// The XML 1.0 parser. It never recurses: an element's depth costs heap, not stack.
#pragma once

#include "xml/Receiver.h"

#include <cstdint>
#include <string>
#include <string_view>
#include <vector>

namespace kx
{

struct ParseOptions
{
	std::string baseUri;
	// The most characters entity references may expand to in one document (XML-LIMIT beyond it).
	uint64_t maxEntityExpansion = 10'000'000;
	// Not yet used: the external DTD subset is never read (a reference to an entity it may declare is an error).
	bool loadExternalDtd = false;
};

// What the document type declaration said, for the parts of XPath that need it (unparsed-entity-uri).
struct DtdInfo
{
	struct UnparsedEntity
	{
		std::string name;
		std::string systemId;
		std::string publicId;
		std::string notation;
	};

	bool hasDoctype = false;
	bool hasExternalSubset = false;
	std::string rootName;
	std::string systemId;
	std::string publicId;
	std::vector<UnparsedEntity> unparsedEntities;
};

// Parses a whole document that is already UTF-8 and delivers it to out.
// Throws XmlError when the document is not well-formed. dtdOut, when given, receives the DTD's facts.
void ParseXml(std::string_view utf8, const ParseOptions& options, Receiver& out, DtdInfo* dtdOut = nullptr);

}	// namespace kx
