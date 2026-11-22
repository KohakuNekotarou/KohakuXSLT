// kxtest: runs the unit tests. "kxtest [--filter <substring>]" runs the tests whose name contains the
// substring; the exit code is 1 when any test failed. "kxtest census <suite root>" counts a W3C test
// suite's cases by dependency and lists the files the parser rejects (tools/suites/Catalog.h);
// "kxtest qt3run" and "kxtest qt3compare" run qt3tests and compare two runs (tools/suites/Qt3Run.h).
#include "Test.h"

#include "suites/Catalog.h"
#include "suites/Qt3.h"
#include "suites/Qt3Run.h"

#include <cstdio>
#include <cstring>
#include <exception>
#include <string>
#include <vector>

namespace kxtest
{

namespace
{

struct RunState
{
	const TestCase* current = nullptr;
	std::vector<std::string> failures;	// of the current test
};

RunState gState;

}	// namespace

std::vector<TestCase>& Registry()
{
	static std::vector<TestCase> tests;
	return tests;
}

Registrar::Registrar(const char* name, void (*fn)(), const char* file, int line)
{
	Registry().push_back(TestCase{name, fn, file, line});
}

void ReportFailure(const char* file, int line, const std::string& message)
{
	gState.failures.push_back(std::string(file) + "(" + std::to_string(line) + "): " + message);
}

}	// namespace kxtest

namespace
{

int RunTests(const char* filter)
{
	int passed = 0;
	int failed = 0;
	for (const kxtest::TestCase& test : kxtest::Registry())
	{
		if (filter != nullptr && std::strstr(test.name, filter) == nullptr)
			continue;
		kxtest::gState.current = &test;
		kxtest::gState.failures.clear();
		try
		{
			test.fn();
		}
		catch (const std::exception& e)
		{
			kxtest::ReportFailure(test.file, test.line, std::string("uncaught exception: ") + e.what());
		}
		catch (...)
		{
			kxtest::ReportFailure(test.file, test.line, "uncaught exception of an unknown type");
		}
		if (kxtest::gState.failures.empty())
		{
			++passed;
		}
		else
		{
			++failed;
			std::printf("FAIL %s\n", test.name);
			for (const std::string& f : kxtest::gState.failures)
				std::printf("  %s\n", f.c_str());
		}
	}
	std::printf("%d passed, %d failed\n", passed, failed);
	return failed == 0 ? 0 : 1;
}

}	// namespace

int main(int argc, char** argv)
{
	if (argc == 3 && std::strcmp(argv[1], "census") == 0)
		return kx::suites::RunCensus(argv[2]);
	if (argc == 4 && std::strcmp(argv[1], "qt3parse") == 0)
		return kx::suites::RunQt3Parse(argv[2], argv[3]);
	if (argc >= 4 && std::strcmp(argv[1], "qt3run") == 0)
	{
		kx::suites::Qt3RunOptions options;
		for (int i = 4; i + 1 < argc; i += 2)
		{
			if (std::strcmp(argv[i], "--prefix") == 0)
				options.prefix = argv[i + 1];
			else if (std::strcmp(argv[i], "--set") == 0)
				options.set = argv[i + 1];
			else if (std::strcmp(argv[i], "--case") == 0)
				options.testCase = argv[i + 1];
		}
		return kx::suites::RunQt3(argv[2], argv[3], options);
	}
	if (argc == 4 && std::strcmp(argv[1], "qt3compare") == 0)
		return kx::suites::CompareQt3(argv[2], argv[3]);
	const char* filter = nullptr;
	for (int i = 1; i < argc; ++i)
	{
		if (std::strcmp(argv[i], "--filter") == 0 && i + 1 < argc)
			filter = argv[++i];
		else
		{
			std::printf(
				"usage: kxtest [--filter <substring>] | census <suite root> | qt3parse <qt3tests root> <out.tsv>\n"
				"       | qt3run <qt3tests root> <out.tsv> [--prefix p] [--set s] [--case c] | qt3compare <before.tsv> <after.tsv>\n");
			return 2;
		}
	}
	return RunTests(filter);
}
