#include "Test.h"

#include "host/Files.h"
#include "suites/Catalog.h"

#include <filesystem>
#include <string>

namespace
{

std::string SampleCatalog()
{
	const std::filesystem::path folder = std::filesystem::temp_directory_path() / L"kx-test" / L"catalog";
	std::filesystem::create_directories(folder / L"sub");
	const std::string root = folder.u8string();
	std::string error;
	kx::host::WriteFile(root + "\\catalog.xml",
						"<catalog xmlns='http://www.w3.org/2010/09/qt-fots-catalog'>"
						"<environment name='empty'/>"
						"<test-set name='A' file='a.xml'/>"
						"<test-set name='B' file='sub/b.xml'/>"
						"</catalog>",
						error);
	// The QT3 form: dependency elements, on the test set and on a test case.
	kx::host::WriteFile(root + "\\a.xml",
						"<test-set xmlns='http://www.w3.org/2010/09/qt-fots-catalog' name='A'>"
						"<dependency type='spec' value='XP31+'/>"
						"<test-case name='a1'><test>1</test></test-case>"
						"<test-case name='a2'><dependency type='feature' value='higherOrderFunctions' satisfied='false'/><test>2</test></test-case>"
						"</test-set>",
						error);
	// The xslt30-test form: a dependencies element whose children are named by type.
	kx::host::WriteFile(root + "\\sub\\b.xml",
						"<test-set xmlns='http://www.w3.org/2012/10/xslt-test-catalog' name='B'>"
						"<test-case name='b1'><dependencies><spec value='XSLT30+'/><feature value='streaming'/></dependencies></test-case>"
						"</test-set>",
						error);
	return root + "\\catalog.xml";
}

std::string Describe(const kx::suites::TestCase& t)
{
	std::string s = t.set + "/" + t.name + ":";
	for (const kx::suites::Dependency& d : t.dependencies)
		s += " " + d.type + "=" + d.value + (d.satisfied ? "" : "!");
	return s;
}

}	// namespace

KX_TEST(catalog_reads_sets_and_inherits_dependencies)
{
	std::string error;
	const std::vector<kx::suites::TestCase> tests = kx::suites::ReadCatalog(SampleCatalog(), error);
	KX_CHECK_EQ(error, std::string());
	KX_CHECK_EQ(tests.size(), size_t(3));
	if (tests.size() == 3)
	{
		KX_CHECK_EQ(Describe(tests[0]), std::string("A/a1: spec=XP31+"));
		KX_CHECK_EQ(Describe(tests[1]), std::string("A/a2: spec=XP31+ feature=higherOrderFunctions!"));
		KX_CHECK_EQ(Describe(tests[2]), std::string("B/b1: spec=XSLT30+ feature=streaming"));
	}
}

KX_TEST(catalog_reports_a_missing_file)
{
	std::string error;
	const std::vector<kx::suites::TestCase> tests = kx::suites::ReadCatalog("C:\\no\\such\\catalog.xml", error);
	KX_CHECK(tests.empty());
	KX_CHECK(!error.empty());
}
