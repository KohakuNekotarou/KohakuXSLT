#include "tree/Document.h"

#include <atomic>

namespace kx
{

namespace
{

std::atomic<uint64_t> gNextDocumentNumber{1};

// The URI the prefix is bound to in scope at element (it is bound: namespace nodes exist only for bound prefixes).
std::string_view NamespaceUriInScope(const Document& doc, uint32_t element, PrefixCode prefix)
{
	const NamePool& pool = doc.Pool();
	if (prefix == pool.XmlPrefix())
		return pool.UriText(pool.XmlUri());
	for (uint32_t e = element; e != Document::kNone; e = doc.ParentOf(e))
	{
		if (doc.KindOf(e) != NodeKind::Element)
			continue;
		const uint32_t first = doc.FirstNamespaceOf(e);
		for (uint32_t n = first; n < first + doc.NamespaceCountOf(e); ++n)
		{
			if (doc.NamespaceDeclaration(n).prefix == prefix)
				return pool.UriText(doc.NamespaceDeclaration(n).uri);
		}
	}
	return std::string_view();
}

}	// namespace

Document::Document(NamePool& pool) : pool_(&pool), number_(gNextDocumentNumber.fetch_add(1)) {}

NodeRef Document::DocumentElement() const
{
	for (uint32_t c = FirstChildOf(0); c != kNone; c = NextSiblingOf(c))
	{
		if (KindOf(c) == NodeKind::Element)
			return Node(c);
	}
	return Root();
}

NodeKind NodeRef::Kind() const
{
	if (slot >= 0)
		return NodeKind::Attribute;
	if (slot <= -2)
		return NodeKind::Namespace;
	return doc->KindOf(index);
}

NodeName NodeRef::Name() const
{
	if (slot >= 0)
		return doc->AttributeName(static_cast<uint32_t>(slot));
	if (slot <= -2)
	{
		NamePool& pool = doc->Pool();
		const PrefixCode prefix = static_cast<PrefixCode>(-2 - slot);
		return NodeName{pool.Allocate(UriCode(0), pool.Prefix(prefix)), 0};
	}
	const NodeKind kind = doc->KindOf(index);
	if (kind == NodeKind::Element || kind == NodeKind::ProcessingInstruction)
		return doc->NameOf(index);
	return NodeName{};
}

std::string NodeRef::StringValue() const
{
	if (slot >= 0)
		return std::string(doc->AttributeValue(static_cast<uint32_t>(slot)));
	if (slot <= -2)
		return std::string(NamespaceUriInScope(*doc, index, static_cast<PrefixCode>(-2 - slot)));
	const NodeKind kind = doc->KindOf(index);
	if (kind != NodeKind::Document && kind != NodeKind::Element)
		return std::string(doc->TextOf(index));
	std::string value;
	const uint32_t depth = doc->DepthOf(index);
	for (uint32_t i = index + 1; i < doc->NodeCount() && doc->DepthOf(i) > depth; ++i)
	{
		if (doc->KindOf(i) == NodeKind::Text)
			value.append(doc->TextOf(i));
	}
	return value;
}

std::optional<NodeRef> NodeRef::Parent() const
{
	if (slot != -1)
		return doc->Node(index);
	const uint32_t parent = doc->ParentOf(index);
	if (parent == Document::kNone)
		return std::nullopt;
	return doc->Node(parent);
}

int CompareOrder(const NodeRef& a, const NodeRef& b)
{
	if (a.doc != b.doc)
		return a.doc->DocumentNumber() < b.doc->DocumentNumber() ? -1 : 1;
	if (a.index != b.index)
		return a.index < b.index ? -1 : 1;
	// The same element: the element itself, then its namespace nodes, then its attributes.
	const auto rank = [](const NodeRef& n) -> int64_t {
		if (n.slot == -1)
			return -1;
		if (n.slot <= -2)
			return static_cast<int64_t>(-2 - static_cast<int64_t>(n.slot));
		return (int64_t(1) << 32) + n.slot;
	};
	const int64_t ra = rank(a);
	const int64_t rb = rank(b);
	return ra < rb ? -1 : (ra > rb ? 1 : 0);
}

}	// namespace kx
