// UTF-8, the library's one internal encoding. XPath counts characters as code points, so the
// helpers here work in code points, never in bytes.
#pragma once

#include <cstddef>
#include <string>
#include <string_view>

namespace kx::utf8
{

// Decodes the code point that starts at byte offset pos and moves pos past it. Returns false and
// leaves pos as it was for a malformed sequence: a stray continuation byte, a truncated sequence,
// an overlong form, a surrogate, or a value above U+10FFFF.
bool Decode(std::string_view s, size_t& pos, char32_t& cp);

// Appends cp as UTF-8. cp must be a Unicode scalar value (not a surrogate, at most U+10FFFF).
void Append(std::string& out, char32_t cp);

// The number of code points in s, which must be valid UTF-8.
size_t CountCodepoints(std::string_view s);

// true when the whole of s is well-formed UTF-8.
bool IsValid(std::string_view s);

}	// namespace kx::utf8
