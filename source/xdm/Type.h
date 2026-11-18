// The built-in atomic types XPath 3.1 needs (XSD 1.1), with their derivation. Dates, durations and the
// binary types come later (M2).
#pragma once

#include <cstdint>
#include <string_view>

namespace kx::xdm
{

constexpr const char* kXsNamespace = "http://www.w3.org/2001/XMLSchema";

enum class Type : uint8_t
{
	AnyAtomic,
	UntypedAtomic,
	String,
	NormalizedString,
	Token,
	Language,
	NMToken,
	Name,
	NCName,
	Id,
	IdRef,
	Entity,
	Boolean,
	Decimal,
	Integer,
	NonPositiveInteger,
	NegativeInteger,
	Long,
	Int,
	Short,
	Byte,
	NonNegativeInteger,
	UnsignedLong,
	UnsignedInt,
	UnsignedShort,
	UnsignedByte,
	PositiveInteger,
	Double,
	Float,
	AnyUri,
	QName,
	Notation,  // the last one
};

// The name in the xs namespace: "anyAtomicType", "integer", "unsignedShort".
const char* LocalName(Type type);

// The type called local in the xs namespace; false when there is none of those here.
bool TypeNamed(std::string_view local, Type& out);

// The type it is derived from (anyAtomicType for the primitive types and for itself).
Type BaseOf(Type type);

// The primitive type it is derived from: decimal for integer and its subtypes, string for token, ...
Type PrimitiveOf(Type type);

// True when a is b or derived from it.
bool IsSubtype(Type a, Type b);

// decimal, float, double and their subtypes.
bool IsNumeric(Type type);

}	// namespace kx::xdm
