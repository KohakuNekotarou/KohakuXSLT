// Running w3c/qt3tests: every test case that applies to XPath 3.1, evaluated in its environment and judged by
// its assertions the way the suite's guide (guide/running.html) and the catalog schema describe them
// ("kxtest qt3run"), and two runs compared ("kxtest qt3compare").
#pragma once

#include <cstddef>
#include <cstdint>
#include <string>

namespace kx::suites
{

struct Qt3RunOptions
{
	std::string prefix;	   // only the test sets whose name starts with it
	std::string set;	   // only this test set
	std::string testCase;  // only this test case
	uint32_t timeLimitMs = 5000;
	size_t maxSequenceLength = 2'000'000;
	bool quiet = false;	 // no summary on stdout
};

// Runs the cases of the suite at root (its catalog.xml) and writes one line per case to outTsv:
// verdict, test set, test case, detail, expression. The verdicts:
//   pass        the assertion holds
//   wrongError  an error was expected and another one was raised (counted apart, as the guide asks)
//   fail        anything else; the detail says what came instead. The library's own errors - KXNI (not built
//               yet), KXLM (a limit) - never count as an expected error.
//   n/a         not run: a dependency or a part of the environment this processor does not provide, or an
//               assertion it cannot judge (serialization-matches)
// Prints the counts (unless quiet): by verdict, by test set prefix, the commonest reasons for fail, the time.
// Exit code 0.
int RunQt3(const std::string& root, const std::string& outTsv, const Qt3RunOptions& options);

// Compares two qt3run TSVs: the cases that passed before and do not now (regressions), and the new passes.
// Exit code 1 when there is a regression.
int CompareQt3(const std::string& beforeTsv, const std::string& afterTsv);

}	// namespace kx::suites
