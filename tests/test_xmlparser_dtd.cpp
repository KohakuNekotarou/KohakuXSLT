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

// "<code>: <message>" of the error, or "accepted".
std::string Rejection(const std::string& xml)
{
	kx::NamePool pool;
	kxtest::RecordingReceiver r(pool);
	try
	{
		kx::ParseXml(xml, kx::ParseOptions(), pool, r);
	}
	catch (const kx::XmlError& e)
	{
		return e.code + ": " + e.what();
	}
	return "accepted";
}

bool StartsWith(const std::string& s, const std::string& prefix)
{
	return s.compare(0, prefix.size(), prefix) == 0;
}

}	// namespace

KX_TEST(dtd_internal_entity_with_markup)
{
	KX_CHECK_EQ(Events("<!DOCTYPE a [<!ENTITY e \"<b>x</b>\">]><a>&e;</a>"),
				std::string("startdoc|<a|>|<b|>|t:x|</|</|enddoc"));
}

KX_TEST(dtd_default_attribute_added)
{
	KX_CHECK_EQ(Events("<!DOCTYPE a [<!ATTLIST a x CDATA \"1\" y CDATA #IMPLIED z CDATA #FIXED 'f'>]><a/>"),
				std::string("startdoc|<a|@x=1|@z=f|>|</|enddoc"));
	KX_CHECK_EQ(Events("<!DOCTYPE a [<!ATTLIST a x CDATA \"1\">]><a x=\"2\"/>"), std::string("startdoc|<a|@x=2|>|</|enddoc"));
}

KX_TEST(dtd_first_attribute_declaration_binds)
{
	KX_CHECK_EQ(Events("<!DOCTYPE a [<!ATTLIST a x CDATA \"1\"><!ATTLIST a x CDATA \"2\">]><a/>"),
				std::string("startdoc|<a|@x=1|>|</|enddoc"));
}

KX_TEST(dtd_id_attribute_flagged)
{
	KX_CHECK_EQ(Events("<!DOCTYPE a [<!ATTLIST a i ID #IMPLIED r IDREFS #IMPLIED>]><a i=\" k1 \" r=\"k1  k2\"/>"),
				std::string("startdoc|<a|@i=k1#id|@r=k1 k2#idrefs|>|</|enddoc"));
}

KX_TEST(dtd_xml_id_is_always_an_id)
{
	KX_CHECK_EQ(Events("<a xml:id=\" k \"/>"), std::string("startdoc|<a|@{http://www.w3.org/XML/1998/namespace}xml:id=k#id|>|</|enddoc"));
}

KX_TEST(dtd_nmtokens_value_normalized)
{
	KX_CHECK_EQ(Events("<!DOCTYPE a [<!ATTLIST a t NMTOKENS #IMPLIED e (p|q) 'p'>]><a t=\" a  b \"/>"),
				std::string("startdoc|<a|@t=a b|@e=p|>|</|enddoc"));
}

KX_TEST(dtd_entity_in_attribute_is_normalized)
{
	// The character reference in the entity value is expanded when the entity is declared, so the
	// attribute sees a literal TAB and normalizes it to a space (XML 1.0 section 3.3.3).
	KX_CHECK_EQ(Events("<!DOCTYPE a [<!ENTITY e \"v&#x9;w\">]><a x=\"&e;\"/>"), std::string("startdoc|<a|@x=v w|>|</|enddoc"));
	// A reference that survives into the replacement text keeps its TAB.
	KX_CHECK_EQ(Events("<!DOCTYPE a [<!ENTITY e \"v&#38;#x9;w\">]><a x=\"&e;\"/>"), std::string("startdoc|<a|@x=v\tw|>|</|enddoc"));
	KX_CHECK(StartsWith(Rejection("<!DOCTYPE a [<!ENTITY e \"&#60;\">]><a x=\"&e;\"/>"), "XML-WF"));
}

KX_TEST(dtd_parameter_entity_between_declarations)
{
	KX_CHECK_EQ(Events("<!DOCTYPE a [<!ENTITY % p \"<!ENTITY e 'x'>\"> %p;]><a>&e;</a>"), std::string("startdoc|<a|>|t:x|</|enddoc"));
}

KX_TEST(dtd_comments_and_pis_in_the_subset_are_not_reported)
{
	KX_CHECK_EQ(Events("<!DOCTYPE a [<!-- c --><?p x?><!ELEMENT a (#PCDATA)><!NOTATION n SYSTEM 'n'>]><a/>"),
				std::string("startdoc|<a|>|</|enddoc"));
	KX_CHECK_EQ(Events("<!DOCTYPE a><a/>"), std::string("startdoc|<a|>|</|enddoc"));
}

KX_TEST(dtd_info_reports_the_external_subset_and_unparsed_entities)
{
	kx::NamePool pool;
	kxtest::RecordingReceiver r(pool);
	kx::DtdInfo dtd;
	kx::ParseXml("<!DOCTYPE a PUBLIC \"-//X//EN\" \"a.dtd\" [<!NOTATION gif SYSTEM 'gif'><!ENTITY pic SYSTEM 'p.gif' NDATA gif>]><a/>",
				 kx::ParseOptions(), pool, r, &dtd);
	KX_CHECK(dtd.hasDoctype);
	KX_CHECK(dtd.hasExternalSubset);
	KX_CHECK_EQ(dtd.rootName, std::string("a"));
	KX_CHECK_EQ(dtd.publicId, std::string("-//X//EN"));
	KX_CHECK_EQ(dtd.systemId, std::string("a.dtd"));
	KX_CHECK_EQ(dtd.unparsedEntities.size(), size_t(1));
	if (dtd.unparsedEntities.size() == 1)
	{
		KX_CHECK_EQ(dtd.unparsedEntities[0].name, std::string("pic"));
		KX_CHECK_EQ(dtd.unparsedEntities[0].systemId, std::string("p.gif"));
		KX_CHECK_EQ(dtd.unparsedEntities[0].notation, std::string("gif"));
	}
}

KX_TEST(dtd_undeclared_entity_with_external_subset_mentions_it)
{
	const std::string r = Rejection("<!DOCTYPE a SYSTEM \"a.dtd\"><a>&e;</a>");
	KX_CHECK(StartsWith(r, "XML-WF"));
	KX_CHECK(r.find("external") != std::string::npos);
}

KX_TEST(dtd_billion_laughs_hits_limit)
{
	std::string doc = "<!DOCTYPE a [<!ENTITY l0 \"lol\">";
	for (int i = 1; i <= 9; ++i)
	{
		doc += "<!ENTITY l" + std::to_string(i) + " \"";
		for (int k = 0; k < 10; ++k)
			doc += "&l" + std::to_string(i - 1) + ";";
		doc += "\">";
	}
	doc += "]><a>&l9;</a>";
	KX_CHECK(StartsWith(Rejection(doc), "XML-LIMIT"));
	// The same expansion in an attribute value.
	std::string attr = doc.substr(0, doc.size() - std::string("<a>&l9;</a>").size()) + "<a x=\"&l9;\"/>";
	KX_CHECK(StartsWith(Rejection(attr), "XML-LIMIT"));
}

KX_TEST(dtd_recursive_entity_rejected)
{
	KX_CHECK(StartsWith(Rejection("<!DOCTYPE a [<!ENTITY a1 \"&a2;\"><!ENTITY a2 \"&a1;\">]><a>&a1;</a>"), "XML-WF"));
	KX_CHECK(StartsWith(Rejection("<!DOCTYPE a [<!ENTITY a1 \"&a1;\">]><a x='&a1;'/>"), "XML-WF"));
}

KX_TEST(dtd_unbalanced_entity_rejected)
{
	KX_CHECK(StartsWith(Rejection("<!DOCTYPE a [<!ENTITY e \"<b>\">]><a>&e;</b></a>"), "XML-WF"));
	KX_CHECK(StartsWith(Rejection("<!DOCTYPE a [<!ENTITY e \"</a>\">]><a>&e;</a>"), "XML-WF"));
}

KX_TEST(dtd_parameter_entity_inside_a_declaration_rejected)
{
	// WFC "PEs in Internal Subset": not inside a markup declaration in the internal subset.
	KX_CHECK(StartsWith(Rejection("<!DOCTYPE a [<!ENTITY % p \"x\"><!ENTITY e \"%p;\">]><a/>"), "XML-WF"));
}
