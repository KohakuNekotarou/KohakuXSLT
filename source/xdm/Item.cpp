#include "xdm/Item.h"

#include "core/Double.h"
#include "core/Error.h"

#include <cmath>

namespace kx::xdm
{

Atomic Atomic::FromString(std::string value, Type type)
{
	return Atomic(type, std::move(value));
}

Atomic Atomic::FromBoolean(bool value)
{
	return Atomic(Type::Boolean, value);
}

Atomic Atomic::FromInteger(kx::Integer value, Type type)
{
	return Atomic(type, std::move(value));
}

Atomic Atomic::FromDecimal(kx::Decimal value)
{
	return Atomic(Type::Decimal, std::move(value));
}

Atomic Atomic::FromDouble(double value)
{
	return Atomic(Type::Double, value);
}

Atomic Atomic::FromFloat(float value)
{
	return Atomic(Type::Float, value);
}

Atomic Atomic::FromQName(QNameValue value, Type type)
{
	return Atomic(type, std::move(value));
}

bool EffectiveBooleanValue(const Sequence& sequence)
{
	if (sequence.empty())
		return false;
	if (std::holds_alternative<NodeRef>(sequence.front()))
		return true;
	if (sequence.size() == 1)
	{
		const Atomic& a = std::get<Atomic>(sequence.front());
		switch (PrimitiveOf(a.GetType()))
		{
		case Type::Boolean:
			return a.AsBoolean();
		case Type::String:
		case Type::UntypedAtomic:
		case Type::AnyUri:
			return !a.AsString().empty();
		case Type::Decimal:
			return IsSubtype(a.GetType(), Type::Integer) ? a.AsInteger().Sign() != 0 : a.AsDecimal().Sign() != 0;
		case Type::Double:
			return a.AsDouble() != 0 && !std::isnan(a.AsDouble());
		case Type::Float:
			return a.AsFloat() != 0 && !std::isnan(a.AsFloat());
		default:
			break;
		}
		throw XPathError("FORG0006", std::string("xs:") + LocalName(a.GetType()) + " has no effective boolean value", 0, 0);
	}
	throw XPathError("FORG0006", "a sequence of two or more atomic values has no effective boolean value", 0, 0);
}

void Atomize(const Item& item, Sequence& out)
{
	if (std::holds_alternative<Atomic>(item))
	{
		out.push_back(item);
		return;
	}
	const NodeRef& node = std::get<NodeRef>(item);
	switch (node.Kind())
	{
	case NodeKind::Comment:
	case NodeKind::ProcessingInstruction:
	case NodeKind::Namespace:
		out.push_back(Atomic::FromString(node.StringValue(), Type::String));
		return;
	default:
		out.push_back(Atomic::FromString(node.StringValue(), Type::UntypedAtomic));
		return;
	}
}

std::string StringValue(const Item& item)
{
	if (std::holds_alternative<NodeRef>(item))
		return std::get<NodeRef>(item).StringValue();
	const Atomic& a = std::get<Atomic>(item);
	switch (PrimitiveOf(a.GetType()))
	{
	case Type::Boolean:
		return a.AsBoolean() ? "true" : "false";
	case Type::Decimal:
		return IsSubtype(a.GetType(), Type::Integer) ? a.AsInteger().ToString() : a.AsDecimal().ToString();
	case Type::Double:
		return FormatDouble(a.AsDouble());
	case Type::Float:
		return FormatFloat(a.AsFloat());
	case Type::QName:
	case Type::Notation:
	{
		const QNameValue& q = a.AsQName();
		return q.prefix.empty() ? q.local : q.prefix + ":" + q.local;
	}
	default:
		return a.AsString();
	}
}

}	// namespace kx::xdm
