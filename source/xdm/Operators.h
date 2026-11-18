// XPath's operators on atomic values: arithmetic (XPath 3.1 section 3.5.1, F&O 3.1 section 4.2), value
// comparison (section 3.7.1) and one pair of a general comparison (section 3.7.2). Dates and durations
// come later (M2).
#pragma once

#include "xdm/Cast.h"
#include "xdm/Item.h"

namespace kx::xdm
{

enum class ArithOp
{
	Add,
	Subtract,
	Multiply,
	Divide,
	IntegerDivide,
	Mod,
};

// a op b. An xs:untypedAtomic operand is cast to xs:double; the operands are promoted to a common type
// (integer, decimal, float, double). Throws XPathError: XPTY0004 (not numbers), FOAR0001 (an integer or decimal
// division by zero, idiv by zero), FOAR0002 (idiv of NaN, of an infinity, or past the integers), FORG0001.
Atomic Arithmetic(ArithOp op, const Atomic& a, const Atomic& b);

// -a and +a (an xs:untypedAtomic operand as xs:double). XPTY0004 for anything not numeric.
Atomic Negate(const Atomic& a);
Atomic UnaryPlus(const Atomic& a);

enum class CompareOp
{
	Eq,
	Ne,
	Lt,
	Le,
	Gt,
	Ge,
};

// a op b as eq, ne, lt, le, gt, ge do: xs:untypedAtomic as xs:string; numbers promoted to a common type (NaN is
// unequal to everything, itself included); strings and anyURIs by code point; booleans false < true; QNames
// eq and ne only. XPTY0004 for operands that do not compare.
bool ValueCompare(CompareOp op, const Atomic& a, const Atomic& b);

// One pair of a general comparison (=, !=, <, <=, >, >=): both xs:untypedAtomic as strings; one of them cast
// to xs:double when the other is numeric, else to the other's primitive type; then ValueCompare.
// resolver resolves the prefix of an untyped value compared with a QName.
bool GeneralComparePair(CompareOp op, const Atomic& a, const Atomic& b, const PrefixResolver* resolver = nullptr);

}	// namespace kx::xdm
