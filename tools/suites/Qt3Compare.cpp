// "kxtest qt3compare <before.tsv> <after.tsv>": two qt3run results side by side.
#include "suites/Qt3Run.h"

#include "host/Files.h"
#include "suites/SuiteXml.h"

#include <map>
#include <sstream>
#include <string>
#include <vector>

namespace kx::suites
{

namespace
{

// "set\tcase" -> verdict, from a qt3run TSV (its header skipped). False when it cannot be read.
bool ReadVerdicts(const std::string& path, std::map<std::string, std::string>& out)
{
	std::string text;
	std::string error;
	if (!host::ReadFile(path, text, error))
	{
		Print("cannot read\t" + error);
		return false;
	}
	std::istringstream lines(text);
	std::string line;
	std::getline(lines, line);
	while (std::getline(lines, line))
	{
		const size_t a = line.find('\t');
		const size_t b = line.find('\t', a == std::string::npos ? a : a + 1);
		const size_t c = line.find('\t', b == std::string::npos ? b : b + 1);
		if (c == std::string::npos)
			continue;
		out[line.substr(a + 1, c - a - 1)] = line.substr(0, a);
	}
	return true;
}

}	// namespace

int CompareQt3(const std::string& beforeTsv, const std::string& afterTsv)
{
	std::map<std::string, std::string> before;
	std::map<std::string, std::string> after;
	if (!ReadVerdicts(beforeTsv, before) || !ReadVerdicts(afterTsv, after))
		return 1;
	std::vector<std::string> regressions;
	size_t gains = 0;
	size_t passBefore = 0;
	size_t passAfter = 0;
	for (const auto& b : before)
	{
		if (b.second != "pass")
			continue;
		++passBefore;
		const auto a = after.find(b.first);
		if (a == after.end() || a->second != "pass")
			regressions.push_back(b.first + "\t" + (a == after.end() ? std::string("(missing)") : a->second));
	}
	for (const auto& a : after)
	{
		if (a.second != "pass")
			continue;
		++passAfter;
		const auto b = before.find(a.first);
		if (b == before.end() || b->second != "pass")
			++gains;
	}
	Print("pass before\t" + std::to_string(passBefore));
	Print("pass after\t" + std::to_string(passAfter));
	Print("new passes\t" + std::to_string(gains));
	Print("regressions\t" + std::to_string(regressions.size()));
	for (size_t i = 0; i < regressions.size() && i < 50; ++i)
		Print("  " + regressions[i]);
	return regressions.empty() ? 0 : 1;
}

}	// namespace kx::suites
