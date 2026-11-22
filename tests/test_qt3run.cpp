#include "Test.h"

#include "host/Files.h"
#include "suites/Qt3Run.h"

#include <filesystem>
#include <map>
#include <sstream>
#include <string>
#include <system_error>

namespace
{

using S = std::string;

// A folder under the temp folder, emptied.
std::string FreshFolder(const char* name)
{
	const std::filesystem::path dir = std::filesystem::temp_directory_path() / name;
	std::error_code ec;
	std::filesystem::remove_all(dir, ec);
	std::filesystem::create_directories(dir, ec);
	return dir.u8string();
}

void Write(const std::string& folder, const char* name, const std::string& text)
{
	std::string error;
	KX_CHECK(kx::host::WriteFile((std::filesystem::u8path(folder) / name).u8string(), text, error));
}

// case name -> verdict, from a qt3run TSV.
std::map<std::string, std::string> Verdicts(const std::string& tsv)
{
	std::string text;
	std::string error;
	std::map<std::string, std::string> out;
	if (!kx::host::ReadFile(tsv, text, error))
		return out;
	std::istringstream lines(text);
	std::string line;
	std::getline(lines, line);	// the header
	while (std::getline(lines, line))
	{
		const size_t a = line.find('\t');
		const size_t b = line.find('\t', a + 1);
		const size_t c = line.find('\t', b + 1);
		if (a != std::string::npos && b != std::string::npos && c != std::string::npos)
			out[line.substr(b + 1, c - b - 1)] = line.substr(0, a);
	}
	return out;
}

const char* kCatalog = R"(<catalog xmlns="http://www.w3.org/2010/09/qt-fots-catalog" test-suite="QT3" version="3.1">
  <environment name="empty"/>
  <environment name="doc1">
    <namespace prefix="p" uri="urn:p"/>
    <source role="." file="doc1.xml"/>
  </environment>
  <test-set name="mini" file="mini.xml"/>
</catalog>)";

const char* kDoc1 = R"(<r xmlns:p="urn:p"><p:a>x</p:a><b>y</b></r>)";

const char* kMini = R"(<test-set xmlns="http://www.w3.org/2010/09/qt-fots-catalog" name="mini">
  <dependency type="spec" value="XP31+ XQ31+"/>
  <test-case name="true"><test>1 = 1</test><result><assert-true/></result></test-case>
  <test-case name="true-fails"><test>1 = 2</test><result><assert-true/></result></test-case>
  <test-case name="true-not-boolean"><test>1</test><result><assert-true/></result></test-case>
  <test-case name="false"><test>1 = 2</test><result><assert-false/></result></test-case>
  <test-case name="eq"><test>12.0</test><result><assert-eq>12</assert-eq></result></test-case>
  <test-case name="eq-fails"><test>13</test><result><assert-eq>12</assert-eq></result></test-case>
  <test-case name="deep-eq"><test>(1, 2)</test><result><assert-deep-eq>1, 2</assert-deep-eq></result></test-case>
  <test-case name="permutation"><test>(1, 2)</test><result><assert-permutation>2, 1</assert-permutation></result></test-case>
  <test-case name="permutation-fails"><test>(1, 1)</test><result><assert-permutation>2, 1</assert-permutation></result></test-case>
  <test-case name="string-value"><test>(1, '  a  b ')</test><result><assert-string-value normalize-space="true">1 a b</assert-string-value></result></test-case>
  <test-case name="string-value-exact"><test>(1, 'a')</test><result><assert-string-value>1 a</assert-string-value></result></test-case>
  <test-case name="count"><test>(1, 2, 3)</test><result><assert-count>3</assert-count></result></test-case>
  <test-case name="empty"><test>()</test><result><assert-empty/></result></test-case>
  <test-case name="type"><test>(1, 2)</test><result><assert-type>xs:integer+</assert-type></result></test-case>
  <test-case name="assert"><test>2</test><result><assert>$result = 2</assert></result></test-case>
  <test-case name="xml"><environment ref="doc1"/><test>.</test><result><assert-xml><![CDATA[<r xmlns:p="urn:p"><p:a>x</p:a><b>y</b></r>]]></assert-xml></result></test-case>
  <test-case name="xml-as-tree"><environment ref="doc1"/><test>.</test><result><assert-xml><![CDATA[<r xmlns:p='urn:p'><p:a>x</p:a><b>y</b></r>]]></assert-xml></result></test-case>
  <test-case name="xml-fails"><environment ref="doc1"/><test>.</test><result><assert-xml><![CDATA[<r><b>z</b></r>]]></assert-xml></result></test-case>
  <test-case name="error"><test>(1, 2) + 1</test><result><error code="XPTY0004"/></result></test-case>
  <test-case name="error-any"><test>1 div 0</test><result><error code="*"/></result></test-case>
  <test-case name="wrong-error"><test>1 div 0</test><result><error code="XPTY0004"/></result></test-case>
  <test-case name="not-implemented"><test>map { 1: 2 }</test><result><error code="XPST0017"/></result></test-case>
  <test-case name="not-implemented-any"><test>map { 1: 2 }</test><result><error code="*"/></result></test-case>
  <test-case name="any-of"><test>1</test><result><any-of><assert-eq>2</assert-eq><assert-eq>1</assert-eq></any-of></result></test-case>
  <test-case name="all-of"><test>1</test><result><all-of><assert-eq>1</assert-eq><assert-type>xs:string</assert-type></all-of></result></test-case>
  <test-case name="not"><test>1</test><result><not><assert-eq>2</assert-eq></not></result></test-case>
  <test-case name="dependency"><dependency type="feature" value="schemaImport"/><test>1</test><result><assert-eq>1</assert-eq></result></test-case>
  <test-case name="dependency-absent"><dependency type="feature" value="staticTyping" satisfied="false"/><test>1</test><result><assert-eq>1</assert-eq></result></test-case>
  <test-case name="serialization"><test>1</test><result><serialization-matches>1</serialization-matches></result></test-case>
  <test-case name="serialization-or-eq"><test>1</test><result><any-of><serialization-matches>1</serialization-matches><assert-eq>1</assert-eq></any-of></result></test-case>
  <test-case name="xquery-only"><dependency type="spec" value="XQ31+"/><test>1</test><result><assert-eq>1</assert-eq></result></test-case>
  <test-case name="namespace"><environment ref="doc1"/><test>('p:x' cast as xs:QName) instance of xs:QName</test><result><assert-true/></result></test-case>
  <test-case name="variable"><environment><source role="$d" file="doc1.xml"/></environment><test>$d instance of document-node()</test><result><assert-true/></result></test-case>
  <test-case name="param"><environment><param name="x" select="40 + 2" declared="true"/></environment><test>$x</test><result><assert-eq>42</assert-eq></result></test-case>
  <test-case name="schema"><environment><schema uri="urn:s" file="s.xsd"/></environment><test>1</test><result><assert-eq>1</assert-eq></result></test-case>
  <test-case name="environment-fails"><environment><param name="x" select="map { 1: 2 }"/></environment><test>$x</test><result><assert-eq>1</assert-eq></result></test-case>
</test-set>)";

}	// namespace

KX_TEST(qt3run_judges_each_assertion)
{
	const std::string dir = FreshFolder("kxtest-qt3run");
	Write(dir, "catalog.xml", kCatalog);
	Write(dir, "doc1.xml", kDoc1);
	Write(dir, "mini.xml", kMini);
	const std::string tsv = (std::filesystem::u8path(dir) / "out.tsv").u8string();
	kx::suites::Qt3RunOptions options;
	options.quiet = true;
	KX_CHECK_EQ(kx::suites::RunQt3(dir, tsv, options), 0);
	std::map<std::string, std::string> v = Verdicts(tsv);
	const std::pair<const char*, const char*> expected[] = {
		{"true", "pass"},
		{"true-fails", "fail"},
		{"true-not-boolean", "fail"},
		{"false", "pass"},
		{"eq", "pass"},
		{"eq-fails", "fail"},
		{"deep-eq", "pass"},
		{"permutation", "pass"},
		{"permutation-fails", "fail"},
		{"string-value", "pass"},
		{"string-value-exact", "pass"},
		{"count", "pass"},
		{"empty", "pass"},
		{"type", "pass"},
		{"assert", "pass"},
		{"xml", "pass"},
		{"xml-as-tree", "pass"},
		{"xml-fails", "fail"},
		{"error", "pass"},
		{"error-any", "pass"},
		{"wrong-error", "wrongError"},
		{"not-implemented", "fail"},
		{"not-implemented-any", "fail"},
		{"any-of", "pass"},
		{"all-of", "fail"},
		{"not", "pass"},
		{"dependency", "n/a"},
		{"dependency-absent", "pass"},
		{"serialization", "n/a"},
		{"serialization-or-eq", "pass"},
		{"namespace", "pass"},
		{"variable", "pass"},
		{"param", "pass"},
		{"schema", "n/a"},
		// What this processor cannot evaluate yet in an environment is its own failure, not a missing feature.
		{"environment-fails", "fail"},
	};
	for (const auto& e : expected)
		KX_CHECK_EQ(S(e.first) + " " + v[e.first], S(e.first) + " " + e.second);
	KX_CHECK(v.find("xquery-only") == v.end());	 // not XPath: not run, not counted
	KX_CHECK_EQ(v.size(), sizeof(expected) / sizeof(expected[0]));
}

KX_TEST(qt3compare_reports_regressions)
{
	const std::string dir = FreshFolder("kxtest-qt3compare");
	const std::string header = "verdict\tset\tcase\tdetail\texpression\n";
	Write(dir, "before.tsv", header + "pass\ts\ta\t\t1\npass\ts\tb\t\t1\nfail\ts\tc\tx\t1\n");
	Write(dir, "same.tsv", header + "pass\ts\ta\t\t1\npass\ts\tb\t\t1\npass\ts\tc\t\t1\n");
	Write(dir, "worse.tsv", header + "pass\ts\ta\t\t1\nfail\ts\tb\tx\t1\npass\ts\tc\t\t1\n");
	const auto path = [&](const char* name) { return (std::filesystem::u8path(dir) / name).u8string(); };
	KX_CHECK_EQ(kx::suites::CompareQt3(path("before.tsv"), path("same.tsv")), 0);
	KX_CHECK_EQ(kx::suites::CompareQt3(path("before.tsv"), path("worse.tsv")), 1);
}
