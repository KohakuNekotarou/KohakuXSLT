// Calls the C entry points of kohaku_xslt.lib the way an InDesign plug-in does: compiled by MSVC 14.42 with the
// plug-ins' switches (/MD /EHsc /vmg /std:c++17). Exit code 1 when a check failed. build/build.ps1 builds and runs it.
#include "kx/kx_c.h"

#include <cstdio>
#include <cstring>

namespace
{

int failed = 0;

void Check(bool ok, const char* what)
{
	if (!ok)
	{
		std::printf("FAIL %s\n", what);
		++failed;
	}
}

}	// namespace

int main()
{
	const char* version = kx_version();
	Check(version != nullptr && std::strncmp(version, "Kohaku XSLT ", 12) == 0, "kx_version names the library");
	Check(kx_selftest_panic() == -1, "a panic inside the library comes back as -1");
	Check(kx_selftest_panic() == -1, "and again: the library still works after one");
	std::printf("capi: %d failed\n", failed);
	return failed == 0 ? 0 : 1;
}
