// The compiled form of an XPath expression: a tree of Expr, each of which evaluates itself. Internal to the
// library; CompileXPath (xpath/XPath.h) builds the tree. Chains of one operator are one node holding all the
// operands, so the tree is no deeper than the expression's nesting. The recursive functions stay thin (a
// level of nesting must cost little stack): work that needs locals goes into helpers out of line.
#pragma once

#include "xdm/Cast.h"
#include "xdm/Item.h"
#include "xdm/Operators.h"
#include "xpath/Context.h"
#include "xpath/Functions.h"
#include "xpath/SequenceTypes.h"

#include <cstdint>
#include <map>
#include <memory>
#include <optional>
#include <string>
#include <string_view>
#include <vector>

namespace kx::xpath
{

class Expr
{
public:
	explicit Expr(Place at) : at_(at) {}
	virtual ~Expr() = default;
	Expr(const Expr&) = delete;
	Expr& operator=(const Expr&) = delete;

	// The value. An error raised without a place gets this expression's.
	xdm::Sequence Evaluate(DynamicContext& dc) const;
	// The effective boolean value, likewise.
	bool Truth(DynamicContext& dc) const;

	Place At() const { return at_; }

protected:
	virtual xdm::Sequence DoEvaluate(DynamicContext& dc) const = 0;
	// By default the effective boolean value of DoEvaluate's value.
	virtual bool DoTruth(DynamicContext& dc) const;

	// Throws XPathError code at this expression's place.
	[[noreturn]] void Fail(const char* code, const std::string& message) const;

private:
	Place at_;
};

using ExprPtr = std::unique_ptr<Expr>;

// The statically known namespaces, kept for what resolves prefixes during evaluation (casts to xs:QName, an
// untyped value compared with a QName).
struct StaticNamespaces
{
	std::map<std::string, std::string> bindings;  // with xml
	std::string defaultElementNamespace;

	// A resolver that uses this object (which must outlive it): "" gives the default element namespace.
	xdm::PrefixResolver Resolver() const;
};
using NamespacesPtr = std::shared_ptr<const StaticNamespaces>;

// --- Helpers shared by the expression families. ---

// value's items atomized, appended to out.
void AtomizeInto(const xdm::Sequence& value, xdm::Sequence& out);

// The single atomic value value atomizes to; nothing for an empty sequence; XPTY0004 (naming what) for more
// than one.
std::optional<xdm::Atomic> AtomizeOptional(const xdm::Sequence& value, const char* what);

// Appends more to out (KXLM0001 when out would grow too long).
void AppendTo(xdm::Sequence& out, xdm::Sequence&& more, DynamicContext& dc);

// The items of input for which predicate holds, the focus moving along input (XPath 3.1 section 3.2.1: a
// singleton numeric value selects the item at that position, anything else is taken as a boolean).
xdm::Sequence FilterByPredicate(const xdm::Sequence& input, const Expr& predicate, DynamicContext& dc);

// --- The core expressions (ExprCore.cpp). ---

ExprPtr MakeLiteral(xdm::Atomic value, Place at);
ExprPtr MakeEmpty(Place at);
ExprPtr MakeContextItem(Place at);
ExprPtr MakeLocalVariable(uint32_t slot, Place at);
ExprPtr MakeExternalVariable(size_t index, Place at);
ExprPtr MakeSequence(std::vector<ExprPtr> items, Place at);
ExprPtr MakeIf(ExprPtr condition, ExprPtr then, ExprPtr otherwise, Place at);
ExprPtr MakeLogical(bool isAnd, std::vector<ExprPtr> operands, Place at);
ExprPtr MakeFor(uint32_t slot, ExprPtr sequence, ExprPtr body, Place at);
ExprPtr MakeLet(uint32_t slot, ExprPtr value, ExprPtr body, Place at);
ExprPtr MakeQuantified(bool every, uint32_t slot, ExprPtr sequence, ExprPtr test, Place at);
ExprPtr MakeRange(ExprPtr from, ExprPtr to, Place at);
// operands[0] ops[0] operands[1] ops[1] ...
ExprPtr MakeArithmetic(std::vector<ExprPtr> operands, std::vector<xdm::ArithOp> ops, Place at);
ExprPtr MakeUnary(bool negate, ExprPtr operand, Place at);
ExprPtr MakeConcat(std::vector<ExprPtr> operands, Place at);
ExprPtr MakeValueCompare(xdm::CompareOp op, ExprPtr left, ExprPtr right, Place at);
ExprPtr MakeGeneralCompare(xdm::CompareOp op, ExprPtr left, ExprPtr right, NamespacesPtr namespaces, Place at);
ExprPtr MakeSimpleMap(std::vector<ExprPtr> steps, Place at);
ExprPtr MakeFilter(ExprPtr base, std::vector<ExprPtr> predicates, Place at);

// --- Type expressions (ExprTypes.cpp). ---

// The target type of cast as / castable as (XPath 3.1 section 3.14.2).
struct CastTarget
{
	enum class Kind : uint8_t
	{
		Atomic,
		Numeric,  // xs:numeric: a number stays as it is, anything else is cast to its first member type, xs:double
		Error,	  // xs:error: no value
	};
	Kind kind = Kind::Atomic;
	xdm::Type type = xdm::Type::String;	 // Atomic
	bool allowEmpty = false;			 // written with '?'
};

ExprPtr MakeInstanceOf(ExprPtr operand, SeqTypeC type, Place at);
ExprPtr MakeTreatAs(ExprPtr operand, SeqTypeC type, Place at);
// cast as, or castable as.
ExprPtr MakeCast(ExprPtr operand, CastTarget target, NamespacesPtr namespaces, bool castable, Place at);

// --- Static function calls (ExprCall.cpp). ---

// A call of def (which must outlive the expression) with args, each converted to its parameter's type.
ExprPtr MakeFunctionCall(const FunctionDef& def, std::vector<ExprPtr> args, CallSite site, Place at);

}	// namespace kx::xpath
