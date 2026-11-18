#include "Test.h"
#include "RecordingReceiver.h"

#include "core/Error.h"
#include "host/WinDecoder.h"
#include "xml/XmlParser.h"

#include <string>

namespace
{

std::string Events(const std::string& bytes, bool withHost = false)
{
	kx::ParseOptions options;
	if (withHost)
		options.decoder = kx::host::WindowsDecodeHook();
	kx::NamePool pool;
	kxtest::RecordingReceiver r(pool);
	kx::ParseXmlBytes(bytes, options, pool, r);
	return r.Joined();
}

std::string Code(const std::string& bytes, bool withHost = false)
{
	try
	{
		Events(bytes, withHost);
	}
	catch (const kx::XmlError& e)
	{
		return e.code;
	}
	return "accepted";
}

// ASCII text as UTF-16 code units, little- or big-endian.
std::string Utf16(const std::string& ascii, bool bigEndian)
{
	std::string out;
	for (const char c : ascii)
	{
		if (bigEndian)
		{
			out += '\0';
			out += c;
		}
		else
		{
			out += c;
			out += '\0';
		}
	}
	return out;
}

const std::string kNihon = "\xE6\x97\xA5\xE6\x9C\xAC";  // U+65E5 U+672C in UTF-8

}	// namespace

KX_TEST(decode_utf8_bom)
{
	KX_CHECK_EQ(Events("\xEF\xBB\xBF<a/>"), std::string("startdoc|<a|>|</|enddoc"));
}

KX_TEST(decode_utf16le_bom_japanese)
{
	std::string bytes = "\xFF\xFE";
	bytes += Utf16("<a>", false);
	bytes += std::string("\xE5\x65\x2C\x67", 4);  // U+65E5 U+672C, little-endian
	bytes += Utf16("</a>", false);
	KX_CHECK_EQ(Events(bytes), "startdoc|<a|>|t:" + kNihon + "|</|enddoc");
}

KX_TEST(decode_utf16be_no_bom_with_decl)
{
	const std::string bytes = Utf16("<?xml version='1.0' encoding='UTF-16'?><a>x</a>", true);
	KX_CHECK_EQ(Events(bytes), std::string("startdoc|<a|>|t:x|</|enddoc"));
}

KX_TEST(decode_utf16_surrogate_pair)
{
	std::string bytes = "\xFE\xFF";
	bytes += Utf16("<a>", true);
	bytes += std::string("\xD8\x3D\xDE\x00", 4);  // U+1F600
	bytes += Utf16("</a>", true);
	KX_CHECK_EQ(Events(bytes), std::string("startdoc|<a|>|t:\xF0\x9F\x98\x80|</|enddoc"));
	std::string lone = "\xFE\xFF";
	lone += Utf16("<a>", true);
	lone += std::string("\xD8\x3D", 2);	 // a high surrogate with nothing after it
	lone += Utf16("</a>", true);
	KX_CHECK_EQ(Code(lone), std::string("XML-ENC"));
}

KX_TEST(decode_latin1_declared)
{
	KX_CHECK_EQ(Events("<?xml version=\"1.0\" encoding=\"ISO-8859-1\"?><a>\xE9</a>"), std::string("startdoc|<a|>|t:\xC3\xA9|</|enddoc"));
}

KX_TEST(decode_shift_jis_via_host)
{
	const std::string bytes = "<?xml version=\"1.0\" encoding=\"Shift_JIS\"?><a>\x93\xFA\x96\x7B</a>";
	KX_CHECK_EQ(Events(bytes, true), "startdoc|<a|>|t:" + kNihon + "|</|enddoc");
	KX_CHECK_EQ(Code(bytes, false), std::string("XML-ENC"));  // with no host decoder it is refused, not misread
}

KX_TEST(decode_euc_jp_via_host)
{
	const std::string bytes = "<?xml version=\"1.0\" encoding=\"EUC-JP\"?><a>\xC6\xFC\xCB\xDC</a>";
	KX_CHECK_EQ(Events(bytes, true), "startdoc|<a|>|t:" + kNihon + "|</|enddoc");
}

KX_TEST(decode_unknown_encoding_errors)
{
	KX_CHECK_EQ(Code("<?xml version=\"1.0\" encoding=\"x-unknown\"?><a/>"), std::string("XML-ENC"));
	KX_CHECK_EQ(Code("<?xml version=\"1.0\" encoding=\"x-unknown\"?><a/>", true), std::string("XML-ENC"));
}

KX_TEST(decode_declared_utf8_but_bytes_are_bad)
{
	KX_CHECK_EQ(Code("<?xml version=\"1.0\" encoding=\"UTF-8\"?><a>\xE9</a>"), std::string("XML-ENC"));
	KX_CHECK_EQ(Code("<?xml version=\"1.0\" encoding=\"US-ASCII\"?><a>\xE9</a>"), std::string("XML-ENC"));
}

KX_TEST(decode_bom_and_declaration_must_agree)
{
	KX_CHECK_EQ(Code("\xEF\xBB\xBF<?xml version='1.0' encoding='ISO-8859-1'?><a/>"), std::string("XML-ENC"));
	std::string bytes = "\xFF\xFE";
	bytes += Utf16("<?xml version='1.0' encoding='UTF-8'?><a/>", false);
	KX_CHECK_EQ(Code(bytes), std::string("XML-ENC"));
}
