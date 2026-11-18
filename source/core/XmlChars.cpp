#include "core/XmlChars.h"

#include "core/Utf8.h"

namespace kx::xmlchars
{

bool IsChar(char32_t c)
{
	return c == 0x9 || c == 0xA || c == 0xD || (c >= 0x20 && c <= 0xD7FF) || (c >= 0xE000 && c <= 0xFFFD) ||
		   (c >= 0x10000 && c <= 0x10FFFF);
}

bool IsWhitespace(char32_t c)
{
	return c == 0x20 || c == 0x9 || c == 0xD || c == 0xA;
}

bool IsChar11(char32_t c)
{
	return (c >= 0x1 && c <= 0xD7FF) || (c >= 0xE000 && c <= 0xFFFD) || (c >= 0x10000 && c <= 0x10FFFF);
}

bool IsRestrictedChar11(char32_t c)
{
	return (c >= 0x1 && c <= 0x8) || c == 0xB || c == 0xC || (c >= 0xE && c <= 0x1F) || (c >= 0x7F && c <= 0x84) ||
		   (c >= 0x86 && c <= 0x9F);
}

bool IsNameStartChar(char32_t c)
{
	if (c < 0x80)
		return c == ':' || c == '_' || (c >= 'A' && c <= 'Z') || (c >= 'a' && c <= 'z');
	return (c >= 0xC0 && c <= 0xD6) || (c >= 0xD8 && c <= 0xF6) || (c >= 0xF8 && c <= 0x2FF) ||
		   (c >= 0x370 && c <= 0x37D) || (c >= 0x37F && c <= 0x1FFF) || (c >= 0x200C && c <= 0x200D) ||
		   (c >= 0x2070 && c <= 0x218F) || (c >= 0x2C00 && c <= 0x2FEF) || (c >= 0x3001 && c <= 0xD7FF) ||
		   (c >= 0xF900 && c <= 0xFDCF) || (c >= 0xFDF0 && c <= 0xFFFD) || (c >= 0x10000 && c <= 0xEFFFF);
}

bool IsNameChar(char32_t c)
{
	if (IsNameStartChar(c))
		return true;
	return c == '-' || c == '.' || (c >= '0' && c <= '9') || c == 0xB7 || (c >= 0x300 && c <= 0x36F) ||
		   (c >= 0x203F && c <= 0x2040);
}

namespace
{

bool IsNameWithColons(std::string_view utf8, bool allowColon)
{
	if (utf8.empty())
		return false;
	size_t pos = 0;
	bool first = true;
	while (pos < utf8.size())
	{
		char32_t c = 0;
		if (!utf8::Decode(utf8, pos, c))
			return false;
		if (c == ':' && !allowColon)
			return false;
		if (first ? !IsNameStartChar(c) : !IsNameChar(c))
			return false;
		first = false;
	}
	return true;
}

}	// namespace

bool IsName(std::string_view utf8)
{
	return IsNameWithColons(utf8, true);
}

bool IsNCName(std::string_view utf8)
{
	return IsNameWithColons(utf8, false);
}

}	// namespace kx::xmlchars
