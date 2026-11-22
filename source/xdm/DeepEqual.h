// Comparing values for equality the way fn:deep-equal, fn:distinct-values and fn:index-of do (F&O 3.1
// section 14.2), with the Unicode codepoint collation.
#pragma once

#include "xdm/Item.h"

namespace kx::xdm
{

// a eq b (untyped atomic values as strings); with nanEqual, NaN is equal to NaN. Values eq cannot compare are
// not equal - false, never an error.
bool AtomicEqual(const Atomic& a, const Atomic& b, bool nanEqual);

// fn:deep-equal (F&O 3.1 section 14.2.3): the same length, and each pair of items deep-equal - atomic values by
// AtomicEqual with NaN equal to NaN, nodes by kind, name (namespace and local name), attributes (as a set),
// their element and text children in order (comments and processing instructions do not count), and text.
// Never recursive.
bool DeepEqual(const Sequence& a, const Sequence& b);

}	// namespace kx::xdm
