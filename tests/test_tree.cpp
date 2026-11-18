#include "Test.h"

#include "tree/Document.h"
#include "tree/TreeBuilder.h"
#include "xml/XmlParser.h"

#include <memory>
#include <string>

namespace
{

std::shared_ptr<kx::Document> Parse(kx::NamePool& pool, const std::string& xml)
{
	return kx::ParseDocument(xml, kx::ParseOptions(), pool);
}

kx::NodeRef Element(const std::shared_ptr<kx::Document>& doc)
{
	return doc->DocumentElement();
}

}	// namespace

KX_TEST(tree_string_value_of_element_concatenates_text)
{
	kx::NamePool pool;
	auto doc = Parse(pool, "<a>x<b>y</b>z<!--c--><?p q?></a>");
	KX_CHECK_EQ(Element(doc).StringValue(), std::string("xyz"));
	KX_CHECK_EQ(doc->Root().StringValue(), std::string("xyz"));
	KX_CHECK(doc->Root().Kind() == kx::NodeKind::Document);
	KX_CHECK(Element(doc).Kind() == kx::NodeKind::Element);
}

KX_TEST(tree_adjacent_text_merged)
{
	kx::NamePool pool;
	auto doc = Parse(pool, "<a>a&amp;b<![CDATA[c]]>d</a>");
	const kx::NodeRef a = Element(doc);
	const uint32_t first = doc->FirstChildOf(a.index);
	KX_CHECK(first != kx::Document::kNone);
	KX_CHECK(doc->KindOf(first) == kx::NodeKind::Text);
	KX_CHECK_EQ(std::string(doc->TextOf(first)), std::string("a&bcd"));
	KX_CHECK_EQ(doc->NextSiblingOf(first), kx::Document::kNone);
}

KX_TEST(tree_kinds_names_and_text)
{
	kx::NamePool pool;
	auto doc = Parse(pool, "<p:a xmlns:p='u'><!--c--><?t d?></p:a>");
	const kx::NodeRef a = Element(doc);
	KX_CHECK_EQ(std::string(pool.Uri(a.Name().fp)), std::string("u"));
	KX_CHECK_EQ(std::string(pool.Local(a.Name().fp)), std::string("a"));
	KX_CHECK_EQ(std::string(pool.Prefix(a.Name().prefix)), std::string("p"));
	const uint32_t comment = doc->FirstChildOf(a.index);
	KX_CHECK(doc->KindOf(comment) == kx::NodeKind::Comment);
	KX_CHECK_EQ(std::string(doc->TextOf(comment)), std::string("c"));
	const uint32_t pi = doc->NextSiblingOf(comment);
	KX_CHECK(doc->KindOf(pi) == kx::NodeKind::ProcessingInstruction);
	KX_CHECK_EQ(std::string(pool.Local(doc->NameOf(pi).fp)), std::string("t"));
	KX_CHECK_EQ(std::string(doc->TextOf(pi)), std::string("d"));
	KX_CHECK_EQ(doc->NamespaceCountOf(a.index), uint32_t(1));
}

KX_TEST(tree_attribute_parent_and_order)
{
	kx::NamePool pool;
	auto doc = Parse(pool, "<a x='1' y='2'><b/></a>");
	const kx::NodeRef a = Element(doc);
	KX_CHECK_EQ(doc->AttributeCountOf(a.index), uint32_t(2));
	const kx::NodeRef x = doc->AttributeNode(doc->FirstAttributeOf(a.index));
	const kx::NodeRef y = doc->AttributeNode(doc->FirstAttributeOf(a.index) + 1);
	KX_CHECK(x.Kind() == kx::NodeKind::Attribute);
	KX_CHECK_EQ(x.StringValue(), std::string("1"));
	KX_CHECK_EQ(std::string(pool.Local(y.Name().fp)), std::string("y"));
	KX_CHECK(x.Parent().has_value() && *x.Parent() == a);
	const kx::NodeRef b = doc->Node(doc->FirstChildOf(a.index));
	KX_CHECK(kx::CompareOrder(a, x) < 0);
	KX_CHECK(kx::CompareOrder(x, y) < 0);
	KX_CHECK(kx::CompareOrder(y, b) < 0);
	KX_CHECK(kx::CompareOrder(b, a) > 0);
	KX_CHECK_EQ(kx::CompareOrder(b, b), 0);
	KX_CHECK(!doc->Root().Parent().has_value());
}

KX_TEST(tree_order_across_documents)
{
	kx::NamePool pool;
	auto first = Parse(pool, "<a/>");
	auto second = Parse(pool, "<a/>");
	KX_CHECK(first->DocumentNumber() < second->DocumentNumber());
	KX_CHECK(kx::CompareOrder(first->DocumentElement(), second->Root()) < 0);
	KX_CHECK(kx::CompareOrder(second->Root(), first->DocumentElement()) > 0);
	KX_CHECK(first->Root() != second->Root());
}

KX_TEST(tree_100k_deep_nesting_builds_and_walks)
{
	const size_t depth = 100000;
	std::string xml;
	for (size_t i = 0; i < depth; ++i)
		xml += "<a>";
	xml += "x";
	for (size_t i = 0; i < depth; ++i)
		xml += "</a>";
	kx::NamePool pool;
	auto doc = Parse(pool, xml);
	uint32_t i = doc->DocumentElement().index;
	size_t down = 1;
	while (doc->FirstChildOf(i) != kx::Document::kNone && doc->KindOf(doc->FirstChildOf(i)) == kx::NodeKind::Element)
	{
		i = doc->FirstChildOf(i);
		++down;
	}
	KX_CHECK_EQ(down, depth);
	KX_CHECK_EQ(std::string(doc->TextOf(doc->FirstChildOf(i))), std::string("x"));
	size_t up = 0;
	for (std::optional<kx::NodeRef> n = doc->Node(i); n.has_value(); n = n->Parent())
		++up;
	KX_CHECK_EQ(up, depth + 1);	 // the elements and the document node
	KX_CHECK_EQ(doc->DocumentElement().StringValue(), std::string("x"));
}
