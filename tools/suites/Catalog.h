// Reading the W3C test suites' catalogs: w3c/qt3tests (XPath and XQuery) and w3c/xslt30-test.
// Both list their test sets in catalog.xml (<test-set name file/>); a test set lists its test cases.
// Dependencies come in two forms: <dependency type value satisfied?/> (qt3tests) and
// <dependencies><spec value/><feature value/>...</dependencies> (xslt30-test). A test set's own
// dependencies apply to every case in it.
#pragma once

#include <string>
#include <vector>

namespace kx::suites
{

struct Dependency
{
	std::string type;
	std::string value;
	bool satisfied = true;	// false: the case applies when the dependency is NOT met
};

struct TestCase
{
	std::string set;
	std::string name;
	std::vector<Dependency> dependencies;  // the set's first, then the case's
};

// Every test case of the suite whose catalog is at catalogPath, in catalog order. A test-set file
// that cannot be read is skipped and named in error (the first one); the rest are still read.
std::vector<TestCase> ReadCatalog(const std::string& catalogPath, std::string& error);

// "kxtest census <suite root>": the number of test cases per dependency, as TSV, and every .xml
// .xsl .xslt .xsd file under the root that the parser rejects. Exit code 0.
int RunCensus(const std::string& suiteRoot);

}	// namespace kx::suites
