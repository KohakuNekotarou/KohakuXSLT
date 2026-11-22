// Evaluating XPath expressions in tests: the value as DescribeSequence writes it, or the error's code.
#pragma once

#include "xpath/Context.h"

#include <functional>
#include <string>
#include <utility>
#include <vector>

namespace kxtest
{

struct EvalSetup
{
	std::string xml;  // when not empty: parsed, and its document node is the context item
	std::vector<std::pair<std::string, std::string>> namespaces;  // (prefix, URI) added to the static context
	std::string defaultElementNamespace;
	kx::xpath::Limits limits;
	bool cancelled = false;	 // the cancel flag is set before the evaluation starts
	std::function<void(const std::string&)> trace;
};

// The value of expression with no context item, or the code of the error it raised.
std::string Run(const std::string& expression);

// The value of expression with the document xml as the context item, or the error's code.
std::string RunOn(const std::string& xml, const std::string& expression);

std::string Run(const std::string& expression, const EvalSetup& setup);

// "<code> at <line>:<column>" of the error expression raises, or "no error".
std::string ErrorAt(const std::string& expression);

// text repeated count times.
std::string Repeat(const std::string& text, size_t count);

}	// namespace kxtest
