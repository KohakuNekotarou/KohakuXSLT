#include "XPathHelpers.h"

#include "core/Error.h"
#include "tree/TreeBuilder.h"
#include "xml/NamePool.h"
#include "xpath/Describe.h"
#include "xpath/XPath.h"

#include <atomic>
#include <memory>

namespace kxtest
{

namespace
{

// Compiles and evaluates; the value described, or throws what compiling or evaluating threw.
std::string Evaluate(const std::string& expression, const EvalSetup& setup)
{
	kx::NamePool pool;
	std::shared_ptr<kx::Document> doc;
	if (!setup.xml.empty())
		doc = kx::ParseDocument(setup.xml, kx::ParseOptions(), pool);
	kx::xpath::StaticContext sc;
	for (const auto& binding : setup.namespaces)
		sc.namespaces[binding.first] = binding.second;
	sc.defaultElementNamespace = setup.defaultElementNamespace;
	const std::shared_ptr<const kx::xpath::CompiledXPath> compiled = kx::xpath::CompileXPath(expression, sc, pool);
	kx::xpath::DynamicContext dc;
	if (doc)
		dc.SetContextItem(doc->Root());
	dc.limits = setup.limits;
	std::atomic<bool> cancel{setup.cancelled};
	if (setup.cancelled)
		dc.limits.cancel = &cancel;
	dc.trace = setup.trace;
	return kx::xpath::DescribeSequence(kx::xpath::Evaluate(*compiled, dc));
}

}	// namespace

std::string Run(const std::string& expression)
{
	return Run(expression, EvalSetup());
}

std::string RunOn(const std::string& xml, const std::string& expression)
{
	EvalSetup setup;
	setup.xml = xml;
	return Run(expression, setup);
}

std::string Run(const std::string& expression, const EvalSetup& setup)
{
	try
	{
		return Evaluate(expression, setup);
	}
	catch (const kx::XPathError& e)
	{
		return e.code;
	}
}

std::string ErrorAt(const std::string& expression)
{
	try
	{
		Evaluate(expression, EvalSetup());
		return "no error";
	}
	catch (const kx::XPathError& e)
	{
		return e.code + " at " + std::to_string(e.line) + ":" + std::to_string(e.column);
	}
}

std::string Repeat(const std::string& text, size_t count)
{
	std::string out;
	out.reserve(text.size() * count);
	for (size_t i = 0; i < count; ++i)
		out += text;
	return out;
}

}	// namespace kxtest
