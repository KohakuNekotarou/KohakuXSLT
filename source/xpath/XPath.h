// Compiling an XPath 3.1 expression against a static context, and evaluating it.
#pragma once

#include "xml/NamePool.h"
#include "xpath/Context.h"

#include <memory>
#include <string_view>

namespace kx::xpath
{

class Expr;

// An expression compiled against a static context: immutable, so one may be evaluated any number of times,
// and in several dynamic contexts at once.
class CompiledXPath
{
public:
	CompiledXPath(std::unique_ptr<Expr> root, uint32_t slotCount, size_t externalCount);
	~CompiledXPath();
	CompiledXPath(const CompiledXPath&) = delete;
	CompiledXPath& operator=(const CompiledXPath&) = delete;

	const Expr& Root() const { return *root_; }
	uint32_t SlotCount() const { return slotCount_; }
	size_t ExternalCount() const { return externalCount_; }

private:
	std::unique_ptr<Expr> root_;
	uint32_t slotCount_;
	size_t externalCount_;
};

// Parses text and compiles it. Names in the expression are interned in pool, which must be the pool the
// documents it will see were built with. Throws XPathError for an expression that is not XPath 3.1, or that is
// not right in sc (XPST0008, XPST0081, XPST0017, ...), and KXNI0001 for what this version does not do yet.
std::shared_ptr<const CompiledXPath> CompileXPath(std::string_view text, const StaticContext& sc, NamePool& pool);

// The value of expr in dc. Throws XPathError; an error that names no place gets the place of the innermost
// expression being evaluated.
xdm::Sequence Evaluate(const CompiledXPath& expr, DynamicContext& dc);

}	// namespace kx::xpath
