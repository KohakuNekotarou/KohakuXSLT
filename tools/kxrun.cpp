// kxrun: the command-line front of Kohaku XSLT. Arguments and output are UTF-8 (any path works).
//   kxrun version                 the library's name and version
//   kxrun copy <in> <out>         reads an XML file and writes it back out as UTF-8 XML
//   kxrun wf <file-or-folder>     checks well-formedness (a folder: every .xml .xsl .xslt .xsd under it)
#include "kx/kx.h"

#include "core/Error.h"
#include "host/Files.h"
#include "host/WinDecoder.h"
#include "tree/TreeBuilder.h"

#include <windows.h>

#include <cstdio>
#include <exception>
#include <filesystem>
#include <string>
#include <vector>

namespace
{

std::string ToUtf8(const wchar_t* text)
{
	const int length = WideCharToMultiByte(CP_UTF8, 0, text, -1, nullptr, 0, nullptr, nullptr);
	if (length <= 1)
		return std::string();
	std::string out(static_cast<size_t>(length - 1), '\0');
	WideCharToMultiByte(CP_UTF8, 0, text, -1, out.data(), length, nullptr, nullptr);
	return out;
}

void Print(const std::string& line)
{
	std::fwrite(line.data(), 1, line.size(), stdout);
	std::fputc('\n', stdout);
}

int Usage()
{
	Print("usage: kxrun version | copy <in> <out> | wf <file-or-folder>");
	return 2;
}

// One file: "" when it is well-formed, else what is wrong.
std::string CheckWellFormed(const std::string& path)
{
	try
	{
		std::string bytes;
		std::string error;
		if (!kx::host::ReadFile(path, bytes, error))
			return error;
		kx::NamePool pool;
		kx::ParseOptions options;
		options.baseUri = path;
		options.decoder = kx::host::WindowsDecodeHook();
		kx::ParseDocument(bytes, options, pool);
		return std::string();
	}
	catch (const kx::XmlError& e)
	{
		return e.Describe();
	}
	catch (const std::exception& e)
	{
		return path + ": " + e.what();
	}
}

int WellFormed(const std::string& target)
{
	std::vector<std::string> files;
	const std::filesystem::path root = std::filesystem::u8path(target);
	std::error_code ec;
	if (std::filesystem::is_directory(root, ec))
	{
		for (const auto& entry : std::filesystem::recursive_directory_iterator(root, ec))
		{
			if (!entry.is_regular_file())
				continue;
			std::wstring ext = entry.path().extension().wstring();
			for (wchar_t& c : ext)
				c = static_cast<wchar_t>(towlower(c));
			if (ext == L".xml" || ext == L".xsl" || ext == L".xslt" || ext == L".xsd")
				files.push_back(entry.path().u8string());
		}
	}
	else
	{
		files.push_back(target);
	}
	size_t bad = 0;
	for (const std::string& f : files)
	{
		const std::string problem = CheckWellFormed(f);
		if (!problem.empty())
		{
			++bad;
			Print(problem);
		}
	}
	Print(std::to_string(files.size()) + " files, " + std::to_string(bad) + " not well-formed");
	return bad == 0 ? 0 : 1;
}

}	// namespace

int wmain(int argc, wchar_t** argv)
{
	SetConsoleOutputCP(CP_UTF8);
	std::vector<std::string> args;
	for (int i = 1; i < argc; ++i)
		args.push_back(ToUtf8(argv[i]));
	if (args.empty())
		return Usage();
	if (args[0] == "version" && args.size() == 1)
	{
		Print(kx::Version());
		return 0;
	}
	if (args[0] == "copy" && args.size() == 3)
	{
		std::string error;
		if (kx::CopyXmlFile(args[1], args[2], error))
			return 0;
		Print(error);
		return 1;
	}
	if (args[0] == "wf" && args.size() == 2)
		return WellFormed(args[1]);
	return Usage();
}
