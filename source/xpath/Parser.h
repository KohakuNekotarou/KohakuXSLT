// The XPath 3.1 parser: an expression's text to its syntax tree (XPath 3.1 Appendix A.1).
#pragma once

#include "xpath/Ast.h"

#include <cstddef>
#include <memory>
#include <string_view>

namespace kx::xpath
{

// How deeply expressions may stand inside one another (in parentheses, arguments, predicates,
// constructors, and the bodies of if, for, let, some and every). Deeper is XPST0003, not a crash.
// A level costs the parser up to about 2KB of stack, so the limit needs under 512KB, half of a usual
// 1MB thread stack (the deepest expression in the W3C test suite nests 13 levels).
constexpr size_t kMaxNesting = 256;

// Throws XPathError (XPST0003) when the expression is not XPath 3.1.
std::unique_ptr<Ast> ParseXPath(std::string_view expression);

}	// namespace kx::xpath
