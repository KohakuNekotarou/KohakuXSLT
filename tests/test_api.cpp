#include "Test.h"

#include "host/Files.h"
#include "kx/kx.h"

#include <filesystem>
#include <string>

namespace
{

// A scratch folder of the tests' own under the system's temporary folder, as UTF-8.
std::string ScratchFolder()
{
	const std::filesystem::path folder = std::filesystem::temp_directory_path() / L"kx-test";
	std::filesystem::create_directories(folder);
	return folder.u8string();
}

}	// namespace

KX_TEST(api_version_names_the_library)
{
	KX_CHECK(std::string(kx::Version()).rfind("Kohaku XSLT ", 0) == 0);
}

KX_TEST(api_copy_file_with_japanese_path)
{
	const std::string folder = ScratchFolder();
	const std::string in = folder + "\\\xE6\x97\xA5\xE6\x9C\xAC a.xml";	 // U+65E5 U+672C, a space
	const std::string out = folder + "\\\xE6\x97\xA5\xE6\x9C\xAC a.out.xml";
	std::string error;
	KX_CHECK(kx::host::WriteFile(in, "<a>\xE6\x97\xA5</a>", error));
	KX_CHECK(kx::CopyXmlFile(in, out, error));
	KX_CHECK_EQ(error, std::string());
	std::string written;
	KX_CHECK(kx::host::ReadFile(out, written, error));
	KX_CHECK_EQ(written, std::string("<?xml version=\"1.0\" encoding=\"UTF-8\"?><a>\xE6\x97\xA5</a>"));
}

KX_TEST(api_copy_xml_in_memory)
{
	std::string out;
	std::string error;
	// Shift_JIS in, UTF-8 out: the host decoder is used as for files.
	KX_CHECK(kx::CopyXml("<?xml version=\"1.0\" encoding=\"Shift_JIS\"?><a>\x93\xFA</a>", "mem.xml", out, error));
	KX_CHECK_EQ(out, std::string("<?xml version=\"1.0\" encoding=\"UTF-8\"?><a>\xE6\x97\xA5</a>"));
	KX_CHECK(!kx::CopyXml("<a>", "mem.xml", out, error));
	KX_CHECK(error.find("mem.xml:1:4: ") != std::string::npos);
}

KX_TEST(api_copy_file_reports_where_the_input_is_wrong)
{
	const std::string folder = ScratchFolder();
	const std::string in = folder + "\\broken.xml";
	std::string error;
	KX_CHECK(kx::host::WriteFile(in, "<a>\n<b></a>", error));
	KX_CHECK(!kx::CopyXmlFile(in, folder + "\\broken.out.xml", error));
	KX_CHECK(error.find(":2:4: ") != std::string::npos);
	KX_CHECK(!kx::CopyXmlFile(folder + "\\no such file.xml", folder + "\\x.xml", error));
	KX_CHECK(!error.empty());
}
