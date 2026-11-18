#include "Test.h"

#include "core/XmlChars.h"

KX_TEST(xmlchars11_char_and_restricted)
{
	using namespace kx::xmlchars;
	KX_CHECK(IsChar11(0x1));
	KX_CHECK(!IsChar11(0x0));
	KX_CHECK(IsChar11(0x85));
	KX_CHECK(!IsChar11(0xFFFE));
	KX_CHECK(IsRestrictedChar11(0x1));
	KX_CHECK(!IsRestrictedChar11(0x9));
	KX_CHECK(!IsRestrictedChar11(0xA));
	KX_CHECK(IsRestrictedChar11(0xB));
	KX_CHECK(!IsRestrictedChar11(0xD));
	KX_CHECK(IsRestrictedChar11(0x7F));
	KX_CHECK(!IsRestrictedChar11(0x85));
	KX_CHECK(IsRestrictedChar11(0x9F));
	KX_CHECK(!IsRestrictedChar11(0xA0));
}
