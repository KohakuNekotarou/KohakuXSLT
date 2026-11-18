// The character classes of XML 1.0 (Fifth Edition) and Namespaces in XML 1.0.
#pragma once

#include <string_view>

namespace kx::xmlchars
{

// Char: #x9 | #xA | #xD | [#x20-#xD7FF] | [#xE000-#xFFFD] | [#x10000-#x10FFFF]
bool IsChar(char32_t c);

// S: #x20 | #x9 | #xD | #xA
bool IsWhitespace(char32_t c);

// XML 1.1: Char ([#x1-#xD7FF] | [#xE000-#xFFFD] | [#x10000-#x10FFFF]) and RestrictedChar
// ([#x1-#x8] | [#xB-#xC] | [#xE-#x1F] | [#x7F-#x84] | [#x86-#x9F]) - a RestrictedChar may only be written as a reference.
bool IsChar11(char32_t c);
bool IsRestrictedChar11(char32_t c);

// NameStartChar and NameChar (XML 1.0 Fifth Edition, productions [4] and [4a]).
bool IsNameStartChar(char32_t c);
bool IsNameChar(char32_t c);

// Name (production [5]) and NCName (a Name with no ':'), over UTF-8 text.
bool IsName(std::string_view utf8);
bool IsNCName(std::string_view utf8);

}	// namespace kx::xmlchars
