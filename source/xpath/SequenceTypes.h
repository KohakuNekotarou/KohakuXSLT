// Sequence types resolved against a static context, matching values against them (XPath 3.1 section 2.5.5),
// and the function conversion rules (section 3.1.5.2).
#pragma once

#include "xdm/Item.h"
#include "xdm/Type.h"
#include "xpath/Ast.h"
#include "xpath/Context.h"
#include "xpath/NodeTest.h"

#include <cstdint>
#include <string>
#include <string_view>

namespace kx::xpath
{

struct ItemTypeC
{
	enum class Kind : uint8_t
	{
		AnyItem,  // item()
		Atomic,	  // an atomic type (xs:anyAtomicType included)
		Numeric,  // xs:numeric: xs:double, xs:float, xs:decimal and the types derived from them
		Error,	  // xs:error: no values
		Node,	  // a kind test
		// Function, map and array tests. No item of this version is one (they come in M1d), so they match nothing.
		AnyFunction,
		Function,
		AnyMap,
		Map,
		AnyArray,
		Array,
	};
	Kind kind = Kind::AnyItem;
	xdm::Type atomic = xdm::Type::AnyAtomic;  // Atomic
	NodeTestC node;							  // Node
};

struct SeqTypeC
{
	bool emptySequence = false;	 // empty-sequence()
	ItemTypeC item;
	char occurrence = 0;  // 0 (exactly one), '?', '*' or '+'
};

// Atomic types of the specifications this version does not have yet (dates, durations, the binary types):
// naming one is KXNI0001, not XPST0051.
bool IsPendingAtomicType(std::string_view local);

// The list types xs:NMTOKENS, xs:IDREFS and xs:ENTITIES: a cast may target one (not yet: KXNI0001), a
// sequence type may not (XPST0051).
bool IsListType(std::string_view local);

// Whether XSD 1.1 or XPath 3.1 defines a type of this name in the xs namespace.
bool IsKnownXsTypeName(std::string_view local);

// The type ast writes, resolved in sc. Throws XPathError at at: XPST0051 (a name that is not a generalized atomic
// type: unknown, a list type, xs:anyType ...), XPST0081, XPST0008, XQST0070, and KXNI0001 for an atomic type of
// the specifications this version does not have yet (dates, durations, binary types).
SeqTypeC ResolveSequenceType(const SequenceType& ast, const StaticContext& sc, NamePool& pool, Place at);

// A sequence type written as text ("xs:integer?", "element()*"), resolved in sc.
SeqTypeC ParseResolvedSequenceType(std::string_view text, const StaticContext& sc, NamePool& pool);

bool MatchesItem(const xdm::Item& item, const ItemTypeC& type);
bool MatchesSequence(const xdm::Sequence& value, const SeqTypeC& type);

// value converted to expected by the function conversion rules (no XPath 1.0 compatibility): for an atomic
// expected type it is atomized, an untyped value cast to the expected type (to xs:double for xs:numeric;
// XPTY0117 for a namespace-sensitive type), numbers promoted (integer and decimal to float and double, float to
// double) and URIs to strings. XPTY0004 when the result does not match; a failed cast's own error (FORG0001).
xdm::Sequence CoerceArgument(xdm::Sequence value, const SeqTypeC& expected);

// The type as XPath writes it, near enough for messages: "xs:integer?", "element()*", "item()".
std::string DescribeType(const SeqTypeC& type);

}	// namespace kx::xpath
