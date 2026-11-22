// instance of, treat as, castable as and cast as (XPath 3.1 sections 3.14.1 - 3.14.4).
#include "xpath/Expr.h"

#include "core/Error.h"
#include "xdm/Type.h"

#include <utility>
#include <variant>

namespace kx::xpath
{

namespace
{

class InstanceOf final : public Expr
{
public:
	InstanceOf(ExprPtr operand, SeqTypeC type, Place at) : Expr(at), operand_(std::move(operand)), type_(std::move(type)) {}

protected:
	xdm::Sequence DoEvaluate(DynamicContext& dc) const override { return {xdm::Atomic::FromBoolean(DoTruth(dc))}; }
	bool DoTruth(DynamicContext& dc) const override { return MatchesSequence(operand_->Evaluate(dc), type_); }

private:
	ExprPtr operand_;
	SeqTypeC type_;
};

class TreatAs final : public Expr
{
public:
	TreatAs(ExprPtr operand, SeqTypeC type, Place at) : Expr(at), operand_(std::move(operand)), type_(std::move(type)) {}

protected:
	xdm::Sequence DoEvaluate(DynamicContext& dc) const override
	{
		xdm::Sequence value = operand_->Evaluate(dc);
		if (!MatchesSequence(value, type_))
			Fail("XPDY0050", "the value does not match the type " + DescribeType(type_) + " of treat as");
		return value;
	}

private:
	ExprPtr operand_;
	SeqTypeC type_;
};

class Cast final : public Expr
{
public:
	Cast(ExprPtr operand, CastTarget target, NamespacesPtr namespaces, bool castable, Place at)
		: Expr(at), operand_(std::move(operand)), target_(target), namespaces_(std::move(namespaces)), resolver_(namespaces_->Resolver()),
		  castable_(castable)
	{
	}

protected:
	xdm::Sequence DoEvaluate(DynamicContext& dc) const override
	{
		if (castable_)
			return {xdm::Atomic::FromBoolean(DoTruth(dc))};
		xdm::Sequence atoms;
		AtomizeInto(operand_->Evaluate(dc), atoms);
		if (atoms.empty())
		{
			if (target_.allowEmpty)
				return {};
			Fail("XPTY0004", "cast as a type without '?' needs a value, not an empty sequence");
		}
		if (atoms.size() > 1)
			Fail("XPTY0004", "cast as needs one value, not " + std::to_string(atoms.size()));
		return {CastOne(std::get<xdm::Atomic>(atoms.front()))};
	}

	bool DoTruth(DynamicContext& dc) const override
	{
		if (!castable_)
			return Expr::DoTruth(dc);
		xdm::Sequence atoms;
		AtomizeInto(operand_->Evaluate(dc), atoms);
		if (atoms.empty())
			return target_.allowEmpty;
		if (atoms.size() > 1)
			return false;
		const xdm::Atomic& a = std::get<xdm::Atomic>(atoms.front());
		switch (target_.kind)
		{
		case CastTarget::Kind::Numeric:
			return xdm::IsNumeric(a.GetType()) || xdm::Castable(a, xdm::Type::Double, &resolver_);
		case CastTarget::Kind::Error:
			return false;
		default:
			return xdm::Castable(a, target_.type, &resolver_);
		}
	}

private:
	ExprPtr operand_;
	CastTarget target_;
	NamespacesPtr namespaces_;
	xdm::PrefixResolver resolver_;
	bool castable_;

	xdm::Atomic CastOne(const xdm::Atomic& a) const
	{
		switch (target_.kind)
		{
		case CastTarget::Kind::Numeric:
			return xdm::IsNumeric(a.GetType()) ? a : xdm::Cast(a, xdm::Type::Double, &resolver_);
		case CastTarget::Kind::Error:
			throw XPathError("FORG0001", "no value can be cast to xs:error", 0, 0);
		default:
			return xdm::Cast(a, target_.type, &resolver_);
		}
	}
};

}	// namespace

ExprPtr MakeInstanceOf(ExprPtr operand, SeqTypeC type, Place at)
{
	return std::make_unique<InstanceOf>(std::move(operand), std::move(type), at);
}

ExprPtr MakeTreatAs(ExprPtr operand, SeqTypeC type, Place at)
{
	return std::make_unique<TreatAs>(std::move(operand), std::move(type), at);
}

ExprPtr MakeCast(ExprPtr operand, CastTarget target, NamespacesPtr namespaces, bool castable, Place at)
{
	return std::make_unique<Cast>(std::move(operand), target, std::move(namespaces), castable, at);
}

}	// namespace kx::xpath
