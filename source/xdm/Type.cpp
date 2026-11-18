#include "xdm/Type.h"

#include <cstddef>

namespace kx::xdm
{

namespace
{

struct TypeInfo
{
	Type type;
	const char* name;
	Type base;
};

// In the enumeration's order (XSD 1.1 Part 2, section 3: the built-in derivations).
constexpr TypeInfo kTypes[] = {
	{Type::AnyAtomic, "anyAtomicType", Type::AnyAtomic},
	{Type::UntypedAtomic, "untypedAtomic", Type::AnyAtomic},
	{Type::String, "string", Type::AnyAtomic},
	{Type::NormalizedString, "normalizedString", Type::String},
	{Type::Token, "token", Type::NormalizedString},
	{Type::Language, "language", Type::Token},
	{Type::NMToken, "NMTOKEN", Type::Token},
	{Type::Name, "Name", Type::Token},
	{Type::NCName, "NCName", Type::Name},
	{Type::Id, "ID", Type::NCName},
	{Type::IdRef, "IDREF", Type::NCName},
	{Type::Entity, "ENTITY", Type::NCName},
	{Type::Boolean, "boolean", Type::AnyAtomic},
	{Type::Decimal, "decimal", Type::AnyAtomic},
	{Type::Integer, "integer", Type::Decimal},
	{Type::NonPositiveInteger, "nonPositiveInteger", Type::Integer},
	{Type::NegativeInteger, "negativeInteger", Type::NonPositiveInteger},
	{Type::Long, "long", Type::Integer},
	{Type::Int, "int", Type::Long},
	{Type::Short, "short", Type::Int},
	{Type::Byte, "byte", Type::Short},
	{Type::NonNegativeInteger, "nonNegativeInteger", Type::Integer},
	{Type::UnsignedLong, "unsignedLong", Type::NonNegativeInteger},
	{Type::UnsignedInt, "unsignedInt", Type::UnsignedLong},
	{Type::UnsignedShort, "unsignedShort", Type::UnsignedInt},
	{Type::UnsignedByte, "unsignedByte", Type::UnsignedShort},
	{Type::PositiveInteger, "positiveInteger", Type::NonNegativeInteger},
	{Type::Double, "double", Type::AnyAtomic},
	{Type::Float, "float", Type::AnyAtomic},
	{Type::AnyUri, "anyURI", Type::AnyAtomic},
	{Type::QName, "QName", Type::AnyAtomic},
	{Type::Notation, "NOTATION", Type::AnyAtomic},
};

static_assert(sizeof(kTypes) / sizeof(kTypes[0]) == static_cast<size_t>(Type::Notation) + 1, "every type has an entry");

constexpr bool InOrder()
{
	for (size_t i = 0; i < sizeof(kTypes) / sizeof(kTypes[0]); ++i)
	{
		if (static_cast<size_t>(kTypes[i].type) != i)
			return false;
	}
	return true;
}
static_assert(InOrder(), "the table follows the enumeration");

const TypeInfo& Info(Type type)
{
	return kTypes[static_cast<size_t>(type)];
}

}	// namespace

const char* LocalName(Type type)
{
	return Info(type).name;
}

bool TypeNamed(std::string_view local, Type& out)
{
	for (const TypeInfo& info : kTypes)
	{
		if (local == info.name)
		{
			out = info.type;
			return true;
		}
	}
	return false;
}

Type BaseOf(Type type)
{
	return Info(type).base;
}

Type PrimitiveOf(Type type)
{
	while (type != Type::AnyAtomic && Info(type).base != Type::AnyAtomic)
		type = Info(type).base;
	return type;
}

bool IsSubtype(Type a, Type b)
{
	if (b == Type::AnyAtomic)
		return true;
	for (;;)
	{
		if (a == b)
			return true;
		if (a == Type::AnyAtomic)
			return false;
		a = Info(a).base;
	}
}

bool IsNumeric(Type type)
{
	return type == Type::Double || type == Type::Float || IsSubtype(type, Type::Decimal);
}

}	// namespace kx::xdm
