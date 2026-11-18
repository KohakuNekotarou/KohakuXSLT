#include "Test.h"

#include "tree/Axis.h"
#include "tree/Document.h"
#include "tree/TreeBuilder.h"

#include <memory>
#include <string>

namespace
{

// The nodes on an axis, by name: an element or attribute by local name, a namespace node by its
// prefix ("#default" for the default namespace), the document "#doc", text "#text".
std::string Names(const kx::NodeRef& origin, kx::Axis axis)
{
	const kx::NamePool& pool = origin.doc->Pool();
	std::string s;
	kx::AxisIterator it = kx::IterateAxis(origin, axis);
	kx::NodeRef n;
	while (it.Next(n))
	{
		std::string name;
		switch (n.Kind())
		{
		case kx::NodeKind::Document:
			name = "#doc";
			break;
		case kx::NodeKind::Text:
			name = "#text";
			break;
		case kx::NodeKind::Namespace:
			name = std::string(pool.Local(n.Name().fp));
			if (name.empty())
				name = "#default";
			break;
		default:
			name = std::string(pool.Local(n.Name().fp));
			break;
		}
		s += (s.empty() ? "" : " ") + name;
	}
	return s;
}

// The first element named local in document order.
kx::NodeRef Find(const std::shared_ptr<kx::Document>& doc, const std::string& local)
{
	for (uint32_t i = 0; i < doc->NodeCount(); ++i)
	{
		if (doc->KindOf(i) == kx::NodeKind::Element && doc->Pool().Local(doc->NameOf(i).fp) == local)
			return doc->Node(i);
	}
	return doc->Root();
}

std::shared_ptr<kx::Document> Sample(kx::NamePool& pool)
{
	return kx::ParseDocument("<r><a><b/><c/></a><d xmlns:p=\"u\"><e/></d></r>", kx::ParseOptions(), pool);
}

}	// namespace

KX_TEST(axis_child_and_descendant)
{
	kx::NamePool pool;
	auto doc = Sample(pool);
	KX_CHECK_EQ(Names(Find(doc, "r"), kx::Axis::Child), std::string("a d"));
	KX_CHECK_EQ(Names(Find(doc, "r"), kx::Axis::Descendant), std::string("a b c d e"));
	KX_CHECK_EQ(Names(Find(doc, "a"), kx::Axis::DescendantOrSelf), std::string("a b c"));
	KX_CHECK_EQ(Names(doc->Root(), kx::Axis::Child), std::string("r"));
	KX_CHECK_EQ(Names(Find(doc, "b"), kx::Axis::Child), std::string(""));
	KX_CHECK_EQ(Names(Find(doc, "b"), kx::Axis::Self), std::string("b"));
}

KX_TEST(axis_parent_and_ancestor_reverse_order)
{
	kx::NamePool pool;
	auto doc = Sample(pool);
	KX_CHECK_EQ(Names(Find(doc, "b"), kx::Axis::Parent), std::string("a"));
	KX_CHECK_EQ(Names(Find(doc, "r"), kx::Axis::Parent), std::string("#doc"));
	KX_CHECK_EQ(Names(doc->Root(), kx::Axis::Parent), std::string(""));
	KX_CHECK_EQ(Names(Find(doc, "e"), kx::Axis::Ancestor), std::string("d r #doc"));
	KX_CHECK_EQ(Names(Find(doc, "e"), kx::Axis::AncestorOrSelf), std::string("e d r #doc"));
}

KX_TEST(axis_siblings)
{
	kx::NamePool pool;
	auto doc = Sample(pool);
	KX_CHECK_EQ(Names(Find(doc, "b"), kx::Axis::FollowingSibling), std::string("c"));
	KX_CHECK_EQ(Names(Find(doc, "a"), kx::Axis::FollowingSibling), std::string("d"));
	KX_CHECK_EQ(Names(Find(doc, "c"), kx::Axis::PrecedingSibling), std::string("b"));
	KX_CHECK_EQ(Names(Find(doc, "d"), kx::Axis::PrecedingSibling), std::string("a"));
	KX_CHECK_EQ(Names(Find(doc, "a"), kx::Axis::PrecedingSibling), std::string(""));
}

KX_TEST(axis_following_excludes_descendants)
{
	kx::NamePool pool;
	auto doc = Sample(pool);
	KX_CHECK_EQ(Names(Find(doc, "b"), kx::Axis::Following), std::string("c d e"));
	KX_CHECK_EQ(Names(Find(doc, "a"), kx::Axis::Following), std::string("d e"));
	KX_CHECK_EQ(Names(Find(doc, "e"), kx::Axis::Following), std::string(""));
}

KX_TEST(axis_preceding_excludes_ancestors)
{
	kx::NamePool pool;
	auto doc = Sample(pool);
	KX_CHECK_EQ(Names(Find(doc, "e"), kx::Axis::Preceding), std::string("c b a"));
	KX_CHECK_EQ(Names(Find(doc, "d"), kx::Axis::Preceding), std::string("c b a"));
	KX_CHECK_EQ(Names(Find(doc, "b"), kx::Axis::Preceding), std::string(""));
}

KX_TEST(axis_attribute_and_attribute_origins)
{
	kx::NamePool pool;
	auto doc = kx::ParseDocument("<x k=\"1\" j=\"2\"><y/>t</x>", kx::ParseOptions(), pool);
	const kx::NodeRef x = Find(doc, "x");
	KX_CHECK_EQ(Names(x, kx::Axis::Attribute), std::string("k j"));
	KX_CHECK_EQ(Names(doc->Node(doc->FirstChildOf(x.index) + 1), kx::Axis::Attribute), std::string(""));  // the text node
	const kx::NodeRef k = doc->AttributeNode(doc->FirstAttributeOf(x.index));
	KX_CHECK_EQ(Names(k, kx::Axis::Parent), std::string("x"));
	KX_CHECK_EQ(Names(k, kx::Axis::Ancestor), std::string("x #doc"));
	KX_CHECK_EQ(Names(k, kx::Axis::Following), std::string("y #text"));
	KX_CHECK_EQ(Names(k, kx::Axis::Preceding), std::string(""));
	KX_CHECK_EQ(Names(k, kx::Axis::Child), std::string(""));
	KX_CHECK_EQ(Names(k, kx::Axis::FollowingSibling), std::string(""));
	KX_CHECK_EQ(Names(k, kx::Axis::DescendantOrSelf), std::string("k"));
}

KX_TEST(axis_namespace_inherits_and_includes_xml)
{
	kx::NamePool pool;
	auto doc = Sample(pool);
	KX_CHECK_EQ(Names(Find(doc, "e"), kx::Axis::Namespace), std::string("xml p"));
	KX_CHECK_EQ(Names(Find(doc, "b"), kx::Axis::Namespace), std::string("xml"));
	kx::AxisIterator it = kx::IterateAxis(Find(doc, "e"), kx::Axis::Namespace);
	kx::NodeRef n;
	std::string values;
	while (it.Next(n))
		values += n.StringValue() + ";";
	KX_CHECK_EQ(values, std::string(kx::kXmlNamespace) + ";u;");
	KX_CHECK_EQ(Names(Find(doc, "e"), kx::Axis::Namespace) == Names(Find(doc, "e"), kx::Axis::Namespace), true);
}

KX_TEST(axis_namespace_undeclared_default_is_gone)
{
	kx::NamePool pool;
	auto doc = kx::ParseDocument("<a xmlns=\"u\"><b xmlns=\"\"/></a>", kx::ParseOptions(), pool);
	KX_CHECK_EQ(Names(Find(doc, "a"), kx::Axis::Namespace), std::string("#default xml"));
	KX_CHECK_EQ(Names(Find(doc, "b"), kx::Axis::Namespace), std::string("xml"));
}

KX_TEST(axis_descendant_on_100k_deep_is_iterative)
{
	const size_t depth = 100000;
	std::string xml;
	for (size_t i = 0; i < depth; ++i)
		xml += "<a>";
	for (size_t i = 0; i < depth; ++i)
		xml += "</a>";
	kx::NamePool pool;
	auto doc = kx::ParseDocument(xml, kx::ParseOptions(), pool);
	size_t count = 0;
	kx::AxisIterator it = kx::IterateAxis(doc->DocumentElement(), kx::Axis::Descendant);
	kx::NodeRef n;
	while (it.Next(n))
		++count;
	KX_CHECK_EQ(count, depth - 1);
	const kx::NodeRef deepest = doc->Node(static_cast<uint32_t>(depth));
	size_t ancestors = 0;
	it = kx::IterateAxis(deepest, kx::Axis::Ancestor);
	while (it.Next(n))
		++ancestors;
	KX_CHECK_EQ(ancestors, depth);	// the other elements and the document node
	size_t preceding = 0;
	it = kx::IterateAxis(deepest, kx::Axis::Preceding);
	while (it.Next(n))
		++preceding;
	KX_CHECK_EQ(preceding, size_t(0));
}
