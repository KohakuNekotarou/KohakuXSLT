// Casting atomic values (F&O 3.1 section 19) among the types of xdm::Type.
#pragma once

#include "xdm/Item.h"

#include <functional>
#include <string>
#include <string_view>

namespace kx::xdm
{

// The namespace URI bound to prefix in the static context ("" asks for the default element namespace);
// false when the prefix is not bound.
using PrefixResolver = std::function<bool(std::string_view prefix, std::string& uri)>;

// value cast as target. Throws XPathError: FORG0001 (not a value of the target type), FOCA0002 (NaN or an
// infinity to xs:decimal or xs:integer), XPTY0004 (no cast between the two types), FONS0004 (a QName's prefix
// is not bound), XPST0080 (the target is xs:anyAtomicType or xs:NOTATION).
Atomic Cast(const Atomic& value, Type target, const PrefixResolver* resolver);

// Whether Cast would succeed. Still throws XPST0080 for a target nothing can be cast to.
bool Castable(const Atomic& value, Type target, const PrefixResolver* resolver);

// Whether some value of type from can be cast to type to (F&O 3.1 section 19.1's table).
bool IsCastAllowed(Type from, Type to);

}	// namespace kx::xdm
