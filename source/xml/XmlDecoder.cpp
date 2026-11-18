#include "xml/XmlDecoder.h"

#include "core/Error.h"
#include "core/Utf8.h"

#include <cstdint>

namespace kx
{

namespace
{

constexpr const char* kENC = "XML-ENC";

std::string Lower(std::string_view s)
{
	std::string out(s);
	for (char& c : out)
	{
		if (c >= 'A' && c <= 'Z')
			c = static_cast<char>(c - 'A' + 'a');
	}
	return out;
}

bool IsUtf8Name(const std::string& n)
{
	return n == "utf-8" || n == "utf8";
}

bool IsUtf16Name(const std::string& n)
{
	return n == "utf-16" || n == "utf-16le" || n == "utf-16be" || n == "utf16";
}

bool IsLatin1Name(const std::string& n)
{
	return n == "iso-8859-1" || n == "iso_8859-1" || n == "iso8859-1" || n == "latin1" || n == "l1" || n == "cp819" ||
		   n == "ibm819" || n == "iso-ir-100";
}

bool IsAsciiName(const std::string& n)
{
	return n == "us-ascii" || n == "ascii" || n == "iso646-us" || n == "ansi_x3.4-1968";
}

[[noreturn]] void Fail(const ParseOptions& options, const std::string& message, uint32_t line = 1, uint32_t column = 1)
{
	throw XmlError(kENC, message, options.baseUri, line, column);
}

// The encoding name in the XML declaration at the start of ASCII-compatible text, or "" when there is none.
std::string DeclaredEncoding(std::string_view text)
{
	if (text.compare(0, 5, "<?xml") != 0)
		return std::string();
	const size_t end = text.find("?>");
	if (end == std::string_view::npos)
		return std::string();
	const std::string_view decl = text.substr(0, end);
	size_t p = decl.find("encoding");
	if (p == std::string_view::npos)
		return std::string();
	p += 8;
	while (p < decl.size() && (decl[p] == ' ' || decl[p] == '\t' || decl[p] == '\r' || decl[p] == '\n'))
		++p;
	if (p >= decl.size() || decl[p] != '=')
		return std::string();
	++p;
	while (p < decl.size() && (decl[p] == ' ' || decl[p] == '\t' || decl[p] == '\r' || decl[p] == '\n'))
		++p;
	if (p >= decl.size() || (decl[p] != '"' && decl[p] != '\''))
		return std::string();
	const char quote = decl[p++];
	const size_t close = decl.find(quote, p);
	if (close == std::string_view::npos)
		return std::string();
	return std::string(decl.substr(p, close - p));
}

std::string Utf16ToUtf8(std::string_view bytes, size_t start, bool bigEndian, const ParseOptions& options)
{
	if ((bytes.size() - start) % 2 != 0)
		Fail(options, "a UTF-16 document has an odd number of bytes");
	const auto unit = [&](size_t i) -> uint32_t {
		const uint32_t a = static_cast<unsigned char>(bytes[i]);
		const uint32_t b = static_cast<unsigned char>(bytes[i + 1]);
		return bigEndian ? (a << 8) | b : a | (b << 8);
	};
	std::string out;
	out.reserve((bytes.size() - start) / 2 * 3 / 2);
	for (size_t i = start; i < bytes.size(); i += 2)
	{
		uint32_t u = unit(i);
		if (u >= 0xD800 && u <= 0xDBFF)
		{
			if (i + 3 >= bytes.size())
				Fail(options, "a UTF-16 high surrogate is not followed by a low surrogate");
			const uint32_t v = unit(i + 2);
			if (v < 0xDC00 || v > 0xDFFF)
				Fail(options, "a UTF-16 high surrogate is not followed by a low surrogate");
			u = 0x10000 + ((u - 0xD800) << 10) + (v - 0xDC00);
			i += 2;
		}
		else if (u >= 0xDC00 && u <= 0xDFFF)
		{
			Fail(options, "a UTF-16 low surrogate stands alone");
		}
		utf8::Append(out, static_cast<char32_t>(u));
	}
	return out;
}

std::string FromUtf16(std::string_view bytes, size_t start, bool bigEndian, const ParseOptions& options)
{
	std::string utf8 = Utf16ToUtf8(bytes, start, bigEndian, options);
	const std::string declared = DeclaredEncoding(utf8);
	if (!declared.empty() && !IsUtf16Name(Lower(declared)))
		Fail(options, "the document is UTF-16 but its XML declaration says " + declared);
	return utf8;
}

}	// namespace

std::string DecodeXmlBytes(std::string_view bytes, const ParseOptions& options)
{
	const auto at = [&](size_t i) -> unsigned char { return i < bytes.size() ? static_cast<unsigned char>(bytes[i]) : 0; };
	if (bytes.size() >= 4 && ((at(0) == 0 && at(1) == 0 && at(2) == 0xFE && at(3) == 0xFF) ||
							  (at(0) == 0xFF && at(1) == 0xFE && at(2) == 0 && at(3) == 0)))
		Fail(options, "UTF-32 is not supported");
	if (at(0) == 0xEF && at(1) == 0xBB && at(2) == 0xBF)
	{
		const std::string_view text = bytes.substr(3);
		const std::string declared = DeclaredEncoding(text);
		if (!declared.empty() && !IsUtf8Name(Lower(declared)))
			Fail(options, "the byte-order mark says UTF-8 but the XML declaration says " + declared);
		return std::string(text);
	}
	if (bytes.size() >= 2 && at(0) == 0xFF && at(1) == 0xFE)
		return FromUtf16(bytes, 2, false, options);
	if (bytes.size() >= 2 && at(0) == 0xFE && at(1) == 0xFF)
		return FromUtf16(bytes, 2, true, options);
	if (bytes.size() >= 4 && at(0) == 0x3C && at(1) == 0 && at(2) == 0x3F && at(3) == 0)
		return FromUtf16(bytes, 0, false, options);
	if (bytes.size() >= 4 && at(0) == 0 && at(1) == 0x3C && at(2) == 0 && at(3) == 0x3F)
		return FromUtf16(bytes, 0, true, options);

	const std::string declared = DeclaredEncoding(bytes);
	const std::string name = Lower(declared);
	if (declared.empty() || IsUtf8Name(name))
		return std::string(bytes);
	if (IsUtf16Name(name))
		Fail(options, "the XML declaration says " + declared + " but the bytes are not UTF-16");
	if (IsAsciiName(name))
	{
		uint32_t line = 1;
		uint32_t column = 1;
		for (const char c : bytes)
		{
			if (static_cast<unsigned char>(c) >= 0x80)
				Fail(options, "a byte here is not US-ASCII", line, column);
			if (c == '\n')
			{
				++line;
				column = 1;
			}
			else
			{
				++column;
			}
		}
		return std::string(bytes);
	}
	if (IsLatin1Name(name))
	{
		std::string out;
		out.reserve(bytes.size());
		for (const char c : bytes)
			utf8::Append(out, static_cast<unsigned char>(c));
		return out;
	}
	if (options.decoder)
	{
		std::string out;
		if (options.decoder(declared, bytes, out))
			return out;
		Fail(options, "the document is not valid " + declared + ", or that encoding is not known");
	}
	Fail(options, "the encoding " + declared + " is not supported");
}

void ParseXmlBytes(std::string_view bytes, const ParseOptions& options, NamePool& pool, Receiver& out, DtdInfo* dtdOut)
{
	const std::string utf8 = DecodeXmlBytes(bytes, options);
	ParseXml(utf8, options, pool, out, dtdOut);
}

}	// namespace kx
