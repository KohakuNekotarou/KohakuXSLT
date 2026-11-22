// Kohaku XSLT - the C++ entry points a plug-in calls, inline over the C entry points of kohaku_xslt.lib
// (kx_c.h): the same four functions the C++ library had, so a plug-in moves to the Rust library unchanged.
// Paths and strings are UTF-8. None of them throws.
#pragma once

#include "kx/kx_c.h"

#include <string>

namespace kx
{

namespace detail
{

// The string the library returned, given back to it.
inline std::string Take(char* s)
{
	std::string out = s != nullptr ? std::string(s) : std::string();
	kx_free_string(s);
	return out;
}

}	// namespace detail

// The library's name and version: "Kohaku XSLT <major>.<minor>.<patch>".
inline const char* Version()
{
	return kx_version();
}

// Reads an XML file (any encoding the parser knows) and writes it back out as UTF-8 XML. On failure returns
// false with error set: "<path>:<line>:<column>: <message>" when the input is not well-formed, else what went wrong.
inline bool CopyXmlFile(const std::string& inUtf8Path, const std::string& outUtf8Path, std::string& error)
{
	char* e = nullptr;
	const bool ok = kx_copy_xml_file(inUtf8Path.c_str(), outUtf8Path.c_str(), &e) != 0;
	error = detail::Take(e);
	return ok;
}

// Parses an XML file; false with error set as CopyXmlFile says when it cannot be read or is not well-formed.
inline bool CheckXmlFile(const std::string& utf8Path, std::string& error)
{
	char* e = nullptr;
	const bool ok = kx_check_xml_file(utf8Path.c_str(), &e) != 0;
	error = detail::Take(e);
	return ok;
}

// CopyXmlFile in memory: inBytes written back out as UTF-8 XML into outUtf8. baseUri names the document in error
// messages and is the base for relative external identifiers (with none, relative ones are not read).
inline bool CopyXml(const std::string& inBytes, const std::string& baseUri, std::string& outUtf8, std::string& error)
{
	char* o = nullptr;
	char* e = nullptr;
	const bool ok = kx_copy_xml(inBytes.data(), inBytes.size(), baseUri.c_str(), &o, &e) != 0;
	std::string result = detail::Take(o);
	if (ok)
		outUtf8 = std::move(result);
	error = detail::Take(e);
	return ok;
}

}	// namespace kx
