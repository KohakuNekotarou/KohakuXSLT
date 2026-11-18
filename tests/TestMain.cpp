// kxtest: runs the unit tests. "kxtest [--filter <substring>]" runs the tests whose name contains the
// substring; the exit code is 1 when any test failed.
#include "Test.h"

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
	const char* filter = nullptr;
	for (int i = 1; i < argc; ++i)
	{
		if (std::strcmp(argv[i], "--filter") == 0 && i + 1 < argc)
			filter = argv[++i];
		else
		{
			std::printf("usage: kxtest [--filter <substring>]\n");
			return 2;
		}
	}
	return RunTests(filter);
}
