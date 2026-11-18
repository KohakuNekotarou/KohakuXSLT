// Kohaku XSLT - the entry points a host (KohakuTest, kxrun) calls. This header includes nothing
// from the InDesign SDK and defines no macros, so it can be included after any other header.
#pragma once

#include <string>

namespace kx
{

// The library's name and version: "Kohaku XSLT <major>.<minor>.<patch>".
const char* Version();

// Every entry point below reads an external DTD and external entities from files, a relative one taken
// from the document's path (or base URI). One named by http:, https: or any URI other than file: is not
// fetched: an external DTD then is not read (an entity it would have declared is an error that says so),
// and an external entity referenced in the document is an error.

// Reads an XML file (any encoding the parser knows) and writes it back out as UTF-8 XML.
// Paths are UTF-8. On failure returns false with error set: "<path>:<line>:<column>: <message>"
// when the input is not well-formed, otherwise what went wrong. Never throws.
bool CopyXmlFile(const std::string& inUtf8Path, const std::string& outUtf8Path, std::string& error);

// Parses an XML file (any encoding the parser knows); false with error set as CopyXmlFile says when
// it cannot be read or is not well-formed. Never throws.
bool CheckXmlFile(const std::string& utf8Path, std::string& error);

// CopyXmlFile in memory: inBytes (any encoding the parser knows) written back out as UTF-8 XML into
// outUtf8. baseUri names the document in error messages and is the base for relative external
// identifiers (with none, relative ones are not read). Never throws.
bool CopyXml(const std::string& inBytes, const std::string& baseUri, std::string& outUtf8, std::string& error);

}	// namespace kx
