#include "Test.h"

#include "core/Utf8.h"

#include <string>

KX_TEST(utf8_roundtrips_all_planes)
{
	int mismatches = 0;
	for (char32_t cp = 0; cp <= 0x10FFFF; ++cp)
	{
		if (cp >= 0xD800 && cp <= 0xDFFF)
			continue;
		std::string s;
		kx::utf8::Append(s, cp);
		size_t pos = 0;
		char32_t back = 0;
		if (!kx::utf8::Decode(s, pos, back) || back != cp || pos != s.size())
			++mismatches;
	}
	KX_CHECK_EQ(mismatches, 0);
}

KX_TEST(utf8_rejects_overlong_and_surrogates)
{
	const char* bad[] = {"\xC0\xAF", "\xE0\x80\xAF", "\xED\xA0\x80", "\xF4\x90\x80\x80", "\x80", "\xE6\x97", "\xFF"};
	for (const char* b : bad)
	{
		size_t pos = 0;
		char32_t cp = 0;
		KX_CHECK(!kx::utf8::Decode(b, pos, cp));
		KX_CHECK_EQ(pos, size_t(0));
		KX_CHECK(!kx::utf8::IsValid(b));
	}
}

KX_TEST(utf8_counts_codepoints)
{
	// "a", U+65E5 (3 bytes), U+1F600 (4 bytes)
	KX_CHECK_EQ(kx::utf8::CountCodepoints("a\xE6\x97\xA5\xF0\x9F\x98\x80"), size_t(3));
	KX_CHECK_EQ(kx::utf8::CountCodepoints(""), size_t(0));
	KX_CHECK(kx::utf8::IsValid("a\xE6\x97\xA5\xF0\x9F\x98\x80"));
}
