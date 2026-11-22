#include "suites/Qt3Run.h"

#include "core/Error.h"
#include "host/Files.h"
#include "host/Thread.h"
#include "serialize/XmlSerializer.h"
#include "suites/Qt3.h"
#include "suites/SuiteXml.h"
#include "tree/Axis.h"
#include "tree/TreeBuilder.h"
#include "xdm/DeepEqual.h"
#include "xdm/Type.h"
#include "xpath/Describe.h"
#include "xpath/SequenceTypes.h"
#include "xpath/XPath.h"

#include <algorithm>
#include <chrono>
#include <cstdio>
#include <exception>
#include <filesystem>
#include <map>
#include <memory>
#include <new>
#include <optional>
#include <utility>
#include <variant>
#include <vector>

namespace kx::suites
{

namespace
{

// The stack an evaluation runs on (the parser's nesting limit needs far less; this leaves room).
constexpr size_t kCaseStack = 64 * 1024 * 1024;

std::string Trim(std::string_view s)
{
	const size_t b = s.find_first_not_of(" \t\r\n");
	if (b == std::string_view::npos)
		return std::string();
	const size_t e = s.find_last_not_of(" \t\r\n");
	return std::string(s.substr(b, e - b + 1));
}

// fn:normalize-space: XML white space collapsed to single spaces and trimmed.
std::string CollapseSpace(std::string_view s)
{
	std::string out;
	bool space = false;
	for (const char c : s)
	{
		if (c == ' ' || c == '\t' || c == '\r' || c == '\n')
		{
			space = !out.empty();
			continue;
		}
		if (space)
			out += ' ';
		space = false;
		out += c;
	}
	return out;
}

// Tabs and line ends made spaces, for a TSV field.
std::string Field(std::string s)
{
	for (char& c : s)
	{
		if (c == '\t' || c == '\n' || c == '\r')
			c = ' ';
	}
	return s;
}

bool IsTrueAttribute(const NodeRef& element, std::string_view name)
{
	const std::string v = Trim(Attribute(element, name));
	return v == "true" || v == "1";
}

// The library's own errors: not built yet (KXNI), a limit (KXLM), and C++ exceptions.
bool IsOwnError(const std::string& code)
{
	return code.compare(0, 2, "KX") == 0 || code == "EXCEPTION";
}

std::string FileUri(const std::filesystem::path& path)
{
	std::string s = path.generic_u8string();
	return "file:///" + s;
}

// --- Dependencies ---

// Whether this processor has the feature, language, version ... a dependency names.
bool Has(const std::string& type, const std::string& value)
{
	if (type == "feature")
		return value == "namespace-axis" || value == "higherOrderFunctions" || value == "infoset-dtd" || value == "arbitraryPrecisionDecimal";
	if (type == "xsd-version")
		return value == "1.1";
	if (type == "xml-version")
		return value.compare(0, 3, "1.0") == 0;
	if (type == "language" || type == "default-language")
		return value == "en";
	return false;
}

// "" when the dependency is satisfied, else what is missing.
std::string Unsatisfied(const NodeRef& dependency)
{
	const std::string type = Attribute(dependency, "type");
	if (type == "spec")
		return std::string();
	const std::string value = Trim(Attribute(dependency, "value"));
	const bool wanted = Trim(Attribute(dependency, "satisfied")) != "false";
	if (Has(type, value) == wanted)
		return std::string();
	return "dependency " + type + "=" + value + (wanted ? "" : " (absent)");
}

// --- Environments ---

struct Environment
{
	std::string unusable;  // why this processor does not provide it ("" when it does): the case is n/a
	std::string failed;	   // why evaluating a part of it failed ("" when it did not): the case fails
	std::map<std::string, std::string> namespaces;
	std::string baseUri;
	std::optional<xdm::Item> contextItem;
	std::vector<xdm::QNameValue> variableNames;
	std::vector<xdm::Sequence> variableValues;
	std::vector<std::shared_ptr<Document>> documents;  // the sources, kept alive
};
using EnvPtr = std::shared_ptr<const Environment>;

// The value of text evaluated in env (its namespaces, variables and context item); result, when given, is
// bound to $result. Throws what compiling or evaluating throws.
xdm::Sequence EvaluateIn(const Environment& env, const std::string& text, NamePool& pool, const Qt3RunOptions& options,
						 const xdm::Sequence* result)
{
	xpath::StaticContext sc;
	for (const auto& binding : env.namespaces)
		sc.namespaces[binding.first] = binding.second;
	sc.baseUri = env.baseUri;
	sc.variables = env.variableNames;
	xpath::DynamicContext dc;
	dc.variables = env.variableValues;
	if (result != nullptr)
	{
		sc.variables.push_back(xdm::QNameValue{std::string(), std::string(), "result"});
		dc.variables.push_back(*result);
	}
	if (env.contextItem)
		dc.SetContextItem(*env.contextItem);
	dc.limits.timeLimitMs = options.timeLimitMs;
	dc.limits.maxSequenceLength = options.maxSequenceLength;
	const std::shared_ptr<const xpath::CompiledXPath> compiled = xpath::CompileXPath(text, sc, pool);
	return xpath::Evaluate(*compiled, dc);
}

// The environment an <environment> element describes; folder: where its files are.
EnvPtr BuildEnvironment(const NodeRef& element, const std::filesystem::path& folder, NamePool& pool, const Qt3RunOptions& options)
{
	auto env = std::make_shared<Environment>();
	env->baseUri = FileUri(folder / "catalog.xml");
	std::vector<NodeRef> params;
	NodeRef contextItem;
	bool hasContextItem = false;
	for (const NodeRef& child : ChildElements(element))
	{
		const std::string_view tag = LocalName(child);
		if (tag == "namespace")
		{
			env->namespaces[Attribute(child, "prefix")] = Attribute(child, "uri");
		}
		else if (tag == "static-base-uri")
		{
			const std::string uri = Attribute(child, "uri");
			env->baseUri = uri == "#UNDEFINED" ? std::string() : uri;
		}
		else if (tag == "source")
		{
			const std::string validation = Trim(Attribute(child, "validation"));
			if (!validation.empty() && validation != "skip")
			{
				env->unusable = "schema validation of a source";
				return env;
			}
			std::string error;
			const std::shared_ptr<Document> doc = Load((folder / std::filesystem::u8path(Attribute(child, "file"))).u8string(), pool, error);
			if (!doc)
			{
				env->unusable = "source not read: " + error;
				return env;
			}
			env->documents.push_back(doc);
			const std::string role = Trim(Attribute(child, "role"));
			if (role == ".")
				env->contextItem = doc->Root();
			else if (role.size() > 1 && role[0] == '$')
			{
				env->variableNames.push_back(xdm::QNameValue{std::string(), std::string(), role.substr(1)});
				env->variableValues.push_back(xdm::Sequence{doc->Root()});
			}
		}
		else if (tag == "param")
		{
			params.push_back(child);
		}
		else if (tag == "context-item")
		{
			contextItem = child;
			hasContextItem = true;
		}
		else if (tag == "collation")
		{
			if (Trim(Attribute(child, "uri")) != xpath::kCodepointCollation)
			{
				env->unusable = "collation " + Attribute(child, "uri");
				return env;
			}
		}
		else if (tag == "schema" || tag == "decimal-format" || tag == "resource" || tag == "collection" || tag == "function-library")
		{
			env->unusable = std::string("environment ") + std::string(tag);
			return env;
		}
	}
	try
	{
		for (const NodeRef& param : params)
		{
			xdm::Sequence value = EvaluateIn(*env, Attribute(param, "select"), pool, options, nullptr);
			const std::string as = Trim(Attribute(param, "as"));
			if (!as.empty())
			{
				xpath::StaticContext sc;
				for (const auto& binding : env->namespaces)
					sc.namespaces[binding.first] = binding.second;
				value = xpath::CoerceArgument(std::move(value), xpath::ParseResolvedSequenceType(as, sc, pool));
			}
			std::string name = Trim(Attribute(param, "name"));
			std::string uri;
			const size_t colon = name.find(':');
			if (colon != std::string::npos)
			{
				const auto it = env->namespaces.find(name.substr(0, colon));
				uri = it != env->namespaces.end() ? it->second : std::string();
				name = name.substr(colon + 1);
			}
			env->variableNames.push_back(xdm::QNameValue{std::string(), uri, name});
			env->variableValues.push_back(std::move(value));
		}
		if (hasContextItem)
		{
			const xdm::Sequence value = EvaluateIn(*env, Attribute(contextItem, "select"), pool, options, nullptr);
			if (value.size() == 1)
				env->contextItem = value.front();
		}
	}
	catch (const XPathError& e)
	{
		env->failed = "environment: " + e.code + ": " + e.what();
	}
	return env;
}

// --- Running a case ---

struct Outcome
{
	bool error = false;
	std::string code;
	std::string message;  // without the code and the place
	std::string place;	  // "<line>:<column>", or ""
	xdm::Sequence value;

	// "CODE: message [line:column]"
	std::string ErrorText() const { return code + ": " + message + (place.empty() ? "" : " [" + place + "]"); }
};

Outcome Run(const Environment& env, const std::string& expression, NamePool& pool, const Qt3RunOptions& options)
{
	Outcome out;
	try
	{
		out.value = EvaluateIn(env, expression, pool, options, nullptr);
	}
	catch (const XPathError& e)
	{
		out.error = true;
		out.code = e.code;
		out.message = e.what();
		if (e.line != 0)
			out.place = std::to_string(e.line) + ":" + std::to_string(e.column);
	}
	catch (const std::bad_alloc&)
	{
		out.error = true;
		out.code = "KXLM0003";
		out.message = "out of memory";
	}
	catch (const std::exception& e)
	{
		out.error = true;
		out.code = "EXCEPTION";
		out.message = e.what();
	}
	return out;
}

// --- Serializing a result, and comparing XML (assert-xml) ---

std::string EscapeText(const std::string& s)
{
	std::string out;
	for (const char c : s)
	{
		if (c == '&')
			out += "&amp;";
		else if (c == '<')
			out += "&lt;";
		else if (c == '>')
			out += "&gt;";
		else
			out += c;
	}
	return out;
}

// The result serialized as XML (no declaration, no indentation): nodes as they are, a document as its children,
// adjacent atomic values separated by a space. False for what cannot be serialized (attribute and namespace nodes
// on their own: SENR0001).
bool SerializeResult(const xdm::Sequence& value, std::string& out)
{
	SerializeOptions options;
	options.omitXmlDeclaration = true;
	bool previousAtomic = false;
	for (const xdm::Item& item : value)
	{
		if (const NodeRef* node = std::get_if<NodeRef>(&item))
		{
			if (node->Kind() == NodeKind::Attribute || node->Kind() == NodeKind::Namespace)
				return false;
			SerializeNode(*node, node->doc->Pool(), options, out);
			previousAtomic = false;
		}
		else if (std::holds_alternative<xdm::Atomic>(item))
		{
			if (previousAtomic)
				out += ' ';
			out += EscapeText(xdm::StringValue(item));
			previousAtomic = true;
		}
		else
		{
			return false;
		}
	}
	return true;
}

std::vector<NamespaceBinding> SortedBindings(const Document& doc, uint32_t element)
{
	std::vector<NamespaceBinding> b = InScopeBindings(doc, element);
	std::sort(b.begin(), b.end(), [](const NamespaceBinding& x, const NamespaceBinding& y) {
		return x.prefix != y.prefix ? x.prefix < y.prefix : x.uri < y.uri;
	});
	return b;
}

bool SameElement(const Document& doc, uint32_t a, uint32_t b, bool ignorePrefixes)
{
	const NamePool& pool = doc.Pool();
	if (doc.NameOf(a).fp != doc.NameOf(b).fp || (!ignorePrefixes && doc.NameOf(a).prefix != doc.NameOf(b).prefix))
		return false;
	const uint32_t count = doc.AttributeCountOf(a);
	if (count != doc.AttributeCountOf(b))
		return false;
	for (uint32_t i = doc.FirstAttributeOf(a); i < doc.FirstAttributeOf(a) + count; ++i)
	{
		bool found = false;
		for (uint32_t j = doc.FirstAttributeOf(b); j < doc.FirstAttributeOf(b) + count && !found; ++j)
		{
			found = doc.AttributeName(i).fp == doc.AttributeName(j).fp && doc.AttributeValue(i) == doc.AttributeValue(j) &&
					(ignorePrefixes || doc.AttributeName(i).prefix == doc.AttributeName(j).prefix);
		}
		if (!found)
			return false;
	}
	if (ignorePrefixes)
		return true;
	const std::vector<NamespaceBinding> ba = SortedBindings(doc, a);
	const std::vector<NamespaceBinding> bb = SortedBindings(doc, b);
	if (ba.size() != bb.size())
		return false;
	for (size_t i = 0; i < ba.size(); ++i)
	{
		if (ba[i].prefix != bb[i].prefix || pool.UriText(ba[i].uri) != pool.UriText(bb[i].uri))
			return false;
	}
	return true;
}

// Whether two XML fragments are the same tree: elements (names, attributes, namespaces unless ignorePrefixes),
// text, comments and processing instructions. Not recursive.
bool SameXml(const std::string& a, const std::string& b, bool ignorePrefixes)
{
	NamePool pool;
	std::shared_ptr<Document> doc;
	try
	{
		// Both in one document, so their names share codes: <z><z>a</z><z>b</z></z>.
		doc = ParseDocument("<z><z>" + a + "</z><z>" + b + "</z></z>", ParseOptions(), pool);
	}
	catch (const XmlError&)
	{
		return false;
	}
	const uint32_t outer = doc->DocumentElement().index;
	const uint32_t first = doc->FirstChildOf(outer);
	const uint32_t second = doc->NextSiblingOf(first);
	std::vector<std::pair<uint32_t, uint32_t>> work{{first, second}};
	while (!work.empty())
	{
		const auto [x, y] = work.back();
		work.pop_back();
		if (doc->KindOf(x) != doc->KindOf(y))
			return false;
		switch (doc->KindOf(x))
		{
		case NodeKind::Element:
		{
			if (!SameElement(*doc, x, y, ignorePrefixes))
				return false;
			std::vector<uint32_t> cx;
			std::vector<uint32_t> cy;
			for (uint32_t c = doc->FirstChildOf(x); c != Document::kNone; c = doc->NextSiblingOf(c))
				cx.push_back(c);
			for (uint32_t c = doc->FirstChildOf(y); c != Document::kNone; c = doc->NextSiblingOf(c))
				cy.push_back(c);
			if (cx.size() != cy.size())
				return false;
			for (size_t i = cx.size(); i-- > 0;)
				work.emplace_back(cx[i], cy[i]);
			break;
		}
		case NodeKind::ProcessingInstruction:
			if (doc->NameOf(x).fp != doc->NameOf(y).fp || doc->TextOf(x) != doc->TextOf(y))
				return false;
			break;
		default:
			if (doc->TextOf(x) != doc->TextOf(y))
				return false;
			break;
		}
	}
	return true;
}

// --- Judging ---

enum class Tri
{
	False,
	True,
	Unknown,
};

Tri Of(bool b)
{
	return b ? Tri::True : Tri::False;
}

class Judge
{
public:
	Judge(const Environment& env, NamePool& pool, const Qt3RunOptions& options, const std::filesystem::path& folder, const Outcome& outcome)
		: env_(env), pool_(pool), options_(options), folder_(folder), outcome_(outcome)
	{
	}

	Tri Check(const NodeRef& assertion)
	{
		const std::string_view tag = LocalName(assertion);
		if (tag == "any-of" || tag == "all-of")
		{
			const bool any = tag == "any-of";
			bool unknown = false;
			for (const NodeRef& child : ChildElements(assertion))
			{
				const Tri t = Check(child);
				if (t == Tri::Unknown)
					unknown = true;
				else if ((t == Tri::True) == any)
					return t;
			}
			return unknown ? Tri::Unknown : Of(!any);
		}
		if (tag == "not")
		{
			const std::vector<NodeRef> children = ChildElements(assertion);
			if (children.empty())
				return Tri::Unknown;
			const Tri t = Check(children.front());
			return t == Tri::Unknown ? t : Of(t == Tri::False);
		}
		if (tag == "error")
		{
			const std::string code = Trim(Attribute(assertion, "code"));
			if (!outcome_.error)
				return Note("an error " + code);
			if (IsOwnError(outcome_.code))
				return Note("the error " + code);
			return code == "*" || code == outcome_.code ? Tri::True : Note("the error " + code);
		}
		if (tag == "serialization-matches" || tag == "assert-serialization-error")
		{
			if (why_.empty())
				why_ = "cannot judge " + std::string(tag);
			return Tri::Unknown;
		}
		if (outcome_.error)
			return Note(std::string(tag) + " " + Trim(assertion.StringValue()));
		return CheckValue(tag, assertion);
	}

	const std::string& Why() const { return why_; }

private:
	const Environment& env_;
	NamePool& pool_;
	const Qt3RunOptions& options_;
	const std::filesystem::path& folder_;
	const Outcome& outcome_;
	std::string why_;  // what the assertions that failed expected, separated by " | "

	Tri Note(const std::string& expected)
	{
		if (why_.size() < 400)
			why_ += (why_.empty() ? "" : " | ") + expected;
		return Tri::False;
	}

	// A boolean expression with $result bound; false (noted) when it cannot be evaluated.
	Tri Holds(const std::string& text, const std::string& what)
	{
		try
		{
			const xdm::Sequence v = EvaluateIn(env_, text, pool_, options_, &outcome_.value);
			if (v.size() == 1)
			{
				if (const xdm::Atomic* a = std::get_if<xdm::Atomic>(&v.front()))
				{
					if (a->GetType() == xdm::Type::Boolean && a->AsBoolean())
						return Tri::True;
				}
			}
			return Note(what);
		}
		catch (const XPathError& e)
		{
			return Note(what + " (not checked: " + e.code + " " + e.what() + ")");
		}
	}

	// The value of an expected-value expression; nothing (noted) when it cannot be evaluated.
	std::optional<xdm::Sequence> Expected(const std::string& text, const std::string& what)
	{
		try
		{
			return EvaluateIn(env_, "(" + text + ")", pool_, options_, &outcome_.value);
		}
		catch (const XPathError& e)
		{
			Note(what + " (not checked: " + e.code + " " + e.what() + ")");
			return std::nullopt;
		}
	}

	Tri CheckValue(std::string_view tag, const NodeRef& assertion)
	{
		const xdm::Sequence& r = outcome_.value;
		const std::string text = assertion.StringValue();
		const std::string what = std::string(tag) + " " + Trim(text);
		if (tag == "assert-true" || tag == "assert-false")
		{
			bool ok = false;
			if (r.size() == 1)
			{
				if (const xdm::Atomic* a = std::get_if<xdm::Atomic>(&r.front()))
					ok = xdm::PrimitiveOf(a->GetType()) == xdm::Type::Boolean && a->AsBoolean() == (tag == "assert-true");
			}
			return ok ? Tri::True : Note(what);
		}
		if (tag == "assert-empty")
			return r.empty() ? Tri::True : Note(what);
		if (tag == "assert-count")
			return std::to_string(r.size()) == Trim(text) ? Tri::True : Note(what);
		if (tag == "assert-eq")
			return Holds("$result eq (" + text + ")", what);
		if (tag == "assert-type")
			return Holds("$result instance of " + text, what);
		if (tag == "assert")
		{
			try
			{
				return xdm::EffectiveBooleanValue(EvaluateIn(env_, text, pool_, options_, &r)) ? Tri::True : Note(what);
			}
			catch (const XPathError& e)
			{
				return Note(what + " (not checked: " + e.code + " " + e.what() + ")");
			}
		}
		if (tag == "assert-deep-eq")
		{
			const std::optional<xdm::Sequence> expected = Expected(text, what);
			if (!expected)
				return Tri::False;
			return xdm::DeepEqual(r, *expected) ? Tri::True : Note(what);
		}
		if (tag == "assert-permutation")
		{
			const std::optional<xdm::Sequence> expected = Expected(text, what);
			if (!expected)
				return Tri::False;
			return IsPermutation(r, *expected) ? Tri::True : Note(what);
		}
		if (tag == "assert-string-value")
		{
			std::string actual;
			for (size_t i = 0; i < r.size(); ++i)
				actual += (i == 0 ? "" : " ") + xdm::StringValue(r[i]);
			std::string expected = text;
			if (IsTrueAttribute(assertion, "normalize-space"))
			{
				actual = CollapseSpace(actual);
				expected = CollapseSpace(expected);
			}
			return actual == expected ? Tri::True : Note(what);
		}
		if (tag == "assert-xml" || tag == "assert-serialization")
			return CheckXml(assertion, what);
		if (why_.empty())
			why_ = "unknown assertion " + std::string(tag);
		return Tri::Unknown;
	}

	static bool IsPermutation(const xdm::Sequence& actual, const xdm::Sequence& expected)
	{
		if (actual.size() != expected.size())
			return false;
		std::vector<bool> used(expected.size(), false);
		for (const xdm::Item& a : actual)
		{
			bool found = false;
			for (size_t j = 0; j < expected.size() && !found; ++j)
			{
				if (!used[j] && xdm::DeepEqual({a}, {expected[j]}))
				{
					used[j] = true;
					found = true;
				}
			}
			if (!found)
				return false;
		}
		return true;
	}

	Tri CheckXml(const NodeRef& assertion, const std::string& what)
	{
		std::string expected = assertion.StringValue();
		if (HasAttribute(assertion, "file"))
		{
			std::string error;
			if (!host::ReadFile((folder_ / std::filesystem::u8path(Attribute(assertion, "file"))).u8string(), expected, error))
				return Note("assert-xml (file not read: " + error + ")");
		}
		std::string actual;
		if (!SerializeResult(outcome_.value, actual))
			return Note("assert-xml (the result cannot be serialized)");
		if (actual == expected || SameXml(actual, expected, IsTrueAttribute(assertion, "ignore-prefixes")))
			return Tri::True;
		return Note(what.substr(0, 200));
	}
};

struct Verdict
{
	std::string verdict;
	std::string detail;
};

// Whether some acceptable result of the case is an error.
bool ExpectsError(const NodeRef& node)
{
	if (LocalName(node) == "error")
		return true;
	for (const NodeRef& child : ChildElements(node))
	{
		if (ExpectsError(child))
			return true;
	}
	return false;
}

Verdict JudgeCase(const Environment& env, const Outcome& outcome, const NodeRef& assertion, NamePool& pool, const Qt3RunOptions& options,
				  const std::filesystem::path& folder)
{
	Judge judge(env, pool, options, folder, outcome);
	const Tri t = judge.Check(assertion);
	if (t == Tri::True)
		return Verdict{"pass", outcome.error ? outcome.code : std::string()};
	if (t == Tri::Unknown)
		return Verdict{"n/a", judge.Why()};
	if (outcome.error)
	{
		if (!IsOwnError(outcome.code) && ExpectsError(assertion))
			return Verdict{"wrongError", outcome.ErrorText() + "; expected " + judge.Why()};
		return Verdict{"fail", outcome.ErrorText()};
	}
	return Verdict{"fail", "got " + xpath::DescribeSequence(outcome.value, 120) + "; expected " + judge.Why()};
}

// --- The run ---

struct Counts
{
	size_t pass = 0;
	size_t wrongError = 0;
	size_t fail = 0;
	size_t notApplicable = 0;

	void Add(const std::string& verdict)
	{
		if (verdict == "pass")
			++pass;
		else if (verdict == "wrongError")
			++wrongError;
		else if (verdict == "fail")
			++fail;
		else
			++notApplicable;
	}
	size_t Run() const { return pass + wrongError + fail; }
	size_t All() const { return Run() + notApplicable; }
};

std::string Percent(size_t part, size_t whole)
{
	if (whole == 0)
		return "-";
	const double p = 100.0 * static_cast<double>(part) / static_cast<double>(whole);
	char buffer[32];
	std::snprintf(buffer, sizeof buffer, "%.1f%%", p);
	return buffer;
}

// What a fail's detail is about, for counting the commonest reasons: an error's code and message without its
// place, or the kind of assertion a wrong result did not meet.
std::string ReasonOf(const std::string& detail)
{
	if (detail.compare(0, 4, "got ") == 0)
	{
		const size_t e = detail.find("; expected ");
		if (e == std::string::npos)
			return "wrong result";
		const std::string expected = detail.substr(e + 11);
		if (expected.compare(0, 9, "an error ") == 0)
			return "a value where an error was expected";
		return "wrong result (" + expected.substr(0, expected.find(' ')) + ")";
	}
	const size_t place = detail.rfind(" [");
	return detail.substr(0, std::min<size_t>(place, 90));
}

}	// namespace

int RunQt3(const std::string& root, const std::string& outTsv, const Qt3RunOptions& options)
{
	const auto started = std::chrono::steady_clock::now();
	const std::filesystem::path folder = std::filesystem::u8path(root);
	NamePool metaPool;	// the catalog and test-set files
	NamePool dataPool;	// the sources and the expressions
	std::string error;
	const std::shared_ptr<Document> catalog = Load((folder / "catalog.xml").u8string(), metaPool, error);
	if (!catalog)
	{
		Print("catalog not read\t" + error);
		return 0;
	}
	std::map<std::string, NodeRef> catalogEnvironments;
	std::map<std::string, EnvPtr> catalogBuilt;
	std::vector<NodeRef> sets;
	for (const NodeRef& child : ChildElements(catalog->DocumentElement()))
	{
		if (LocalName(child) == "environment")
			catalogEnvironments[Attribute(child, "name")] = child;
		else if (LocalName(child) == "test-set")
			sets.push_back(child);
	}

	std::string tsv = "verdict\tset\tcase\tdetail\texpression\n";
	Counts total;
	std::map<std::string, Counts> byPrefix;
	std::map<std::string, size_t> reasons;
	size_t setsRun = 0;
	for (const NodeRef& setRef : sets)
	{
		const std::string setName = Attribute(setRef, "name");
		if (!options.set.empty() && setName != options.set)
			continue;
		if (!options.prefix.empty() && setName.compare(0, options.prefix.size(), options.prefix) != 0)
			continue;
		const std::filesystem::path setFile = folder / std::filesystem::u8path(Attribute(setRef, "file"));
		const std::filesystem::path setFolder = setFile.parent_path();
		const std::shared_ptr<Document> setDoc = Load(setFile.u8string(), metaPool, error);
		if (!setDoc)
		{
			Print("test set not read\t" + error);
			continue;
		}
		const NodeRef setElement = setDoc->DocumentElement();
		std::string setSpec;
		std::vector<NodeRef> setDependencies;
		std::map<std::string, NodeRef> setEnvironments;
		std::map<std::string, EnvPtr> setBuilt;
		std::vector<NodeRef> cases;
		for (const NodeRef& child : ChildElements(setElement))
		{
			const std::string_view tag = LocalName(child);
			if (tag == "dependency")
			{
				if (Attribute(child, "type") == "spec")
					setSpec = Attribute(child, "value");
				else
					setDependencies.push_back(child);
			}
			else if (tag == "environment")
				setEnvironments[Attribute(child, "name")] = child;
			else if (tag == "test-case")
				cases.push_back(child);
		}
		const std::string prefix = setName.substr(0, setName.find('-'));
		for (const NodeRef& testCase : cases)
		{
			const std::string caseName = Attribute(testCase, "name");
			if (!options.testCase.empty() && caseName != options.testCase)
				continue;
			std::string spec = setSpec;
			std::vector<NodeRef> dependencies = setDependencies;
			NodeRef test;
			NodeRef result;
			NodeRef environment;
			bool hasTest = false;
			bool hasResult = false;
			bool hasEnvironment = false;
			for (const NodeRef& child : ChildElements(testCase))
			{
				const std::string_view tag = LocalName(child);
				if (tag == "dependency")
				{
					if (Attribute(child, "type") == "spec")
						spec = Attribute(child, "value");
					else
						dependencies.push_back(child);
				}
				else if (tag == "test")
				{
					test = child;
					hasTest = true;
				}
				else if (tag == "result")
				{
					result = child;
					hasResult = true;
				}
				else if (tag == "environment")
				{
					environment = child;
					hasEnvironment = true;
				}
			}
			if (!AppliesToXPath31(spec))
				continue;
			const std::string expression = hasTest ? test.StringValue() : std::string();
			Verdict verdict;
			for (const NodeRef& dependency : dependencies)
			{
				const std::string missing = Unsatisfied(dependency);
				if (!missing.empty())
				{
					verdict = Verdict{"n/a", missing};
					break;
				}
			}
			EnvPtr env;
			if (verdict.verdict.empty())
			{
				if (!hasEnvironment)
				{
					static const EnvPtr empty = std::make_shared<Environment>();
					env = empty;
				}
				else
				{
					const std::string ref = Attribute(environment, "ref");
					if (ref.empty())
						env = BuildEnvironment(environment, setFolder, dataPool, options);
					else if (setEnvironments.count(ref) != 0)
					{
						EnvPtr& built = setBuilt[ref];
						if (!built)
							built = BuildEnvironment(setEnvironments[ref], setFolder, dataPool, options);
						env = built;
					}
					else if (catalogEnvironments.count(ref) != 0)
					{
						EnvPtr& built = catalogBuilt[ref];
						if (!built)
							built = BuildEnvironment(catalogEnvironments[ref], folder, dataPool, options);
						env = built;
					}
					else
						verdict = Verdict{"n/a", "environment " + ref + " not found"};
				}
				if (env && !env->unusable.empty())
					verdict = Verdict{"n/a", env->unusable};
				else if (env && !env->failed.empty())
					verdict = Verdict{"fail", env->failed};
			}
			if (verdict.verdict.empty() && (!hasTest || HasAttribute(test, "file")))
				verdict = Verdict{"n/a", "expression in a file"};
			if (verdict.verdict.empty() && !hasResult)
				verdict = Verdict{"n/a", "no result"};
			if (verdict.verdict.empty())
			{
				const std::vector<NodeRef> assertions = ChildElements(result);
				if (assertions.empty())
					verdict = Verdict{"n/a", "no assertion"};
				else
				{
					const Environment& e = *env;
					const NodeRef assertion = assertions.front();
					try
					{
						host::RunWithStack(kCaseStack, [&]() {
							const Outcome outcome = Run(e, expression, dataPool, options);
							verdict = JudgeCase(e, outcome, assertion, dataPool, options, setFolder);
						});
					}
					catch (const std::exception& ex)
					{
						verdict = Verdict{"fail", std::string("EXCEPTION ") + ex.what()};
					}
				}
			}
			total.Add(verdict.verdict);
			byPrefix[prefix].Add(verdict.verdict);
			if (verdict.verdict == "fail")
				++reasons[ReasonOf(verdict.detail)];
			tsv += verdict.verdict + "\t" + setName + "\t" + caseName + "\t" + Field(verdict.detail) + "\t" + Field(expression) + "\n";
		}
		++setsRun;
	}
	std::string writeError;
	if (!host::WriteFile(outTsv, tsv, writeError))
		Print("cannot write\t" + writeError);
	if (options.quiet)
		return 0;
	const double seconds = std::chrono::duration<double>(std::chrono::steady_clock::now() - started).count();
	Print("test sets\t" + std::to_string(setsRun));
	Print("test cases (XPath 3.1)\t" + std::to_string(total.All()));
	Print("pass\t" + std::to_string(total.pass) + "\t" + Percent(total.pass, total.All()) + " of all, " + Percent(total.pass, total.Run()) +
		  " of those run");
	Print("wrongError\t" + std::to_string(total.wrongError));
	Print("fail\t" + std::to_string(total.fail));
	Print("n/a\t" + std::to_string(total.notApplicable));
	for (const auto& p : byPrefix)
		Print("  " + p.first + "\t" + std::to_string(p.second.pass) + " / " + std::to_string(p.second.Run()) + " run (" +
			  Percent(p.second.pass, p.second.Run()) + "), n/a " + std::to_string(p.second.notApplicable));
	std::vector<std::pair<size_t, std::string>> top;
	for (const auto& r : reasons)
		top.emplace_back(r.second, r.first);
	std::sort(top.begin(), top.end(), [](const auto& a, const auto& b) { return a.first != b.first ? a.first > b.first : a.second < b.second; });
	Print("commonest reasons for fail:");
	for (size_t i = 0; i < top.size() && i < 30; ++i)
		Print("  " + std::to_string(top[i].first) + "\t" + top[i].second);
	char time[32];
	std::snprintf(time, sizeof time, "%.1f s", seconds);
	Print(std::string("time\t") + time);
	return 0;
}

}	// namespace kx::suites
