// kxrun: the command-line front of Kohaku XSLT.
//   kxrun version          the library's name and version
#include "kx/kx.h"

#include <cstdio>
#include <cstring>

namespace
{

int Usage()
{
	std::printf("usage: kxrun version\n");
	return 2;
}

}	// namespace

int main(int argc, char** argv)
{
	if (argc < 2)
		return Usage();
	if (std::strcmp(argv[1], "version") == 0 && argc == 2)
	{
		std::printf("%s\n", kx::Version());
		return 0;
	}
	return Usage();
}
