#include "host/Files.h"

#include <filesystem>
#include <fstream>
#include <iterator>

namespace kx::host
{

bool ReadFile(const std::string& utf8Path, std::string& bytes, std::string& error)
{
	std::ifstream in(std::filesystem::u8path(utf8Path), std::ios::binary);
	if (!in)
	{
		error = "cannot open " + utf8Path;
		return false;
	}
	bytes.assign(std::istreambuf_iterator<char>(in), std::istreambuf_iterator<char>());
	if (in.bad())
	{
		error = "cannot read " + utf8Path;
		return false;
	}
	return true;
}

bool WriteFile(const std::string& utf8Path, std::string_view bytes, std::string& error)
{
	std::ofstream out(std::filesystem::u8path(utf8Path), std::ios::binary | std::ios::trunc);
	if (!out)
	{
		error = "cannot create " + utf8Path;
		return false;
	}
	out.write(bytes.data(), static_cast<std::streamsize>(bytes.size()));
	out.close();
	if (!out)
	{
		error = "cannot write " + utf8Path;
		return false;
	}
	return true;
}

}	// namespace kx::host
