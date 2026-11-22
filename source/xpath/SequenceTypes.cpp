#include "xpath/SequenceTypes.h"

#include "core/Error.h"
#include "xdm/Cast.h"
#include "xpath/Parser.h"

#include <variant>

namespace kx::xpath
{

bool IsPendingAtomicType(std::string_view local)
{
	for (const char* name : {"dateTime", "dateTimeStamp", "date", "time", "duration", "dayTimeDuration", "yearMonthDuration",
							 "gYearMonth", "gYear", "gMonthDay", "gDay", "gMonth", "hexBinary", "base64Binary"})
	{
		if (local == name)
			return true;
	}
	return false;
}

bool IsListType(std::string_view local)
{
	return local == "NMTOKENS" || local == "IDREFS" || local == "ENTITIES";
}

bool IsKnownXsTypeName(std::string_view local)
{
	xdm::Type t;
	return xdm::TypeNamed(local, t) || IsPendingAtomicType(local) || IsListType(local) || local == "anyType" || local == "untyped" ||
		   local == "anySimpleType" || local == "numeric" || local == "error";
}

namespace
{

// The item type an atomic or union type name gives (XPath 3.1 section 2.5.4: a generalized atomic type).
ItemTypeC AtomicItemType(const QName& name, const StaticContext& sc, Place at)
{
	const std::string uri = ResolveUri(name, sc, sc.defaultElementNamespace, at);
	ItemTypeC out;
	if (uri == xdm::kXsNamespace)
	{
		if (xdm::TypeNamed(name.local, out.atomic))
		{
			out.kind = ItemTypeC::Kind::Atomic;
			return out;
		}
		if (name.local == "numeric")
		{
			out.kind = ItemTypeC::Kind::Numeric;
			return out;
		}
		if (name.local == "error")
		{
			out.kind = ItemTypeC::Kind::Error;
			return out;
		}
		if (IsPendingAtomicType(name.local))
			throw XPathError("KXNI0001", "the type xs:" + name.local + " is not implemented yet", at.line, at.column);
	}
	throw XPathError("XPST0051", "the type " + Display(name) + " is not an atomic type", at.line, at.column);
}

// The member, value and result types of function, map and array tests are resolved for their static errors.
void ResolveNested(const SequenceType& ast, const StaticContext& sc, NamePool& pool, Place at)
{
	for (const std::unique_ptr<SequenceType>& p : ast.params)
		ResolveSequenceType(*p, sc, pool, at);
	if (ast.result)
		ResolveSequenceType(*ast.result, sc, pool, at);
}

}	// namespace

SeqTypeC ResolveSequenceType(const SequenceType& ast, const StaticContext& sc, NamePool& pool, Place at)
{
	using K = SequenceType::Kind;
	SeqTypeC out;
	switch (ast.kind)
	{
	case K::EmptySequence:
		out.emptySequence = true;
		return out;
	case K::Item:
		out.item.kind = ItemTypeC::Kind::AnyItem;
		break;
	case K::KindTest:
		out.item.kind = ItemTypeC::Kind::Node;
		out.item.node = ResolveNodeTest(*ast.kindTest, sc, pool, true, at);
		break;
	case K::Atomic:
		out.item = AtomicItemType(ast.atomic, sc, at);
		break;
	case K::AnyFunction:
		out.item.kind = ItemTypeC::Kind::AnyFunction;
		break;
	case K::TypedFunction:
		ResolveNested(ast, sc, pool, at);
		out.item.kind = ItemTypeC::Kind::Function;
		break;
	case K::AnyMap:
		out.item.kind = ItemTypeC::Kind::AnyMap;
		break;
	case K::TypedMap:
		AtomicItemType(ast.atomic, sc, at);
		ResolveNested(ast, sc, pool, at);
		out.item.kind = ItemTypeC::Kind::Map;
		break;
	case K::AnyArray:
		out.item.kind = ItemTypeC::Kind::AnyArray;
		break;
	case K::TypedArray:
		ResolveNested(ast, sc, pool, at);
		out.item.kind = ItemTypeC::Kind::Array;
		break;
	}
	out.occurrence = ast.occurrence;
	return out;
}

SeqTypeC ParseResolvedSequenceType(std::string_view text, const StaticContext& sc, NamePool& pool)
{
	return ResolveSequenceType(*ParseSequenceType(text), sc, pool, Place{});
}

bool MatchesItem(const xdm::Item& item, const ItemTypeC& type)
{
	const NodeRef* node = std::get_if<NodeRef>(&item);
	const xdm::Atomic* atomic = std::get_if<xdm::Atomic>(&item);
	switch (type.kind)
	{
	case ItemTypeC::Kind::AnyItem:
		return true;
	case ItemTypeC::Kind::Atomic:
		return atomic != nullptr && xdm::IsSubtype(atomic->GetType(), type.atomic);
	case ItemTypeC::Kind::Numeric:
		return atomic != nullptr && xdm::IsNumeric(atomic->GetType());
	case ItemTypeC::Kind::Node:
		return node != nullptr && MatchesNode(type.node, *node, NodeKind::Element);
	default:
		return false;  // xs:error; function, map and array tests
	}
}

bool MatchesSequence(const xdm::Sequence& value, const SeqTypeC& type)
{
	if (type.emptySequence)
		return value.empty();
	const size_t n = value.size();
	switch (type.occurrence)
	{
	case 0:
		if (n != 1)
			return false;
		break;
	case '?':
		if (n > 1)
			return false;
		break;
	case '+':
		if (n == 0)
			return false;
		break;
	default:
		break;
	}
	for (const xdm::Item& item : value)
	{
		if (!MatchesItem(item, type.item))
			return false;
	}
	return true;
}

namespace
{

// One atomized item under the function conversion rules: an untyped value cast, numbers and URIs promoted.
void Convert(xdm::Atomic& a, const ItemTypeC& expected)
{
	using T = xdm::Type;
	const T type = a.GetType();
	if (type == T::UntypedAtomic)
	{
		switch (expected.kind)
		{
		case ItemTypeC::Kind::Numeric:
			a = xdm::Cast(a, T::Double, nullptr);
			return;
		case ItemTypeC::Kind::Error:
			throw XPathError("FORG0001", "no value can be cast to xs:error", 0, 0);
		case ItemTypeC::Kind::Atomic:
			if (expected.atomic == T::AnyAtomic || expected.atomic == T::UntypedAtomic)
				return;
			if (xdm::IsSubtype(expected.atomic, T::QName) || xdm::IsSubtype(expected.atomic, T::Notation))
				throw XPathError("XPTY0117", std::string("an untyped value cannot be converted to the namespace-sensitive xs:") +
												 xdm::LocalName(expected.atomic),
								 0, 0);
			a = xdm::Cast(a, expected.atomic, nullptr);
			return;
		default:
			return;
		}
	}
	if (expected.kind != ItemTypeC::Kind::Atomic || xdm::IsSubtype(type, expected.atomic))
		return;
	// Numeric promotion (B.1): decimal (and its subtypes) to float or double, float to double.
	if (expected.atomic == T::Double && (xdm::IsSubtype(type, T::Decimal) || xdm::IsSubtype(type, T::Float)))
		a = xdm::Cast(a, T::Double, nullptr);
	else if (expected.atomic == T::Float && xdm::IsSubtype(type, T::Decimal))
		a = xdm::Cast(a, T::Float, nullptr);
	// URI promotion: anyURI to string.
	else if (expected.atomic == T::String && xdm::IsSubtype(type, T::AnyUri))
		a = xdm::Cast(a, T::String, nullptr);
}

std::string TypeOfItem(const xdm::Item& item)
{
	if (const xdm::Atomic* a = std::get_if<xdm::Atomic>(&item))
		return std::string("an xs:") + xdm::LocalName(a->GetType());
	if (std::holds_alternative<NodeRef>(item))
		return "a node";
	return "an item";
}

// Why value does not match type, for XPTY0004.
std::string Mismatch(const xdm::Sequence& value, const SeqTypeC& type)
{
	const std::string required = DescribeType(type);
	const size_t n = value.size();
	if (type.emptySequence || (type.occurrence == 0 && n != 1) || (type.occurrence == '?' && n > 1) || (type.occurrence == '+' && n == 0))
		return "a sequence of " + std::to_string(n) + " items where " + required + " is required";
	for (const xdm::Item& item : value)
	{
		if (!MatchesItem(item, type.item))
			return TypeOfItem(item) + " where " + required + " is required";
	}
	return "the value does not match " + required;
}

}	// namespace

xdm::Sequence CoerceArgument(xdm::Sequence value, const SeqTypeC& expected)
{
	const ItemTypeC::Kind kind = expected.item.kind;
	if (!expected.emptySequence && (kind == ItemTypeC::Kind::Atomic || kind == ItemTypeC::Kind::Numeric || kind == ItemTypeC::Kind::Error))
	{
		bool atomic = true;
		for (const xdm::Item& item : value)
			atomic = atomic && std::holds_alternative<xdm::Atomic>(item);
		if (!atomic)
		{
			xdm::Sequence atoms;
			atoms.reserve(value.size());
			for (const xdm::Item& item : value)
				xdm::Atomize(item, atoms);
			value = std::move(atoms);
		}
		for (xdm::Item& item : value)
			Convert(std::get<xdm::Atomic>(item), expected.item);
	}
	if (!MatchesSequence(value, expected))
		throw XPathError("XPTY0004", Mismatch(value, expected), 0, 0);
	return value;
}

std::string DescribeType(const SeqTypeC& type)
{
	if (type.emptySequence)
		return "empty-sequence()";
	std::string s;
	switch (type.item.kind)
	{
	case ItemTypeC::Kind::AnyItem:
		s = "item()";
		break;
	case ItemTypeC::Kind::Atomic:
		s = std::string("xs:") + xdm::LocalName(type.item.atomic);
		break;
	case ItemTypeC::Kind::Numeric:
		s = "xs:numeric";
		break;
	case ItemTypeC::Kind::Error:
		s = "xs:error";
		break;
	case ItemTypeC::Kind::Node:
		switch (type.item.node.kind)
		{
		case NodeTestC::Kind::Document:
			s = "document-node()";
			break;
		case NodeTestC::Kind::Element:
			s = "element()";
			break;
		case NodeTestC::Kind::Attribute:
			s = "attribute()";
			break;
		case NodeTestC::Kind::PI:
			s = "processing-instruction()";
			break;
		case NodeTestC::Kind::Comment:
			s = "comment()";
			break;
		case NodeTestC::Kind::Text:
			s = "text()";
			break;
		case NodeTestC::Kind::NamespaceNode:
			s = "namespace-node()";
			break;
		default:
			s = "node()";
			break;
		}
		break;
	case ItemTypeC::Kind::AnyFunction:
	case ItemTypeC::Kind::Function:
		s = "function(*)";
		break;
	case ItemTypeC::Kind::AnyMap:
	case ItemTypeC::Kind::Map:
		s = "map(*)";
		break;
	case ItemTypeC::Kind::AnyArray:
	case ItemTypeC::Kind::Array:
		s = "array(*)";
		break;
	}
	if (type.occurrence != 0)
		s += type.occurrence;
	return s;
}

}	// namespace kx::xpath
