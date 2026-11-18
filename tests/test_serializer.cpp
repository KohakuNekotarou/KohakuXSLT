#include "Test.h"

#include "serialize/XmlSerializer.h"
#include "tree/Document.h"
#include "tree/TreeBuilder.h"

#include <memory>
#include <string>

namespace
{

std::string Serialized(const std::string& xml, bool omitDeclaration = true)
{
	kx::NamePool pool;
	auto doc = kx::ParseDocument(xml, kx::ParseOptions(), pool);
	kx::SerializeOptions options;
	options.omitXmlDeclaration = omitDeclaration;
	std::string out;
	kx::SerializeNode(doc->Root(), pool, options, out);
	return out;
}

}	// namespace

KX_TEST(serialize_escapes_text_and_attributes)
{
	KX_CHECK_EQ(Serialized("<a x=\"&lt;&amp;&quot;&#x9;&#xA;&#xD;'>\">&lt;&amp;&gt;\"'</a>"),
				std::string("<a x=\"&lt;&amp;&quot;&#x9;&#xA;&#xD;'>\">&lt;&amp;&gt;\"'</a>"));
	KX_CHECK_EQ(Serialized("<a>x&#xD;y</a>"), std::string("<a>x&#xD;y</a>"));
}

KX_TEST(serialize_roundtrip_sample)
{
	KX_CHECK_EQ(Serialized("<?xml version=\"1.0\"?><!--c--><r xmlns=\"u\" xmlns:p=\"v\"><p:a k=\"1\">t</p:a><b/><?pi d?><?e?></r>", false),
				std::string("<?xml version=\"1.0\" encoding=\"UTF-8\"?><!--c--><r xmlns=\"u\" xmlns:p=\"v\"><p:a k=\"1\">t</p:a><b/><?pi d?><?e?></r>"));
}

KX_TEST(serialize_adds_missing_namespace_declaration)
{
	kx::NamePool pool;
	auto doc = kx::ParseDocument("<r xmlns:p=\"v\" xmlns=\"u\"><p:a q=\"1\" p:k=\"2\"><b/></p:a></r>", kx::ParseOptions(), pool);
	const kx::NodeRef a = doc->Node(doc->FirstChildOf(doc->DocumentElement().index));
	kx::SerializeOptions options;
	options.omitXmlDeclaration = true;
	std::string out;
	kx::SerializeNode(a, pool, options, out);
	KX_CHECK_EQ(out, std::string("<p:a xmlns=\"u\" xmlns:p=\"v\" q=\"1\" p:k=\"2\"><b/></p:a>"));
}

KX_TEST(serialize_undeclares_default_namespace_when_needed)
{
	KX_CHECK_EQ(Serialized("<a xmlns=\"u\"><b xmlns=\"\"/></a>"), std::string("<a xmlns=\"u\"><b xmlns=\"\"/></a>"));
}

KX_TEST(serialize_100k_deep)
{
	const size_t depth = 100000;
	std::string xml;
	for (size_t i = 0; i < depth; ++i)
		xml += "<a>";
	xml += "x";
	for (size_t i = 0; i < depth; ++i)
		xml += "</a>";
	KX_CHECK(Serialized(xml) == xml);
}
