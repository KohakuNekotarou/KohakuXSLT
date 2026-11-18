#include "suites/Catalog.h"

#include "suites/SuiteXml.h"

#include "kx/kx.h"

#include <algorithm>
#include <cwctype>
#include <filesystem>
#include <map>
#include <memory>
#include <set>
#include <string_view>
#include <utility>

namespace kx::suites
{

namespace
{

void CollectDependencies(const NodeRef& owner, std::vector<Dependency>& out)
{
	for (const NodeRef& child : ChildElements(owner))
	{
		if (LocalName(child) == "dependency")
		{
			out.push_back(Dependency{Attribute(child, "type"), Attribute(child, "value"), Attribute(child, "satisfied") != "false"});
		}
		else if (LocalName(child) == "dependencies")
		{
			for (const NodeRef& d : ChildElements(child))
				out.push_back(Dependency{std::string(LocalName(d)), Attribute(d, "value"), Attribute(d, "satisfied") != "false"});
		}
	}
}

}	// namespace

std::vector<TestCase> ReadCatalog(const std::string& catalogPath, std::string& error)
{
	std::vector<TestCase> tests;
	error.clear();
	NamePool pool;
	const std::shared_ptr<Document> catalog = Load(catalogPath, pool, error);
	if (!catalog)
		return tests;
	const std::filesystem::path folder = std::filesystem::u8path(catalogPath).parent_path();
	for (const NodeRef& set : ChildElements(catalog->DocumentElement()))
	{
		if (LocalName(set) != "test-set")
			continue;
		const std::string setName = Attribute(set, "name");
		const std::string path = (folder / std::filesystem::u8path(Attribute(set, "file"))).u8string();
		std::string setError;
		const std::shared_ptr<Document> doc = Load(path, pool, setError);
		if (!doc)
		{
			if (error.empty())
				error = setError;
			continue;
		}
		std::vector<Dependency> setDependencies;
		CollectDependencies(doc->DocumentElement(), setDependencies);
		for (const NodeRef& testCase : ChildElements(doc->DocumentElement()))
		{
			if (LocalName(testCase) != "test-case")
				continue;
			TestCase t{setName, Attribute(testCase, "name"), setDependencies};
			CollectDependencies(testCase, t.dependencies);
			tests.push_back(std::move(t));
		}
	}
	return tests;
}

int RunCensus(const std::string& suiteRoot)
{
	std::string error;
	const std::vector<TestCase> tests = ReadCatalog(suiteRoot + "\\catalog.xml", error);
	if (!error.empty())
		Print("catalog error\t" + error);
	std::set<std::string> sets;
	std::map<std::string, size_t> counts;  // "type\tvalue\tsatisfied" -> test cases
	for (const TestCase& t : tests)
	{
		sets.insert(t.set);
		std::set<std::string> seen;
		for (const Dependency& d : t.dependencies)
			seen.insert(d.type + "\t" + d.value + "\t" + (d.satisfied ? "true" : "false"));
		for (const std::string& key : seen)
			++counts[key];
	}
	Print("test cases\t" + std::to_string(tests.size()));
	Print("test sets\t" + std::to_string(sets.size()));
	std::vector<std::pair<std::string, size_t>> rows(counts.begin(), counts.end());
	std::stable_sort(rows.begin(), rows.end(), [](const auto& a, const auto& b) { return a.second > b.second; });
	Print("count\ttype\tvalue\tsatisfied");
	for (const auto& row : rows)
		Print(std::to_string(row.second) + "\t" + row.first);

	size_t files = 0;
	size_t rejected = 0;
	std::error_code ec;
	for (const auto& entry : std::filesystem::recursive_directory_iterator(std::filesystem::u8path(suiteRoot), ec))
	{
		if (!entry.is_regular_file())
			continue;
		std::wstring ext = entry.path().extension().wstring();
		for (wchar_t& c : ext)
			c = static_cast<wchar_t>(towlower(c));
		if (ext != L".xml" && ext != L".xsl" && ext != L".xslt" && ext != L".xsd")
			continue;
		++files;
		std::string problem;
		if (!CheckXmlFile(entry.path().u8string(), problem))
		{
			++rejected;
			Print("rejected\t" + problem);
		}
	}
	Print("files checked\t" + std::to_string(files) + "\trejected\t" + std::to_string(rejected));
	return 0;
}

}	// namespace kx::suites
