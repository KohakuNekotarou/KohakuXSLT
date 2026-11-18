#include "Test.h"

#include "core/XmlChars.h"

KX_TEST(xmlchars_name_rules)
{
	using namespace kx::xmlchars;
	KX_CHECK(!IsNCName("a:b"));
	KX_CHECK(IsName("a:b"));
	KX_CHECK(IsNCName("\xE6\x97\xA5\xE6\x9C\xAC"));	// U+65E5 U+672C
	KX_CHECK(IsNCName("_x-1.y"));
	KX_CHECK(!IsNCName("1x"));
	KX_CHECK(!IsNCName(""));
	KX_CHECK(!IsNameStartChar(U'-'));
	KX_CHECK(IsNameChar(U'-'));
	KX_CHECK(IsNameChar(0xB7));
	KX_CHECK(!IsNameStartChar(0xB7));
	KX_CHECK(!IsNameStartChar(0xD7));
	KX_CHECK(IsNameStartChar(0x10000));
}

KX_TEST(xmlchars_char_and_whitespace)
{
	using namespace kx::xmlchars;
	KX_CHECK(!IsChar(0xFFFE));
	KX_CHECK(!IsChar(0x1));
	KX_CHECK(!IsChar(0xD800));
	KX_CHECK(IsChar(0x9));
	KX_CHECK(IsChar(0x10FFFF));
	KX_CHECK(IsWhitespace(0xD));
	KX_CHECK(!IsWhitespace(0xA0));
}
