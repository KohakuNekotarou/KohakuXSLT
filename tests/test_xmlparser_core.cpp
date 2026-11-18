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

// Parses xml, expecting it to be rejected; gives "code line:column" of the error, or "accepted".
std::string ErrorAt(const std::string& xml)
{
	kx::NamePool pool;
	kxtest::RecordingReceiver r(pool);
	try
	{
		kx::ParseXml(xml, kx::ParseOptions(), pool, r);
	}
	catch (const kx::XmlError& e)
	{
		return e.code + " " + std::to_string(e.line) + ":" + std::to_string(e.column);
	}
	return "accepted";
}

}	// namespace

KX_TEST(parse_records_events_in_order)
{
	KX_CHECK_EQ(Events("<a x=\"1\"><!--c--><?p d?>t<![CDATA[<z>]]>&amp;&#x65E5;</a>"),
				std::string("startdoc|<a|@x=1|>|c:c|pi:p d|t:t|t:<z>|t:&\xE6\x97\xA5|</|enddoc"));
}

KX_TEST(parse_prolog_and_epilog_misc)
{
	KX_CHECK_EQ(Events("<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n<!--c-->\n<a/>\n<?p?>\n"),
				std::string("startdoc|c:c|<a|>|</|pi:p |enddoc"));
}

KX_TEST(parse_qualified_names_resolve)
{
	KX_CHECK_EQ(Events("<p:a xmlns:p='u' xmlns:q='v' q:x='1'/>"), std::string("startdoc|<{u}p:a xmlns:p=u xmlns:q=v|@{v}q:x=1|>|</|enddoc"));
}

KX_TEST(parse_normalizes_newlines)
{
	KX_CHECK_EQ(Events("<a>x\r\ny\rz</a>"), std::string("startdoc|<a|>|t:x\ny\nz|</|enddoc"));
}

KX_TEST(parse_attribute_value_normalization)
{
	KX_CHECK_EQ(Events("<a x=\"a&#x9;b\nc\" y='p\r\nq' z=\"&lt;&#60;\"/>"),
				std::string("startdoc|<a|@x=a\tb c|@y=p q|@z=<<|>|</|enddoc"));
}

KX_TEST(parse_rejects_wf_errors)
{
	KX_CHECK_EQ(ErrorAt("<a>"), std::string("XML-WF 1:4"));							 // not closed
	KX_CHECK_EQ(ErrorAt("<a/><b/>"), std::string("XML-WF 1:5"));						 // a second root
	KX_CHECK_EQ(ErrorAt("<a b=\"<\"/>"), std::string("XML-WF 1:7"));				 // '<' in an attribute value
	KX_CHECK_EQ(ErrorAt("<a>]]></a>"), std::string("XML-WF 1:4"));					 // ']]>' in content
	KX_CHECK_EQ(ErrorAt("<a><!-- x -- y --></a>"), std::string("XML-WF 1:11"));	 // '--' in a comment
	KX_CHECK_EQ(ErrorAt("<a x=\"1\" x=\"2\"/>"), std::string("XML-WF 1:10"));		 // the same attribute twice
	KX_CHECK_EQ(ErrorAt("<a/><?xml version='1.0'?>"), std::string("XML-WF 1:5"));	 // XML declaration not at the start
	KX_CHECK_EQ(ErrorAt("<a></b>"), std::string("XML-WF 1:4"));						 // end tag of another element
	KX_CHECK_EQ(ErrorAt("<a>&nope;</a>"), std::string("XML-WF 1:4"));				 // undeclared entity
	KX_CHECK_EQ(ErrorAt("<a>\x01</a>"), std::string("XML-WF 1:4"));					 // not a Char
	KX_CHECK_EQ(ErrorAt("<a>\n  <b>\n</a>"), std::string("XML-WF 3:1"));			 // </a> while <b> is open
	KX_CHECK_EQ(ErrorAt("<a><?xml x?></a>"), std::string("XML-WF 1:4"));			 // PI target 'xml'
	KX_CHECK_EQ(ErrorAt("<?xml encoding='UTF-8'?><a/>"), std::string("XML-WF 1:7"));	 // no version
	KX_CHECK_EQ(ErrorAt(""), std::string("XML-WF 1:1"));								 // no root element
	KX_CHECK_EQ(ErrorAt("<a>\xE6\x97</a>"), std::string("XML-ENC 1:4"));			 // a broken UTF-8 sequence
	KX_CHECK_EQ(ErrorAt("<a>&#xD800;</a>"), std::string("XML-WF 1:4"));			 // a reference to a surrogate
}

KX_TEST(parse_truncated_inputs_never_crash)
{
	const std::string doc =
		"<?xml version=\"1.0\"?><!--c--><r a=\"1\" b='&amp;'><x>t&#x65E5;\xE6\x9C\xAC</x><![CDATA[q]]><?p d?><y/></r>";
	int notRejected = 0;
	for (size_t n = 0; n < doc.size(); ++n)
	{
		kx::NamePool pool;
		kxtest::RecordingReceiver r(pool);
		bool rejected = false;
		try
		{
			kx::ParseXml(doc.substr(0, n), kx::ParseOptions(), pool, r);
		}
		catch (const kx::XmlError&)
		{
			rejected = true;
		}
		if (!rejected)
			++notRejected;
	}
	KX_CHECK_EQ(notRejected, 0);
	KX_CHECK_EQ(Events(doc).size() > 0, true);	// the whole document parses
}

KX_TEST(parse_100k_deep_nesting)
{
	const size_t depth = 100000;
	std::string doc;
	doc.reserve(depth * 7);
	for (size_t i = 0; i < depth; ++i)
		doc += "<a>";
	for (size_t i = 0; i < depth; ++i)
		doc += "</a>";
	kx::NamePool pool;
	kxtest::CountingReceiver r;
	kx::ParseXml(doc, kx::ParseOptions(), pool, r);
	KX_CHECK_EQ(r.starts + r.ends + r.documents, size_t(2 * depth + 2));
}
