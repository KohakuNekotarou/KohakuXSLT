// Errors the library throws. They never leave the library's entry points (kx/kx.h catches them).
#pragma once

#include <cstdint>
#include <stdexcept>
#include <string>

namespace kx
{

// A document that is not well-formed XML, or that the parser refuses to read.
// code: "XML-WF" (well-formedness), "XML-NS" (namespaces), "XML-ENC" (encoding), "XML-LIMIT" (a limit was reached),
// "XML-IO" (an external entity or DTD could not be read).
// line and column are 1-based; the column counts code points. They name the first character of what is wrong,
// in the document or external entity uri names.
struct XmlError : std::runtime_error
{
	XmlError(std::string code, std::string message, std::string uri, uint32_t line, uint32_t column);

	std::string code;
	std::string uri;
	uint32_t line;
	uint32_t column;

	// "<uri>:<line>:<column>: <message>" (the uri part left out when there is none).
	std::string Describe() const;
};

// An error in an XPath expression, found reading it or evaluating it. code: the error's name in the
// specifications ("XPST0003", "FOAR0001", ...). line and column (1-based, the column counting code points)
// place it in the expression; 0 when there is no place to name.
struct XPathError : std::runtime_error
{
	XPathError(std::string code, std::string message, uint32_t line, uint32_t column);

	std::string code;
	// The namespace URI of the code; "" for the standard error namespace (fn:error can raise other ones).
	std::string codeNamespace;
	uint32_t line;
	uint32_t column;

	// "<line>:<column>: <code>: <message>" (the place left out when there is none).
	std::string Describe() const;
};

}	// namespace kx
