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

KX_TEST(ns_default_and_prefixed)
{
	KX_CHECK_EQ(Events("<a xmlns=\"u1\" xmlns:p=\"u2\"><p:b c=\"1\" p:d=\"2\"/></a>"),
				std::string("startdoc|<{u1}a xmlns=u1 xmlns:p=u2|>|<{u2}p:b|@c=1|@{u2}p:d=2|>|</|</|enddoc"));
}

KX_TEST(ns_default_undeclaration)
{
	KX_CHECK_EQ(Events("<a xmlns=\"u\"><b xmlns=\"\"/></a>"), std::string("startdoc|<{u}a xmlns=u|>|<b xmlns=|>|</|</|enddoc"));
}

KX_TEST(ns_undeclared_prefix_errors)
{
	KX_CHECK_EQ(ErrorAt("<p:a/>"), std::string("XML-NS 1:2"));
	KX_CHECK_EQ(ErrorAt("<a q:x=\"1\"/>"), std::string("XML-NS 1:4"));
}

KX_TEST(ns_scope_ends_with_its_element)
{
	KX_CHECK_EQ(ErrorAt("<r><a xmlns:p=\"u\"/><p:b/></r>"), std::string("XML-NS 1:21"));
}

KX_TEST(ns_duplicate_expanded_attribute_errors)
{
	KX_CHECK_EQ(ErrorAt("<a xmlns:p=\"u\" xmlns:q=\"u\" p:x=\"1\" q:x=\"2\"/>"), std::string("XML-NS 1:36"));
}

KX_TEST(ns_xml_prefix_is_predeclared)
{
	KX_CHECK_EQ(Events("<a xml:lang=\"en\"/>"), std::string("startdoc|<a|@{http://www.w3.org/XML/1998/namespace}xml:lang=en|>|</|enddoc"));
	KX_CHECK_EQ(Events("<a xmlns:xml=\"http://www.w3.org/XML/1998/namespace\"/>"), std::string("startdoc|<a|>|</|enddoc"));
}

KX_TEST(ns_bad_declarations_and_names)
{
	KX_CHECK_EQ(ErrorAt("<a xmlns:p=\"\"/>"), std::string("XML-NS 1:4"));
	KX_CHECK_EQ(ErrorAt("<a xmlns:xml=\"x\"/>"), std::string("XML-NS 1:4"));
	KX_CHECK_EQ(ErrorAt("<a xmlns:xmlns=\"x\"/>"), std::string("XML-NS 1:4"));
	KX_CHECK_EQ(ErrorAt("<a xmlns:p=\"http://www.w3.org/2000/xmlns/\"/>"), std::string("XML-NS 1:4"));
	KX_CHECK_EQ(ErrorAt("<a xmlns=\"http://www.w3.org/XML/1998/namespace\"/>"), std::string("XML-NS 1:4"));
	KX_CHECK_EQ(ErrorAt("<a:b:c xmlns:a=\"u\"/>"), std::string("XML-NS 1:2"));
	KX_CHECK_EQ(ErrorAt("<a :x=\"1\"/>"), std::string("XML-NS 1:4"));
}

KX_TEST(ns_default_does_not_apply_to_attributes)
{
	KX_CHECK_EQ(Events("<a xmlns=\"u\" x=\"1\"/>"), std::string("startdoc|<{u}a xmlns=u|@x=1|>|</|enddoc"));
}
