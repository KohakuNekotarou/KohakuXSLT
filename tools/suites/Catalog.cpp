#include "suites/Catalog.h"

#include "core/Error.h"
#include "host/FileResolver.h"
#include "host/Files.h"
#include "host/WinDecoder.h"
#include "kx/kx.h"
#include "tree/Axis.h"
#include "tree/TreeBuilder.h"

#include <algorithm>
#include <cstdio>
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

std::shared_ptr<Document> Load(const std::string& path, NamePool& pool, std::string& error)
{
	std::string bytes;
	if (!host::ReadFile(path, bytes, error))
		return nullptr;
	ParseOptions options;
	options.baseUri = path;
	options.decoder = host::WindowsDecodeHook();
	options.resolver = host::FileEntityResolver();
	try
	{
		return ParseDocument(bytes, options, pool);
	}
	catch (const XmlError& e)
	{
		error = e.Describe();
		return nullptr;
	}
}

std::string_view LocalName(const NodeRef& n)
{
	return n.doc->Pool().Local(n.Name().fp);
}

// The value of the element's no-namespace attribute named local, or "".
std::string Attribute(const NodeRef& element, std::string_view local)
{
	const Document& doc = *element.doc;
	const uint32_t first = doc.FirstAttributeOf(element.index);
	for (uint32_t a = first; a < first + doc.AttributeCountOf(element.index); ++a)
	{
		const NodeName name = doc.AttributeName(a);
		if (doc.Pool().UriCodeOf(name.fp) == 0 && doc.Pool().Local(name.fp) == local)
			return std::string(doc.AttributeValue(a));
	}
	return std::string();
}

std::vector<NodeRef> ChildElements(const NodeRef& parent)
{
	std::vector<NodeRef> children;
	AxisIterator it = IterateAxis(parent, Axis::Child);
	NodeRef n;
	while (it.Next(n))
	{
		if (n.Kind() == NodeKind::Element)
			children.push_back(n);
	}
	return children;
}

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

void Print(const std::string& line)
{
	std::fwrite(line.data(), 1, line.size(), stdout);
	std::fputc('\n', stdout);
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
