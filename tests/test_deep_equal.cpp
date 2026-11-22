#include "Test.h"

#include "tree/TreeBuilder.h"
#include "xdm/DeepEqual.h"
#include "xml/NamePool.h"

#include <limits>
#include <memory>
#include <string>

namespace
{

using namespace kx::xdm;

const double kNaN = std::numeric_limits<double>::quiet_NaN();

Atomic Int(int64_t v)
{
	return Atomic::FromInteger(kx::Integer(v));
}

// Whether the documents a and b, each read with its own name pool, are deep-equal.
bool DocumentsEqual(const std::string& a, const std::string& b)
{
	kx::NamePool poolA;
	kx::NamePool poolB;
	const std::shared_ptr<kx::Document> docA = kx::ParseDocument(a, kx::ParseOptions(), poolA);
	const std::shared_ptr<kx::Document> docB = kx::ParseDocument(b, kx::ParseOptions(), poolB);
	return DeepEqual({docA->Root()}, {docB->Root()});
}

}	// namespace

KX_TEST(deep_equal_atomic)
{
	KX_CHECK(DeepEqual({Int(1), Int(2)}, {Atomic::FromDecimal(kx::Decimal(kx::Integer(1))), Atomic::FromDouble(2)}));
	KX_CHECK(DeepEqual({Atomic::FromString("a")}, {Atomic::FromString("a", Type::UntypedAtomic)}));
	KX_CHECK(DeepEqual({Atomic::FromDouble(kNaN)}, {Atomic::FromDouble(kNaN)}));
	KX_CHECK(DeepEqual({Atomic::FromFloat(std::numeric_limits<float>::quiet_NaN())}, {Atomic::FromDouble(kNaN)}));
	KX_CHECK(!DeepEqual({Int(1)}, {Atomic::FromString("1")}));	 // not comparable: false, not an error
	KX_CHECK(!DeepEqual({Int(1), Int(2)}, {Int(1)}));
	KX_CHECK(DeepEqual({}, {}));
	KX_CHECK(!DeepEqual({Atomic::FromBoolean(true)}, {Int(1)}));
	KX_CHECK(DeepEqual({Atomic::FromString("u", Type::AnyUri)}, {Atomic::FromString("u")}));
	KX_CHECK(!AtomicEqual(Atomic::FromDouble(kNaN), Atomic::FromDouble(kNaN), false));
	KX_CHECK(AtomicEqual(Atomic::FromDouble(kNaN), Atomic::FromDouble(kNaN), true));
	KX_CHECK(!AtomicEqual(Int(1), Atomic::FromString("1"), true));
	KX_CHECK(AtomicEqual(Int(1), Atomic::FromDouble(1), false));
}

KX_TEST(deep_equal_nodes)
{
	// Attributes in any order; comments and processing instructions among the children do not count.
	KX_CHECK(DocumentsEqual("<a x=\"1\" y=\"2\"><b>t</b><!--c--></a>", "<a y=\"2\" x=\"1\"><b>t</b></a>"));
	KX_CHECK(!DocumentsEqual("<a><b/></a>", "<a><c/></a>"));
	KX_CHECK(!DocumentsEqual("<a>t</a>", "<a>u</a>"));
	KX_CHECK(!DocumentsEqual("<a x=\"1\"/>", "<a x=\"2\"/>"));
	KX_CHECK(!DocumentsEqual("<a x=\"1\"/>", "<a x=\"1\" y=\"1\"/>"));
	// Names compare by namespace and local name, not by prefix.
	KX_CHECK(DocumentsEqual("<p:a xmlns:p=\"u\"/>", "<q:a xmlns:q=\"u\"/>"));
	KX_CHECK(!DocumentsEqual("<p:a xmlns:p=\"u\"/>", "<p:a xmlns:p=\"v\"/>"));
	KX_CHECK(DocumentsEqual("<a><?p x?>t</a>", "<a>t</a>"));
	// An untyped element has mixed content: its element and text children are compared as sequences, so two
	// text nodes are not one (F&O 3.1 section 14.2.3).
	KX_CHECK(!DocumentsEqual("<a>t<!--c-->u</a>", "<a>tu</a>"));
	KX_CHECK(DocumentsEqual("<!--x--><a/>", "<a/><?p?>"));

	kx::NamePool pool;
	const std::shared_ptr<kx::Document> doc = kx::ParseDocument("<a x=\"1\"><b/>7</a>", kx::ParseOptions(), pool);
	const kx::NodeRef a = doc->DocumentElement();
	KX_CHECK(!DeepEqual({a}, {Atomic::FromString("7")}));
	KX_CHECK(!DeepEqual({a}, {doc->Root()}));
	KX_CHECK(DeepEqual({a}, {a}));
	KX_CHECK(DeepEqual({doc->AttributeNode(doc->FirstAttributeOf(a.index))}, {doc->AttributeNode(doc->FirstAttributeOf(a.index))}));

	// A deep tree is compared without recursion.
	std::string deep;
	for (int i = 0; i < 100000; ++i)
		deep += "<e>";
	for (int i = 0; i < 100000; ++i)
		deep += "</e>";
	KX_CHECK(DocumentsEqual(deep, deep));
}
