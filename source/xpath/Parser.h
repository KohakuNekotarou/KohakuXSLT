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
// A level costs the parser up to about 1.3KB of stack, so the limit needs about a third of a usual 1MB
// thread stack (a test parses at the limit on 512KB; the deepest expression in the W3C test suite nests
// 13 levels). Keep the recursive functions thin: leaf work goes out of line, names are taken in place.
constexpr size_t kMaxNesting = 256;

// Throws XPathError (XPST0003) when the expression is not XPath 3.1.
std::unique_ptr<Ast> ParseXPath(std::string_view expression);

// A SequenceType on its own ("xs:integer?", "element(a)*"); XPST0003 when text is not one.
std::unique_ptr<SequenceType> ParseSequenceType(std::string_view text);

}	// namespace kx::xpath
