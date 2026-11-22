// Static function calls (XPath 3.1 section 3.1.5): the arguments evaluated, converted by the function
// conversion rules, and handed to the function.
#include "xpath/Expr.h"

#include <utility>

namespace kx::xpath
{

namespace
{

class FunctionCall final : public Expr
{
public:
	FunctionCall(const FunctionDef& def, std::vector<ExprPtr> args, CallSite site, Place at)
		: Expr(at), def_(def), args_(std::move(args)), site_(std::move(site))
	{
	}

protected:
	xdm::Sequence DoEvaluate(DynamicContext& dc) const override
	{
		std::vector<xdm::Sequence> values = Arguments(dc);
		CallContext call{dc, site_};
		return def_.impl(call, values);
	}

private:
	const FunctionDef& def_;
	std::vector<ExprPtr> args_;
	CallSite site_;

	std::vector<xdm::Sequence> Arguments(DynamicContext& dc) const
	{
		std::vector<xdm::Sequence> values;
		values.reserve(args_.size());
		for (size_t i = 0; i < args_.size(); ++i)
		{
			const SeqTypeC& type = i < def_.params.size() ? def_.params[i] : def_.params.back();
			values.push_back(CoerceArgument(args_[i]->Evaluate(dc), type));
		}
		return values;
	}
};

}	// namespace

ExprPtr MakeFunctionCall(const FunctionDef& def, std::vector<ExprPtr> args, CallSite site, Place at)
{
	return std::make_unique<FunctionCall>(def, std::move(args), std::move(site), at);
}

}	// namespace kx::xpath
