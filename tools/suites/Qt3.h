// Reading w3c/qt3tests (the XPath and XQuery test suite) test case by test case, and the parse census
// ("kxtest qt3parse"): every XPath 3.1 expression of the suite read by the parser, each outcome sorted.
#pragma once

#include <string>
#include <vector>

namespace kx::suites
{

struct Qt3Case
{
	std::string set;
	std::string name;
	std::string expression;	 // the <test> element's text
	bool fromFile = false;	 // <test file="..."/>: the expression is in a file (not read here)
	std::vector<std::string> expectedErrors;  // every <error code> in <result>, "*" for any error
	bool errorOnly = false;	 // every acceptable result is an error (an <error>, or an <any-of> of them)
	std::string spec;		 // the spec dependency that applies: the case's own, else its test set's
};

// Every test case of the suite at root (its catalog.xml), in catalog order. A test-set file that cannot be
// read is skipped and named in error (the first one).
std::vector<Qt3Case> ReadQt3(const std::string& root, std::string& error);

// True when a spec dependency's value includes XPath 3.1 - one of its words is XP31, XP31+, XP30+, XP20+ or
// XP10+ - or there is none (no restriction).
bool AppliesToXPath31(const std::string& spec);

// How a parse came out against what the case expects. errorCode: the parser's error, "" when it parsed.
// "parsed" (read, and that is right), "rejected" (refused, and a syntax error is acceptable),
// "should-parse" (refused, but no syntax error is acceptable), "should-reject" (read, but only a syntax error is).
const char* ClassifyParse(const Qt3Case& c, const std::string& errorCode);

// "kxtest qt3parse <qt3tests root> <out.tsv>": parses every XPath 3.1 expression of the suite, writes one
// line per case (class, set, case, expected errors, the parser's message) and prints the counts. Exit code 0.
int RunQt3Parse(const std::string& root, const std::string& outTsv);

}	// namespace kx::suites
