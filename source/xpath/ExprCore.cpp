// The core expressions: literals, variables, the context item, sequences, conditionals, logic, for / let /
// some / every, ranges, arithmetic, string concatenation, comparisons, the simple map and filters.
#include "xpath/Expr.h"

#include "core/Error.h"
#include "xdm/Type.h"

#include <utility>
#include <variant>

namespace kx::xpath
{

// --- Expr ---

xdm::Sequence Expr::Evaluate(DynamicContext& dc) const
{
	try
	{
		return DoEvaluate(dc);
	}
	catch (XPathError& e)
	{
		if (e.line == 0)
		{
			e.line = at_.line;
			e.column = at_.column;
		}
		throw;
	}
}

bool Expr::Truth(DynamicContext& dc) const
{
	try
	{
		return DoTruth(dc);
	}
	catch (XPathError& e)
	{
		if (e.line == 0)
		{
			e.line = at_.line;
			e.column = at_.column;
		}
		throw;
	}
}

bool Expr::DoTruth(DynamicContext& dc) const
{
	return xdm::EffectiveBooleanValue(DoEvaluate(dc));
}

void Expr::Fail(const char* code, const std::string& message) const
{
	throw XPathError(code, message, at_.line, at_.column);
}

xdm::PrefixResolver StaticNamespaces::Resolver() const
{
	return [this](std::string_view prefix, std::string& uri) {
		if (prefix.empty())
		{
			uri = defaultElementNamespace;
			return true;
		}
		const auto it = bindings.find(std::string(prefix));
		if (it == bindings.end() || it->second.empty())
			return false;
		uri = it->second;
		return true;
	};
}

// --- Helpers ---

void AtomizeInto(const xdm::Sequence& value, xdm::Sequence& out)
{
	for (const xdm::Item& item : value)
		xdm::Atomize(item, out);
}

std::optional<xdm::Atomic> AtomizeOptional(const xdm::Sequence& value, const char* what)
{
	if (value.empty())
		return std::nullopt;
	xdm::Sequence atoms;
	AtomizeInto(value, atoms);
	if (atoms.empty())
		return std::nullopt;
	if (atoms.size() > 1)
		throw XPathError("XPTY0004", std::string(what) + " is a sequence of " + std::to_string(atoms.size()) + " items, not one", 0, 0);
	return std::get<xdm::Atomic>(std::move(atoms.front()));
}

void AppendTo(xdm::Sequence& out, xdm::Sequence&& more, DynamicContext& dc)
{
	if (more.empty())
		return;
	dc.CheckLength(out.size() + more.size());
	if (out.empty())
		out = std::move(more);
	else
		out.insert(out.end(), std::make_move_iterator(more.begin()), std::make_move_iterator(more.end()));
}

namespace
{

// The predicate truth value of one evaluation (XPath 3.1 section 3.2.1).
bool PredicateTruth(const xdm::Sequence& value, size_t position)
{
	if (value.size() == 1)
	{
		if (const xdm::Atomic* a = std::get_if<xdm::Atomic>(&value.front()))
		{
			if (xdm::IsNumeric(a->GetType()))
				return xdm::ValueCompare(xdm::CompareOp::Eq, *a, xdm::Atomic::FromInteger(kx::Integer(static_cast<int64_t>(position))));
		}
	}
	return xdm::EffectiveBooleanValue(value);
}

}	// namespace

xdm::Sequence FilterByPredicate(const xdm::Sequence& input, const Expr& predicate, DynamicContext& dc)
{
	xdm::Sequence out;
	const size_t size = input.size();
	for (size_t i = 0; i < size; ++i)
	{
		bool keep;
		{
			const DynamicContext::FocusScope focus(dc, input[i], i + 1, size);
			keep = PredicateTruth(predicate.Evaluate(dc), i + 1);
		}
		if (keep)
			out.push_back(input[i]);
		dc.Tick();
	}
	return out;
}

namespace
{

// --- Primaries ---

class Literal final : public Expr
{
public:
	Literal(xdm::Atomic value, Place at) : Expr(at), value_{std::move(value)} {}

protected:
	xdm::Sequence DoEvaluate(DynamicContext&) const override { return value_; }
	bool DoTruth(DynamicContext&) const override { return xdm::EffectiveBooleanValue(value_); }

private:
	xdm::Sequence value_;
};

class Empty final : public Expr
{
public:
	explicit Empty(Place at) : Expr(at) {}

protected:
	xdm::Sequence DoEvaluate(DynamicContext&) const override { return {}; }
	bool DoTruth(DynamicContext&) const override { return false; }
};

class ContextItem final : public Expr
{
public:
	explicit ContextItem(Place at) : Expr(at) {}

protected:
	xdm::Sequence DoEvaluate(DynamicContext& dc) const override { return {dc.ContextItem()}; }
};

class LocalVariable final : public Expr
{
public:
	LocalVariable(uint32_t slot, Place at) : Expr(at), slot_(slot) {}

protected:
	xdm::Sequence DoEvaluate(DynamicContext& dc) const override { return dc.Slot(slot_); }

private:
	uint32_t slot_;
};

class ExternalVariable final : public Expr
{
public:
	ExternalVariable(size_t index, Place at) : Expr(at), index_(index) {}

protected:
	xdm::Sequence DoEvaluate(DynamicContext& dc) const override
	{
		if (index_ >= dc.variables.size())
			Fail("XPDY0002", "an external variable has no value");
		return dc.variables[index_];
	}

private:
	size_t index_;
};

class SequenceExpr final : public Expr
{
public:
	SequenceExpr(std::vector<ExprPtr> items, Place at) : Expr(at), items_(std::move(items)) {}

protected:
	xdm::Sequence DoEvaluate(DynamicContext& dc) const override
	{
		xdm::Sequence out;
		for (const ExprPtr& item : items_)
			AppendTo(out, item->Evaluate(dc), dc);
		return out;
	}

private:
	std::vector<ExprPtr> items_;
};

// --- Conditionals and logic ---

class If final : public Expr
{
public:
	If(ExprPtr condition, ExprPtr then, ExprPtr otherwise, Place at)
		: Expr(at), condition_(std::move(condition)), then_(std::move(then)), else_(std::move(otherwise))
	{
	}

protected:
	xdm::Sequence DoEvaluate(DynamicContext& dc) const override
	{
		return condition_->Truth(dc) ? then_->Evaluate(dc) : else_->Evaluate(dc);
	}
	bool DoTruth(DynamicContext& dc) const override { return condition_->Truth(dc) ? then_->Truth(dc) : else_->Truth(dc); }

private:
	ExprPtr condition_;
	ExprPtr then_;
	ExprPtr else_;
};

// and / or, left to right, no further than the answer needs (XPath 3.1 section 3.8 allows either order).
class Logical final : public Expr
{
public:
	Logical(bool isAnd, std::vector<ExprPtr> operands, Place at) : Expr(at), isAnd_(isAnd), operands_(std::move(operands)) {}

protected:
	xdm::Sequence DoEvaluate(DynamicContext& dc) const override { return {xdm::Atomic::FromBoolean(DoTruth(dc))}; }
	bool DoTruth(DynamicContext& dc) const override
	{
		for (const ExprPtr& operand : operands_)
		{
			if (operand->Truth(dc) != isAnd_)
				return !isAnd_;
		}
		return isAnd_;
	}

private:
	bool isAnd_;
	std::vector<ExprPtr> operands_;
};

// --- Bindings ---

class For final : public Expr
{
public:
	For(uint32_t slot, ExprPtr sequence, ExprPtr body, Place at)
		: Expr(at), slot_(slot), sequence_(std::move(sequence)), body_(std::move(body))
	{
	}

protected:
	xdm::Sequence DoEvaluate(DynamicContext& dc) const override
	{
		const xdm::Sequence input = sequence_->Evaluate(dc);
		xdm::Sequence out;
		for (const xdm::Item& item : input)
		{
			dc.Slot(slot_).assign(1, item);
			AppendTo(out, body_->Evaluate(dc), dc);
			dc.Tick();
		}
		return out;
	}

private:
	uint32_t slot_;
	ExprPtr sequence_;
	ExprPtr body_;
};

class Let final : public Expr
{
public:
	Let(uint32_t slot, ExprPtr value, ExprPtr body, Place at) : Expr(at), slot_(slot), value_(std::move(value)), body_(std::move(body)) {}

protected:
	xdm::Sequence DoEvaluate(DynamicContext& dc) const override
	{
		dc.Slot(slot_) = value_->Evaluate(dc);
		return body_->Evaluate(dc);
	}
	bool DoTruth(DynamicContext& dc) const override
	{
		dc.Slot(slot_) = value_->Evaluate(dc);
		return body_->Truth(dc);
	}

private:
	uint32_t slot_;
	ExprPtr value_;
	ExprPtr body_;
};

class Quantified final : public Expr
{
public:
	Quantified(bool every, uint32_t slot, ExprPtr sequence, ExprPtr test, Place at)
		: Expr(at), every_(every), slot_(slot), sequence_(std::move(sequence)), test_(std::move(test))
	{
	}

protected:
	xdm::Sequence DoEvaluate(DynamicContext& dc) const override { return {xdm::Atomic::FromBoolean(DoTruth(dc))}; }
	bool DoTruth(DynamicContext& dc) const override
	{
		const xdm::Sequence input = sequence_->Evaluate(dc);
		for (const xdm::Item& item : input)
		{
			dc.Slot(slot_).assign(1, item);
			if (test_->Truth(dc) != every_)
				return !every_;
			dc.Tick();
		}
		return every_;
	}

private:
	bool every_;
	uint32_t slot_;
	ExprPtr sequence_;
	ExprPtr test_;
};

// --- Ranges, arithmetic, concatenation ---

// An operand of "to" as an xs:integer?: untyped values are cast, other values must be integers (XPath 3.1
// section 3.4.1, the function conversion rules for xs:integer?).
std::optional<kx::Integer> RangeOperand(const xdm::Sequence& value)
{
	std::optional<xdm::Atomic> a = AtomizeOptional(value, "an operand of 'to'");
	if (!a)
		return std::nullopt;
	if (a->GetType() == xdm::Type::UntypedAtomic)
		a = xdm::Cast(*a, xdm::Type::Integer, nullptr);
	if (!xdm::IsSubtype(a->GetType(), xdm::Type::Integer))
		throw XPathError("XPTY0004", std::string("an operand of 'to' is an xs:") + xdm::LocalName(a->GetType()) + ", not an xs:integer", 0, 0);
	return a->AsInteger();
}

class Range final : public Expr
{
public:
	Range(ExprPtr from, ExprPtr to, Place at) : Expr(at), from_(std::move(from)), to_(std::move(to)) {}

protected:
	xdm::Sequence DoEvaluate(DynamicContext& dc) const override
	{
		const std::optional<kx::Integer> from = RangeOperand(from_->Evaluate(dc));
		if (!from)
			return {};
		const std::optional<kx::Integer> to = RangeOperand(to_->Evaluate(dc));
		if (!to || *from > *to)
			return {};
		return Expand(*from, *to, dc);
	}

private:
	ExprPtr from_;
	ExprPtr to_;

	static xdm::Sequence Expand(const kx::Integer& from, const kx::Integer& to, DynamicContext& dc)
	{
		const kx::Integer count = to - from + kx::Integer(1);
		if (!count.FitsInt64() || static_cast<uint64_t>(count.ToInt64()) > dc.limits.maxSequenceLength)
		{
			throw XPathError("KXLM0001",
							 "a sequence of " + count.ToString() + " items is longer than the limit of " +
								 std::to_string(dc.limits.maxSequenceLength),
							 0, 0);
		}
		xdm::Sequence out;
		out.reserve(static_cast<size_t>(count.ToInt64()));
		kx::Integer i = from;
		for (;;)
		{
			out.push_back(xdm::Atomic::FromInteger(i));
			if (i == to)
				break;
			i = i + kx::Integer(1);
			dc.Tick();
		}
		return out;
	}
};

class Arithmetic final : public Expr
{
public:
	Arithmetic(std::vector<ExprPtr> operands, std::vector<xdm::ArithOp> ops, Place at)
		: Expr(at), operands_(std::move(operands)), ops_(std::move(ops))
	{
	}

protected:
	xdm::Sequence DoEvaluate(DynamicContext& dc) const override
	{
		std::optional<xdm::Atomic> acc = AtomizeOptional(operands_[0]->Evaluate(dc), "an operand of an arithmetic operator");
		for (size_t i = 1; acc && i < operands_.size(); ++i)
		{
			const std::optional<xdm::Atomic> next = AtomizeOptional(operands_[i]->Evaluate(dc), "an operand of an arithmetic operator");
			if (!next)
				return {};
			acc = xdm::Arithmetic(ops_[i - 1], *acc, *next);
		}
		if (!acc)
			return {};
		return {std::move(*acc)};
	}

private:
	std::vector<ExprPtr> operands_;
	std::vector<xdm::ArithOp> ops_;
};

class Unary final : public Expr
{
public:
	Unary(bool negate, ExprPtr operand, Place at) : Expr(at), negate_(negate), operand_(std::move(operand)) {}

protected:
	xdm::Sequence DoEvaluate(DynamicContext& dc) const override
	{
		const std::optional<xdm::Atomic> a = AtomizeOptional(operand_->Evaluate(dc), "the operand of a unary operator");
		if (!a)
			return {};
		return {negate_ ? xdm::Negate(*a) : xdm::UnaryPlus(*a)};
	}

private:
	bool negate_;
	ExprPtr operand_;
};

// a || b || ... : fn:concat (XPath 3.1 section 3.6).
class Concat final : public Expr
{
public:
	Concat(std::vector<ExprPtr> operands, Place at) : Expr(at), operands_(std::move(operands)) {}

protected:
	xdm::Sequence DoEvaluate(DynamicContext& dc) const override
	{
		std::string out;
		for (const ExprPtr& operand : operands_)
		{
			const std::optional<xdm::Atomic> a = AtomizeOptional(operand->Evaluate(dc), "an operand of '||'");
			if (a)
				out += xdm::StringValue(*a);
		}
		return {xdm::Atomic::FromString(std::move(out))};
	}

private:
	std::vector<ExprPtr> operands_;
};

// --- Comparisons ---

class ValueComparison final : public Expr
{
public:
	ValueComparison(xdm::CompareOp op, ExprPtr left, ExprPtr right, Place at)
		: Expr(at), op_(op), left_(std::move(left)), right_(std::move(right))
	{
	}

protected:
	xdm::Sequence DoEvaluate(DynamicContext& dc) const override
	{
		const std::optional<xdm::Atomic> a = AtomizeOptional(left_->Evaluate(dc), "an operand of a value comparison");
		if (!a)
			return {};
		const std::optional<xdm::Atomic> b = AtomizeOptional(right_->Evaluate(dc), "an operand of a value comparison");
		if (!b)
			return {};
		return {xdm::Atomic::FromBoolean(xdm::ValueCompare(op_, *a, *b))};
	}

private:
	xdm::CompareOp op_;
	ExprPtr left_;
	ExprPtr right_;
};

// Existential: true when some pair of the atomized operands compares true (XPath 3.1 section 3.7.2).
class GeneralComparison final : public Expr
{
public:
	GeneralComparison(xdm::CompareOp op, ExprPtr left, ExprPtr right, NamespacesPtr namespaces, Place at)
		: Expr(at), op_(op), left_(std::move(left)), right_(std::move(right)), namespaces_(std::move(namespaces)),
		  resolver_(namespaces_->Resolver())
	{
	}

protected:
	xdm::Sequence DoEvaluate(DynamicContext& dc) const override { return {xdm::Atomic::FromBoolean(DoTruth(dc))}; }
	bool DoTruth(DynamicContext& dc) const override
	{
		xdm::Sequence a;
		AtomizeInto(left_->Evaluate(dc), a);
		if (a.empty())
			return false;
		xdm::Sequence b;
		AtomizeInto(right_->Evaluate(dc), b);
		for (const xdm::Item& x : a)
		{
			for (const xdm::Item& y : b)
			{
				if (xdm::GeneralComparePair(op_, std::get<xdm::Atomic>(x), std::get<xdm::Atomic>(y), &resolver_))
					return true;
				dc.Tick();
			}
		}
		return false;
	}

private:
	xdm::CompareOp op_;
	ExprPtr left_;
	ExprPtr right_;
	NamespacesPtr namespaces_;
	xdm::PrefixResolver resolver_;
};

// --- The simple map and filters ---

class SimpleMap final : public Expr
{
public:
	SimpleMap(std::vector<ExprPtr> steps, Place at) : Expr(at), steps_(std::move(steps)) {}

protected:
	xdm::Sequence DoEvaluate(DynamicContext& dc) const override
	{
		xdm::Sequence current = steps_[0]->Evaluate(dc);
		for (size_t s = 1; s < steps_.size(); ++s)
			current = MapStep(current, *steps_[s], dc);
		return current;
	}

private:
	std::vector<ExprPtr> steps_;

	static xdm::Sequence MapStep(const xdm::Sequence& input, const Expr& step, DynamicContext& dc)
	{
		xdm::Sequence out;
		const size_t size = input.size();
		for (size_t i = 0; i < size; ++i)
		{
			const DynamicContext::FocusScope focus(dc, input[i], i + 1, size);
			AppendTo(out, step.Evaluate(dc), dc);
			dc.Tick();
		}
		return out;
	}
};

class Filter final : public Expr
{
public:
	Filter(ExprPtr base, std::vector<ExprPtr> predicates, Place at) : Expr(at), base_(std::move(base)), predicates_(std::move(predicates)) {}

protected:
	xdm::Sequence DoEvaluate(DynamicContext& dc) const override
	{
		xdm::Sequence current = base_->Evaluate(dc);
		for (const ExprPtr& predicate : predicates_)
			current = FilterByPredicate(current, *predicate, dc);
		return current;
	}

private:
	ExprPtr base_;
	std::vector<ExprPtr> predicates_;
};

}	// namespace

ExprPtr MakeLiteral(xdm::Atomic value, Place at)
{
	return std::make_unique<Literal>(std::move(value), at);
}

ExprPtr MakeEmpty(Place at)
{
	return std::make_unique<Empty>(at);
}

ExprPtr MakeContextItem(Place at)
{
	return std::make_unique<ContextItem>(at);
}

ExprPtr MakeLocalVariable(uint32_t slot, Place at)
{
	return std::make_unique<LocalVariable>(slot, at);
}

ExprPtr MakeExternalVariable(size_t index, Place at)
{
	return std::make_unique<ExternalVariable>(index, at);
}

ExprPtr MakeSequence(std::vector<ExprPtr> items, Place at)
{
	return std::make_unique<SequenceExpr>(std::move(items), at);
}

ExprPtr MakeIf(ExprPtr condition, ExprPtr then, ExprPtr otherwise, Place at)
{
	return std::make_unique<If>(std::move(condition), std::move(then), std::move(otherwise), at);
}

ExprPtr MakeLogical(bool isAnd, std::vector<ExprPtr> operands, Place at)
{
	return std::make_unique<Logical>(isAnd, std::move(operands), at);
}

ExprPtr MakeFor(uint32_t slot, ExprPtr sequence, ExprPtr body, Place at)
{
	return std::make_unique<For>(slot, std::move(sequence), std::move(body), at);
}

ExprPtr MakeLet(uint32_t slot, ExprPtr value, ExprPtr body, Place at)
{
	return std::make_unique<Let>(slot, std::move(value), std::move(body), at);
}

ExprPtr MakeQuantified(bool every, uint32_t slot, ExprPtr sequence, ExprPtr test, Place at)
{
	return std::make_unique<Quantified>(every, slot, std::move(sequence), std::move(test), at);
}

ExprPtr MakeRange(ExprPtr from, ExprPtr to, Place at)
{
	return std::make_unique<Range>(std::move(from), std::move(to), at);
}

ExprPtr MakeArithmetic(std::vector<ExprPtr> operands, std::vector<xdm::ArithOp> ops, Place at)
{
	return std::make_unique<Arithmetic>(std::move(operands), std::move(ops), at);
}

ExprPtr MakeUnary(bool negate, ExprPtr operand, Place at)
{
	return std::make_unique<Unary>(negate, std::move(operand), at);
}

ExprPtr MakeConcat(std::vector<ExprPtr> operands, Place at)
{
	return std::make_unique<Concat>(std::move(operands), at);
}

ExprPtr MakeValueCompare(xdm::CompareOp op, ExprPtr left, ExprPtr right, Place at)
{
	return std::make_unique<ValueComparison>(op, std::move(left), std::move(right), at);
}

ExprPtr MakeGeneralCompare(xdm::CompareOp op, ExprPtr left, ExprPtr right, NamespacesPtr namespaces, Place at)
{
	return std::make_unique<GeneralComparison>(op, std::move(left), std::move(right), std::move(namespaces), at);
}

ExprPtr MakeSimpleMap(std::vector<ExprPtr> steps, Place at)
{
	return std::make_unique<SimpleMap>(std::move(steps), at);
}

ExprPtr MakeFilter(ExprPtr base, std::vector<ExprPtr> predicates, Place at)
{
	return std::make_unique<Filter>(std::move(base), std::move(predicates), at);
}

}	// namespace kx::xpath
