#include "xpath/Describe.h"

#include "tree/Document.h"
#include "xdm/Type.h"

#include <variant>

namespace kx::xpath
{

namespace
{

// prefix:local, or local when there is no prefix.
std::string NameText(const NodeRef& node)
{
	const NodeName name = node.Name();
	const NamePool& pool = node.doc->Pool();
	const std::string_view prefix = pool.Prefix(name.prefix);
	const std::string_view local = pool.Local(name.fp);
	return prefix.empty() ? std::string(local) : std::string(prefix) + ":" + std::string(local);
}

std::string DescribeNode(const NodeRef& node)
{
	switch (node.Kind())
	{
	case NodeKind::Document:
		return "document";
	case NodeKind::Element:
		return "element " + NameText(node);
	case NodeKind::Attribute:
		return "attribute " + NameText(node) + "=\"" + node.StringValue() + "\"";
	case NodeKind::Text:
		return "text \"" + node.StringValue() + "\"";
	case NodeKind::Comment:
		return "comment \"" + node.StringValue() + "\"";
	case NodeKind::ProcessingInstruction:
		return "processing-instruction " + NameText(node);
	case NodeKind::Namespace:
		return "namespace " + NameText(node);
	}
	return "node";
}

bool IsStringLike(xdm::Type type)
{
	return xdm::IsSubtype(type, xdm::Type::String) || type == xdm::Type::UntypedAtomic || type == xdm::Type::AnyUri;
}

std::string DescribeAtomic(const xdm::Atomic& a)
{
	const std::string type = xdm::LocalName(a.GetType());
	if (IsStringLike(a.GetType()))
		return type + " \"" + a.AsString() + "\"";
	if (a.GetType() == xdm::Type::QName || a.GetType() == xdm::Type::Notation)
	{
		const xdm::QNameValue& q = a.AsQName();
		return type + " {" + q.uri + "}" + (q.prefix.empty() ? q.local : q.prefix + ":" + q.local);
	}
	return type + " " + xdm::StringValue(a);
}

std::string DescribeItem(const xdm::Item& item)
{
	if (const NodeRef* node = std::get_if<NodeRef>(&item))
		return DescribeNode(*node);
	if (const xdm::Atomic* atomic = std::get_if<xdm::Atomic>(&item))
		return DescribeAtomic(*atomic);
	return "item";
}

}	// namespace

std::string DescribeSequence(const xdm::Sequence& sequence, size_t maxChars)
{
	if (sequence.empty())
		return "()";
	std::string out;
	for (const xdm::Item& item : sequence)
	{
		if (!out.empty())
			out += ", ";
		out += DescribeItem(item);
		if (out.size() > maxChars)
			break;
	}
	if (out.size() > maxChars)
	{
		size_t cut = maxChars;
		while (cut > 0 && (static_cast<unsigned char>(out[cut]) & 0xC0) == 0x80)
			--cut;	// not inside a UTF-8 sequence
		out.resize(cut);
		out += "...";
	}
	return out;
}

}	// namespace kx::xpath
