// Calls the C entry points of kohaku_xslt.lib the way an InDesign plug-in does: compiled by MSVC 14.42 with the
// plug-ins' switches (/MD /EHsc /vmg /std:c++17), through kx.h as KohakuTest calls it. Exit code 1 when a check
// failed. build/build.ps1 builds and runs it.
#include "kx/kx.h"

#include <cstdio>
#include <cstring>
#include <filesystem>
#include <fstream>
#include <iterator>
#include <string>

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

bool Contains(const std::string& s, const char* part)
{
	return s.find(part) != std::string::npos;
}

std::filesystem::path Utf8Path(const std::string& utf8)
{
	return std::filesystem::u8path(utf8);
}

void WriteBytes(const std::string& utf8Path, const std::string& bytes)
{
	std::ofstream file(Utf8Path(utf8Path), std::ios::binary);
	file << bytes;
}

std::string ReadBytes(const std::string& utf8Path)
{
	std::ifstream file(Utf8Path(utf8Path), std::ios::binary);
	return std::string(std::istreambuf_iterator<char>(file), std::istreambuf_iterator<char>());
}

}	// namespace

int main()
{
	const char* version = kx::Version();
	Check(version != nullptr && std::strncmp(version, "Kohaku XSLT ", 12) == 0, "Version names the library");
	Check(kx_selftest_panic() == -1, "a panic inside the library comes back as -1");
	Check(kx_selftest_panic() == -1, "and again: the library still works after one");

	// In memory: Shift_JIS in, UTF-8 out; a broken document names its place.
	std::string out;
	std::string error;
	Check(kx::CopyXml("<?xml version=\"1.0\" encoding=\"Shift_JIS\"?><a>\x93\xFA</a>", "mem.xml", out, error), "CopyXml reads Shift_JIS");
	Check(out == "<?xml version=\"1.0\" encoding=\"UTF-8\"?><a>\xE6\x97\xA5</a>", "CopyXml writes UTF-8");
	Check(!kx::CopyXml("<a>", "mem.xml", out, error) && Contains(error, "mem.xml:1:4: "), "CopyXml names where the input is wrong");

	// Files with a Japanese name (U+65E5 U+672C and a space) in and out.
	const std::filesystem::path dir = std::filesystem::temp_directory_path() / "kx-test" / "capi";
	std::filesystem::create_directories(dir);
	const std::string folder = dir.u8string();
	const std::string in = folder + "\\\xE6\x97\xA5\xE6\x9C\xAC capi.xml";
	const std::string copy = folder + "\\\xE6\x97\xA5\xE6\x9C\xAC capi.out.xml";
	WriteBytes(in, "<a>\xE6\x97\xA5</a>");
	Check(kx::CheckXmlFile(in, error), "CheckXmlFile reads a Japanese path");
	Check(kx::CopyXmlFile(in, copy, error), "CopyXmlFile copies to a Japanese path");
	Check(ReadBytes(copy) == "<?xml version=\"1.0\" encoding=\"UTF-8\"?><a>\xE6\x97\xA5</a>", "and writes UTF-8 XML");
	WriteBytes(in, "<a>\n<b></a>");
	Check(!kx::CopyXmlFile(in, copy, error) && Contains(error, ":2:4: "), "CopyXmlFile names where the input is wrong");
	Check(!kx::CopyXmlFile(folder + "\\no such file.xml", copy, error) && !error.empty(), "CopyXmlFile reports a missing file");

	// NULL pointers come back as failures with a message, not as crashes.
	char* e = nullptr;
	Check(kx_copy_xml_file(nullptr, nullptr, &e) == 0 && e != nullptr, "a NULL path is a failure");
	kx_free_string(e);
	Check(kx_check_xml_file(nullptr, nullptr) == 0, "a NULL path with no error out");
	char* o = nullptr;
	e = nullptr;
	Check(kx_copy_xml(nullptr, 0, nullptr, &o, &e) == 0 && e != nullptr, "an empty document is a failure");
	kx_free_string(o);
	kx_free_string(e);
	kx_free_string(nullptr);

	std::printf("capi: %d failed\n", failed);
	return failed == 0 ? 0 : 1;
}
