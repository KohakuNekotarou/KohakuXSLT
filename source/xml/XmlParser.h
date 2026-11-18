// The XML 1.0 / 1.1 parser. It never recurses: an element's depth costs heap, not stack.
#pragma once

#include "xml/Receiver.h"

#include <cstdint>
#include <functional>
#include <string>
#include <string_view>
#include <vector>

namespace kx
{

// Turns a whole document in a named encoding into UTF-8. Returns false when it does not know the
// encoding or the bytes are not valid in it. UTF-8, UTF-16, ISO-8859-1 and US-ASCII never reach it.
using DecodeHook = std::function<bool(const std::string& encodingName, std::string_view bytes, std::string& utf8Out)>;

// What an EntityResolver did with a system identifier.
enum class FetchResult
{
	Read,	   // bytes and resolvedUri are filled
	Refused,   // it does not read this kind of identifier (not a file, say); error says why
	Failed,	   // it should have been readable and was not (a missing file, say); error says why
};

// Fetches an external entity or DTD: systemId as written, baseUri the URI of the entity it was declared in.
// When it reads it, fills bytes and resolvedUri (the base for the entity's own relative references).
// The parser does not read an external DTD subset, or an external parameter entity between declarations,
// that is refused (as without a resolver); every other refusal and every failure is an error (XML-IO).
using EntityResolver = std::function<FetchResult(const std::string& systemId, const std::string& baseUri, std::string& bytes,
												 std::string& resolvedUri, std::string& error)>;

struct ParseOptions
{
	std::string baseUri;
	// For encodings other than UTF-8, UTF-16, ISO-8859-1 and US-ASCII; without it they are refused (XML-ENC).
	DecodeHook decoder;
	// For the external DTD subset, external parameter entities and external general entities. Without it
	// none of them is read (a reference to an entity they might declare is an error that says so).
	EntityResolver resolver;
	// With a resolver: read the external DTD subset (the internal subset still comes first and wins).
	bool loadExternalDtd = true;
	// The most characters entity references may expand to in one document (XML-LIMIT beyond it).
	uint64_t maxEntityExpansion = 10'000'000;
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

// Parses a whole document that is already UTF-8 and delivers it to out, its names interned in pool
// (Namespaces in XML 1.0 applied; XML 1.1 and Namespaces in XML 1.1 when it declares version 1.1).
// Throws XmlError when the document is not well-formed or not namespace-well-formed, or an external
// entity it needs cannot be read. dtdOut, when given, receives the DTD's facts.
void ParseXml(std::string_view utf8, const ParseOptions& options, NamePool& pool, Receiver& out, DtdInfo* dtdOut = nullptr);

// Parses a whole document as bytes: the encoding comes from the byte-order mark, the first four
// bytes and the XML declaration (XML 1.0 Appendix F). Throws XmlError (XML-ENC) when it cannot be decoded.
void ParseXmlBytes(std::string_view bytes, const ParseOptions& options, NamePool& pool, Receiver& out, DtdInfo* dtdOut = nullptr);

}	// namespace kx
