#include "Test.h"

#include "kx/kx.h"

#include <string>

KX_TEST(api_version_names_the_library)
{
	KX_CHECK(std::string(kx::Version()).rfind("Kohaku XSLT ", 0) == 0);
}
