#include "Test.h"
#include "RecordingReceiver.h"

#include "core/Error.h"
#include "xml/XmlParser.h"

#include <string>

namespace
{

std::string Events(const std::string& xml)
{
	kx::NamePool pool;
	kxtest::RecordingReceiver r(pool);
	kx::ParseXml(xml, kx::ParseOptions(), pool, r);
	return r.Joined();
}

std::string Code(const std::string& xml)
{
	try
	{
		Events(xml);
	}
	catch (const kx::XmlError& e)
	{
		return e.code;
	}
	return "accepted";
}

const std::string k11 = "<?xml version='1.1'?>";

}	// namespace

KX_TEST(xml11_char_reference_to_control)
{
	KX_CHECK_EQ(Events(k11 + "<a>&#x1;&#x1F;</a>"), std::string("startdoc|<a|>|t:\x01\x1F|</|enddoc"));
	KX_CHECK_EQ(Events(k11 + "<a x='&#x7;'/>"), std::string("startdoc|<a|@x=\x07|>|</|enddoc"));
}

KX_TEST(xml10_still_rejects_control_reference)
{
	KX_CHECK_EQ(Code("<?xml version='1.0'?><a>&#x1;</a>"), std::string("XML-WF"));
	KX_CHECK_EQ(Code("<a>&#x1;</a>"), std::string("XML-WF"));
}

KX_TEST(xml11_raw_restricted_char_rejected)
{
	KX_CHECK_EQ(Code(k11 + "<a>\xC2\x80</a>"), std::string("XML-WF"));	 // U+0080
	KX_CHECK_EQ(Code(k11 + "<a>\x7F</a>"), std::string("XML-WF"));		 // U+007F
	KX_CHECK_EQ(Code("<a>\xC2\x80\x7F</a>"), std::string("accepted"));	 // allowed in 1.0
	KX_CHECK_EQ(Events(k11 + "<a>&#x80;</a>"), std::string("startdoc|<a|>|t:\xC2\x80|</|enddoc"));	// by reference it is fine
}

KX_TEST(xml11_nel_and_lsep_are_line_ends)
{
	KX_CHECK_EQ(Events(k11 + "<a>x\xC2\x85y\xE2\x80\xA8z\r\xC2\x85w</a>"), std::string("startdoc|<a|>|t:x\ny\nz\nw|</|enddoc"));
	KX_CHECK_EQ(Events(k11 + "<a k='x\xC2\x85y'/>"), std::string("startdoc|<a|@k=x y|>|</|enddoc"));
	// In 1.0 they are ordinary characters.
	KX_CHECK_EQ(Events("<a>x\xC2\x85y</a>"), std::string("startdoc|<a|>|t:x\xC2\x85y|</|enddoc"));
}

KX_TEST(xml11_prefix_undeclaration)
{
	KX_CHECK_EQ(Code(k11 + "<a xmlns:p='u'><b xmlns:p=''><p:c/></b></a>"), std::string("XML-NS"));
	KX_CHECK_EQ(Events(k11 + "<a xmlns:p='u'><b xmlns:p=''/><p:c/></a>"),
				std::string("startdoc|<a xmlns:p=u|>|<b xmlns:p=|>|</|<{u}p:c|>|</|</|enddoc"));
	KX_CHECK_EQ(Code("<a xmlns:p='u'><b xmlns:p=''/></a>"), std::string("XML-NS"));	// still an error in 1.0
}
