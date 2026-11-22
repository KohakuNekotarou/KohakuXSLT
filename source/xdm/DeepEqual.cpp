#include "xdm/DeepEqual.h"

#include "core/Error.h"
#include "tree/Document.h"
#include "xdm/Operators.h"
#include "xdm/Type.h"

#include <cmath>
#include <utility>
#include <variant>
#include <vector>

namespace kx::xdm
{

namespace
{

bool IsNaN(const Atomic& a)
{
	switch (a.GetType())
	{
	case Type::Double:
		return std::isnan(a.AsDouble());
	case Type::Float:
		return std::isnan(a.AsFloat());
	default:
		return false;
	}
}

bool SameName(const NodeRef& a, const NodeRef& b)
{
	const NodeName na = a.Name();
	const NodeName nb = b.Name();
	const NamePool& pa = a.doc->Pool();
	const NamePool& pb = b.doc->Pool();
	if (&pa == &pb)
		return na.fp == nb.fp;
	return pa.Local(na.fp) == pb.Local(nb.fp) && pa.Uri(na.fp) == pb.Uri(nb.fp);
}

// The same number of attributes, and each of a's with an attribute of b of the same name and value.
bool SameAttributes(const NodeRef& a, const NodeRef& b)
{
	const Document& da = *a.doc;
	const Document& db = *b.doc;
	const uint32_t count = da.AttributeCountOf(a.index);
	if (count != db.AttributeCountOf(b.index))
		return false;
	for (uint32_t i = 0; i < count; ++i)
	{
		const NodeRef attribute = da.AttributeNode(da.FirstAttributeOf(a.index) + i);
		bool found = false;
		for (uint32_t j = 0; j < count && !found; ++j)
		{
			const NodeRef other = db.AttributeNode(db.FirstAttributeOf(b.index) + j);
			found = SameName(attribute, other) && da.AttributeValue(attribute.slot) == db.AttributeValue(other.slot);
		}
		if (!found)
			return false;
	}
	return true;
}

// The element and text children of a document or element node (what deep-equal compares of its content).
std::vector<uint32_t> ElementAndTextChildren(const NodeRef& parent)
{
	const Document& doc = *parent.doc;
	std::vector<uint32_t> out;
	for (uint32_t child = doc.FirstChildOf(parent.index); child != Document::kNone; child = doc.NextSiblingOf(child))
	{
		const NodeKind kind = doc.KindOf(child);
		if (kind == NodeKind::Element || kind == NodeKind::Text)
			out.push_back(child);
	}
	return out;
}

bool DeepEqualNodes(const NodeRef& first, const NodeRef& second)
{
	std::vector<std::pair<NodeRef, NodeRef>> work{{first, second}};
	while (!work.empty())
	{
		const std::pair<NodeRef, NodeRef> pair = work.back();
		work.pop_back();
		const NodeRef& a = pair.first;
		const NodeRef& b = pair.second;
		const NodeKind kind = a.Kind();
		if (kind != b.Kind())
			return false;
		switch (kind)
		{
		case NodeKind::Element:
			if (!SameName(a, b) || !SameAttributes(a, b))
				return false;
			[[fallthrough]];
		case NodeKind::Document:
		{
			// An untyped element has mixed content: its element and text children, in order.
			const std::vector<uint32_t> ca = ElementAndTextChildren(a);
			const std::vector<uint32_t> cb = ElementAndTextChildren(b);
			if (ca.size() != cb.size())
				return false;
			for (size_t i = ca.size(); i-- > 0;)
				work.emplace_back(a.doc->Node(ca[i]), b.doc->Node(cb[i]));
			break;
		}
		case NodeKind::Attribute:
		case NodeKind::ProcessingInstruction:
		case NodeKind::Namespace:
			if (!SameName(a, b) || a.StringValue() != b.StringValue())
				return false;
			break;
		case NodeKind::Text:
		case NodeKind::Comment:
			if (a.doc->TextOf(a.index) != b.doc->TextOf(b.index))
				return false;
			break;
		}
	}
	return true;
}

bool DeepEqualItems(const Item& a, const Item& b)
{
	const Atomic* x = std::get_if<Atomic>(&a);
	const Atomic* y = std::get_if<Atomic>(&b);
	if (x != nullptr && y != nullptr)
		return AtomicEqual(*x, *y, true);
	const NodeRef* m = std::get_if<NodeRef>(&a);
	const NodeRef* n = std::get_if<NodeRef>(&b);
	if (m != nullptr && n != nullptr)
		return DeepEqualNodes(*m, *n);
	return false;
}

}	// namespace

bool AtomicEqual(const Atomic& a, const Atomic& b, bool nanEqual)
{
	if (IsNaN(a) || IsNaN(b))
		return nanEqual && IsNaN(a) && IsNaN(b);
	try
	{
		return ValueCompare(CompareOp::Eq, a, b);
	}
	catch (const XPathError&)
	{
		return false;  // eq is not defined for these types
	}
}

bool DeepEqual(const Sequence& a, const Sequence& b)
{
	if (a.size() != b.size())
		return false;
	for (size_t i = 0; i < a.size(); ++i)
	{
		if (!DeepEqualItems(a[i], b[i]))
			return false;
	}
	return true;
}

}	// namespace kx::xdm
