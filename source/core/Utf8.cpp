#include "core/Utf8.h"

namespace kx::utf8
{

namespace
{

bool InRange(unsigned char b, unsigned char lo, unsigned char hi)
{
	return b >= lo && b <= hi;
}

}	// namespace

bool Decode(std::string_view s, size_t& pos, char32_t& cp)
{
	if (pos >= s.size())
		return false;
	const unsigned char b0 = static_cast<unsigned char>(s[pos]);
	if (b0 < 0x80)
	{
		cp = b0;
		pos += 1;
		return true;
	}
	size_t length = 0;
	unsigned char lo = 0x80;	// the range of the second byte (Unicode Table 3-7)
	unsigned char hi = 0xBF;
	char32_t value = 0;
	if (InRange(b0, 0xC2, 0xDF))
	{
		length = 2;
		value = b0 & 0x1F;
	}
	else if (InRange(b0, 0xE0, 0xEF))
	{
		length = 3;
		value = b0 & 0x0F;
		if (b0 == 0xE0)
			lo = 0xA0;
		else if (b0 == 0xED)
			hi = 0x9F;
	}
	else if (InRange(b0, 0xF0, 0xF4))
	{
		length = 4;
		value = b0 & 0x07;
		if (b0 == 0xF0)
			lo = 0x90;
		else if (b0 == 0xF4)
			hi = 0x8F;
	}
	else
	{
		return false;
	}
	if (pos + length > s.size())
		return false;
	for (size_t i = 1; i < length; ++i)
	{
		const unsigned char b = static_cast<unsigned char>(s[pos + i]);
		if (i == 1 ? !InRange(b, lo, hi) : !InRange(b, 0x80, 0xBF))
			return false;
		value = (value << 6) | (b & 0x3F);
	}
	cp = value;
	pos += length;
	return true;
}

void Append(std::string& out, char32_t cp)
{
	if (cp < 0x80)
	{
		out += static_cast<char>(cp);
	}
	else if (cp < 0x800)
	{
		out += static_cast<char>(0xC0 | (cp >> 6));
		out += static_cast<char>(0x80 | (cp & 0x3F));
	}
	else if (cp < 0x10000)
	{
		out += static_cast<char>(0xE0 | (cp >> 12));
		out += static_cast<char>(0x80 | ((cp >> 6) & 0x3F));
		out += static_cast<char>(0x80 | (cp & 0x3F));
	}
	else
	{
		out += static_cast<char>(0xF0 | (cp >> 18));
		out += static_cast<char>(0x80 | ((cp >> 12) & 0x3F));
		out += static_cast<char>(0x80 | ((cp >> 6) & 0x3F));
		out += static_cast<char>(0x80 | (cp & 0x3F));
	}
}

size_t CountCodepoints(std::string_view s)
{
	size_t n = 0;
	for (const char c : s)
	{
		if ((static_cast<unsigned char>(c) & 0xC0) != 0x80)
			++n;
	}
	return n;
}

bool IsValid(std::string_view s)
{
	size_t pos = 0;
	char32_t cp = 0;
	while (pos < s.size())
	{
		if (!Decode(s, pos, cp))
			return false;
	}
	return true;
}

}	// namespace kx::utf8
