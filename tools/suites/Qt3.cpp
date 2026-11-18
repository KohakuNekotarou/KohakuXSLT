#include "suites/Qt3.h"

#include "core/Error.h"
#include "host/Files.h"
#include "suites/SuiteXml.h"
#include "xpath/Parser.h"

#include <algorithm>
#include <exception>
#include <filesystem>
#include <map>
#include <memory>
#include <sstream>
#include <utility>

namespace kx::suites
{

namespace
{

// The value of the first <dependency type="spec"> among owner's children, or "".
std::string SpecOf(const NodeRef& owner)
{
	for (const NodeRef& child : ChildElements(owner))
	{
		if (LocalName(child) == "dependency" && Attribute(child, "type") == "spec")
			return Attribute(child, "value");
	}
	return std::string();
}

// Every <error code> at or under the result element. (A result tree is a few levels deep.)
void CollectErrors(const NodeRef& node, std::vector<std::string>& out)
{
	if (LocalName(node) == "error")
	{
		const std::string code = Attribute(node, "code");
		out.push_back(code.empty() ? std::string("*") : code);
	}
	for (const NodeRef& child : ChildElements(node))
		CollectErrors(child, out);
}

// True when every result the assertion accepts is an error.
bool OnlyErrors(const NodeRef& assertion)
{
	if (LocalName(assertion) == "error")
		return true;
	if (LocalName(assertion) != "any-of")
		return false;
	const std::vector<NodeRef> alternatives = ChildElements(assertion);
	if (alternatives.empty())
		return false;
	for (const NodeRef& a : alternatives)
	{
		if (!OnlyErrors(a))
			return false;
	}
	return true;
}

// Tabs and line ends of a message or an expression, made spaces for a TSV field.
std::string Field(std::string s)
{
	for (char& c : s)
	{
		if (c == '\t' || c == '\n' || c == '\r')
			c = ' ';
	}
	return s;
}

}	// namespace

std::vector<Qt3Case> ReadQt3(const std::string& root, std::string& error)
{
	std::vector<Qt3Case> cases;
	error.clear();
	NamePool pool;
	const std::filesystem::path folder = std::filesystem::u8path(root);
	const std::shared_ptr<Document> catalog = Load((folder / L"catalog.xml").u8string(), pool, error);
	if (!catalog)
		return cases;
	for (const NodeRef& set : ChildElements(catalog->DocumentElement()))
	{
		if (LocalName(set) != "test-set")
			continue;
		const std::string path = (folder / std::filesystem::u8path(Attribute(set, "file"))).u8string();
		std::string setError;
		NamePool setPool;
		const std::shared_ptr<Document> doc = Load(path, setPool, setError);
		if (!doc)
		{
			if (error.empty())
				error = setError;
			continue;
		}
		const NodeRef setElement = doc->DocumentElement();
		const std::string setName = Attribute(setElement, "name").empty() ? Attribute(set, "name") : Attribute(setElement, "name");
		const std::string setSpec = SpecOf(setElement);
		for (const NodeRef& testCase : ChildElements(setElement))
		{
			if (LocalName(testCase) != "test-case")
				continue;
			Qt3Case c;
			c.set = setName;
			c.name = Attribute(testCase, "name");
			const std::string ownSpec = SpecOf(testCase);
			c.spec = ownSpec.empty() ? setSpec : ownSpec;
			for (const NodeRef& child : ChildElements(testCase))
			{
				if (LocalName(child) == "test")
				{
					c.fromFile = HasAttribute(child, "file");
					if (!c.fromFile)
						c.expression = child.StringValue();
				}
				else if (LocalName(child) == "result")
				{
					CollectErrors(child, c.expectedErrors);
					const std::vector<NodeRef> assertions = ChildElements(child);
					c.errorOnly = assertions.size() == 1 && OnlyErrors(assertions[0]);
				}
			}
			cases.push_back(std::move(c));
		}
	}
	return cases;
}

bool AppliesToXPath31(const std::string& spec)
{
	// No spec dependency is no restriction: the suite documents every dependency in its metadata (guide/running.html).
	if (spec.find_first_not_of(" \t\r\n") == std::string::npos)
		return true;
	std::istringstream words(spec);
	std::string w;
	while (words >> w)
	{
		if (w == "XP31" || w == "XP31+" || w == "XP30+" || w == "XP20+" || w == "XP10+")
			return true;
	}
	return false;
}

const char* ClassifyParse(const Qt3Case& c, const std::string& errorCode)
{
	const auto expects = [&](const char* code) {
		return std::find(c.expectedErrors.begin(), c.expectedErrors.end(), code) != c.expectedErrors.end();
	};
	if (!errorCode.empty())
		return expects(errorCode.c_str()) || expects("*") ? "rejected" : "should-parse";
	if (!c.errorOnly)
		return "parsed";
	// Only errors are acceptable: reading it is right if any of them is not a syntax error (a later stage raises it).
	for (const std::string& e : c.expectedErrors)
	{
		if (e != "XPST0003")
			return "parsed";
	}
	return "should-reject";
}

int RunQt3Parse(const std::string& root, const std::string& outTsv)
{
	std::string error;
	const std::vector<Qt3Case> cases = ReadQt3(root, error);
	if (!error.empty())
		Print("catalog error\t" + error);
	std::map<std::string, size_t> counts;
	size_t notXPath = 0;
	size_t noSpec = 0;
	size_t fromFile = 0;
	std::string tsv = "class\tset\tcase\texpected\tmessage\texpression\n";
	for (const Qt3Case& c : cases)
	{
		if (c.spec.empty())
			++noSpec;
		if (!AppliesToXPath31(c.spec))
		{
			++notXPath;
			continue;
		}
		if (c.fromFile)
		{
			++fromFile;
			continue;
		}
		std::string code;
		std::string message;
		try
		{
			xpath::ParseXPath(c.expression);
		}
		catch (const XPathError& e)
		{
			code = e.code;
			message = e.Describe();
		}
		catch (const std::exception& e)
		{
			code = "EXCEPTION";
			message = e.what();
		}
		const char* outcome = ClassifyParse(c, code);
		++counts[outcome];
		std::string expected;
		for (const std::string& e : c.expectedErrors)
			expected += (expected.empty() ? "" : " ") + e;
		tsv += std::string(outcome) + "\t" + c.set + "\t" + c.name + "\t" + expected + "\t" + Field(message) + "\t" + Field(c.expression) + "\n";
	}
	Print("test cases\t" + std::to_string(cases.size()));
	Print("not XPath 3.1\t" + std::to_string(notXPath) + "\t(of which without a spec dependency: " + std::to_string(noSpec) + ")");
	Print("expression in a file\t" + std::to_string(fromFile));
	for (const char* outcome : {"parsed", "rejected", "should-parse", "should-reject"})
		Print(std::string(outcome) + "\t" + std::to_string(counts[outcome]));
	std::string writeError;
	if (!host::WriteFile(outTsv, tsv, writeError))
		Print("cannot write\t" + writeError);
	return 0;
}

}	// namespace kx::suites
