#include "Test.h"

#include "host/Files.h"
#include "suites/Qt3.h"

#include <filesystem>
#include <string>
#include <vector>

namespace
{

// A small suite in the shape of w3c/qt3tests, written to a temporary folder; returns its root (UTF-8).
std::string SampleSuite()
{
	const std::filesystem::path root = std::filesystem::temp_directory_path() / L"kx-test" / L"qt3";
	std::filesystem::create_directories(root / L"a");
	std::string error;
	kx::host::WriteFile((root / L"catalog.xml").u8string(),
						"<catalog xmlns='http://www.w3.org/2010/09/qt-fots-catalog' test-suite='QT3' version='x'>"
						"<test-set name='set-a' file='a/set-a.xml'/></catalog>",
						error);
	kx::host::WriteFile((root / L"a" / L"set-a.xml").u8string(),
						"<test-set xmlns='http://www.w3.org/2010/09/qt-fots-catalog' name='set-a'>"
						"<description>sample</description>"
						"<dependency type='spec' value='XP20+ XQ10+'/>"
						"<test-case name='ok-1'><description>d</description><test>1 + 1</test>"
						"<result><assert-eq>2</assert-eq></result></test-case>"
						"<test-case name='syntax-1'><test>1 +</test><result><error code='XPST0003'/></result></test-case>"
						"<test-case name='either-1'><test>a</test>"
						"<result><any-of><assert-empty/><error code='XPDY0002'/></any-of></result></test-case>"
						"<test-case name='xq-only'><dependency type='spec' value='XQ30+'/><test>1</test>"
						"<result><error code='XQST0031'/></result></test-case>"
						"<test-case name='file-1'><test file='x.xq'/><result><assert-true/></result></test-case>"
						"<test-case name='errors-only'><test><![CDATA[1 <]]></test>"
						"<result><any-of><error code='XPST0003'/><error code='XPTY0004'/></any-of></result></test-case>"
						"</test-set>",
						error);
	return root.u8string();
}

}	// namespace

KX_TEST(qt3_reads_cases_and_expected_errors)
{
	std::string error;
	const std::vector<kx::suites::Qt3Case> cases = kx::suites::ReadQt3(SampleSuite(), error);
	KX_CHECK_EQ(error, std::string());
	KX_CHECK_EQ(cases.size(), size_t(6));
	if (cases.size() != 6)
		return;
	KX_CHECK_EQ(cases[0].set, std::string("set-a"));
	KX_CHECK_EQ(cases[0].name, std::string("ok-1"));
	KX_CHECK_EQ(cases[0].expression, std::string("1 + 1"));
	KX_CHECK(!cases[0].fromFile);
	KX_CHECK(cases[0].expectedErrors.empty());
	KX_CHECK(!cases[0].errorOnly);
	KX_CHECK_EQ(cases[0].spec, std::string("XP20+ XQ10+"));
	KX_CHECK_EQ(cases[1].expectedErrors.size(), size_t(1));
	KX_CHECK(cases[1].errorOnly);
	KX_CHECK_EQ(cases[2].expectedErrors.size(), size_t(1));
	KX_CHECK(!cases[2].errorOnly);
	KX_CHECK_EQ(cases[3].spec, std::string("XQ30+"));	// the case's own spec wins
	KX_CHECK(cases[4].fromFile);
	KX_CHECK_EQ(cases[5].expression, std::string("1 <"));
	KX_CHECK_EQ(cases[5].expectedErrors.size(), size_t(2));
	KX_CHECK(cases[5].errorOnly);
}

KX_TEST(qt3_applies_to_xpath31)
{
	using kx::suites::AppliesToXPath31;
	KX_CHECK(AppliesToXPath31("XP20+ XQ10+"));
	KX_CHECK(AppliesToXPath31("XP31"));
	KX_CHECK(AppliesToXPath31("XP30+ XQ30+"));
	KX_CHECK(AppliesToXPath31("XP10+"));
	KX_CHECK(!AppliesToXPath31("XQ10+"));
	KX_CHECK(!AppliesToXPath31("XP30"));
	KX_CHECK(!AppliesToXPath31("XP20 XQ10"));
	// No spec dependency: no restriction (qt3tests guide/running.html - every dependency is in the metadata).
	KX_CHECK(AppliesToXPath31(""));
}

KX_TEST(qt3_classifies_parse_outcomes)
{
	using kx::suites::ClassifyParse;
	kx::suites::Qt3Case value;
	KX_CHECK_EQ(std::string(ClassifyParse(value, "")), std::string("parsed"));
	KX_CHECK_EQ(std::string(ClassifyParse(value, "XPST0003")), std::string("should-parse"));
	kx::suites::Qt3Case syntax;
	syntax.expectedErrors = {"XPST0003"};
	syntax.errorOnly = true;
	KX_CHECK_EQ(std::string(ClassifyParse(syntax, "XPST0003")), std::string("rejected"));
	KX_CHECK_EQ(std::string(ClassifyParse(syntax, "")), std::string("should-reject"));
	// Either a syntax error or a type error: a parser that reads it is right too (static analysis may raise XPTY0004).
	kx::suites::Qt3Case either;
	either.expectedErrors = {"XPST0003", "XPTY0004"};
	either.errorOnly = true;
	KX_CHECK_EQ(std::string(ClassifyParse(either, "")), std::string("parsed"));
	KX_CHECK_EQ(std::string(ClassifyParse(either, "XPST0003")), std::string("rejected"));
	kx::suites::Qt3Case anyError;
	anyError.expectedErrors = {"*"};
	anyError.errorOnly = true;
	KX_CHECK_EQ(std::string(ClassifyParse(anyError, "XPST0003")), std::string("rejected"));
}
