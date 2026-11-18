#include "host/FileResolver.h"

#include "host/Files.h"

#include <filesystem>
#include <string>
#include <string_view>

namespace kx::host
{

namespace
{

bool IsAsciiAlpha(char c)
{
	return (c >= 'a' && c <= 'z') || (c >= 'A' && c <= 'Z');
}

bool IsAsciiDigit(char c)
{
	return c >= '0' && c <= '9';
}

int HexValue(char c)
{
	if (IsAsciiDigit(c))
		return c - '0';
	if (c >= 'a' && c <= 'f')
		return c - 'a' + 10;
	if (c >= 'A' && c <= 'F')
		return c - 'A' + 10;
	return -1;
}

// The URI scheme of s, lower-cased, or "" when it has none. A single letter before ':' is a drive, not a scheme.
std::string SchemeOf(std::string_view s)
{
	if (s.empty() || !IsAsciiAlpha(s[0]))
		return std::string();
	size_t i = 1;
	while (i < s.size() && (IsAsciiAlpha(s[i]) || IsAsciiDigit(s[i]) || s[i] == '+' || s[i] == '-' || s[i] == '.'))
		++i;
	if (i < 2 || i >= s.size() || s[i] != ':')
		return std::string();
	std::string scheme(s.substr(0, i));
	for (char& c : scheme)
	{
		if (c >= 'A' && c <= 'Z')
			c = static_cast<char>(c - 'A' + 'a');
	}
	return scheme;
}

// %XX escapes undone (as bytes: the result is UTF-8 when the escapes were). A '%' not followed by two
// hexadecimal digits stays as it is.
std::string PercentDecode(std::string_view s)
{
	std::string out;
	out.reserve(s.size());
	for (size_t i = 0; i < s.size(); ++i)
	{
		if (s[i] == '%' && i + 2 < s.size() && HexValue(s[i + 1]) >= 0 && HexValue(s[i + 2]) >= 0)
		{
			out += static_cast<char>(HexValue(s[i + 1]) * 16 + HexValue(s[i + 2]));
			i += 2;
			continue;
		}
		out += s[i];
	}
	return out;
}

// A file: URI as a path: file:///C:/a%20b/x.dtd -> C:/a b/x.dtd, file://server/share/x -> //server/share/x.
std::string FileUriToPath(std::string_view uri)
{
	std::string_view rest = uri.substr(5);	// after "file:"
	std::string prefix;
	if (rest.compare(0, 2, "//") == 0)
	{
		rest.remove_prefix(2);
		const size_t slash = rest.find('/');
		const std::string_view authority = rest.substr(0, slash);
		rest = slash == std::string_view::npos ? std::string_view() : rest.substr(slash);
		std::string host(authority);
		for (char& c : host)
		{
			if (c >= 'A' && c <= 'Z')
				c = static_cast<char>(c - 'A' + 'a');
		}
		if (!host.empty() && host != "localhost")
			prefix = "//" + std::string(authority);
	}
	// "/C:/x" (or the old "/C|/x") names a drive.
	if (prefix.empty() && rest.size() >= 3 && rest[0] == '/' && IsAsciiAlpha(rest[1]) && (rest[2] == ':' || rest[2] == '|'))
	{
		std::string path = PercentDecode(rest.substr(1));
		path[1] = ':';
		return path;
	}
	return prefix + PercentDecode(rest);
}

// A path or a file: URI as a filesystem path; false (with why) for any other URI.
bool AsPath(const std::string& reference, std::filesystem::path& path, std::string& why)
{
	const std::string scheme = SchemeOf(reference);
	if (scheme.empty())
	{
		path = std::filesystem::u8path(PercentDecode(reference));
		return true;
	}
	if (scheme == "file")
	{
		path = std::filesystem::u8path(FileUriToPath(reference));
		return true;
	}
	why = "only files are read, not " + scheme + ": URIs";
	return false;
}

bool IsSeparator(wchar_t c)
{
	return c == L'\\' || c == L'/';
}

void LowerAscii(std::wstring& s)
{
	for (wchar_t& c : s)
	{
		if (c >= L'A' && c <= L'Z')
			c = static_cast<wchar_t>(c - L'A' + L'a');
	}
}

// \\.\... or \\?\... (either slash): a device or the raw namespace.
bool IsDevicePath(const std::wstring& p)
{
	return p.size() >= 4 && IsSeparator(p[0]) && IsSeparator(p[1]) && (p[2] == L'.' || p[2] == L'?') && IsSeparator(p[3]);
}

// The server of \\server\share\... (either slash), lower-cased; "" for a path on this machine.
std::wstring ServerOf(const std::wstring& p)
{
	if (p.size() < 3 || !IsSeparator(p[0]) || !IsSeparator(p[1]) || IsDevicePath(p))
		return std::wstring();
	size_t end = 2;
	while (end < p.size() && !IsSeparator(p[end]))
		++end;
	std::wstring server = p.substr(2, end - 2);
	LowerAscii(server);
	return server;
}

// A name Windows takes for a device in every folder, whatever extension follows it.
bool IsReservedDeviceName(std::wstring name)
{
	const size_t dot = name.find(L'.');
	if (dot != std::wstring::npos)
		name.resize(dot);
	while (!name.empty() && name.back() == L' ')
		name.pop_back();
	LowerAscii(name);
	if (name == L"con" || name == L"prn" || name == L"aux" || name == L"nul" || name == L"conin$" || name == L"conout$")
		return true;
	if (name.size() == 4 && (name.compare(0, 3, L"com") == 0 || name.compare(0, 3, L"lpt") == 0))
	{
		const wchar_t d = name[3];
		return (d >= L'1' && d <= L'9') || d == L'\x00B9' || d == L'\x00B2' || d == L'\x00B3';	// also COM followed by superscript 1, 2, 3
	}
	return false;
}

std::string Utf8(const std::wstring& s)
{
	return std::filesystem::path(s).u8string();
}

}	// namespace

bool MayReadEntityFile(const std::string& target, const std::string& base, std::string& why)
{
	const std::filesystem::path path = std::filesystem::u8path(target);
	const std::wstring& p = path.native();
	if (IsDevicePath(p))
	{
		why = target + " names a device, not a file";
		return false;
	}
	const std::wstring server = ServerOf(p);
	if (!server.empty() && server != ServerOf(std::filesystem::u8path(base).native()))
	{
		why = target + " is on another machine (" + Utf8(server) + "), and the document is not from there";
		return false;
	}
	if (IsReservedDeviceName(path.filename().native()))
	{
		why = target + " names a device, not a file";
		return false;
	}
	return true;
}

EntityResolver FileEntityResolver(uint64_t maxBytes)
{
	return [maxBytes](const std::string& systemId, const std::string& baseUri, std::string& bytes, std::string& resolvedUri,
					  std::string& error) -> FetchResult {
		if (systemId.find('#') != std::string::npos)
		{
			error = "a system identifier cannot have a fragment identifier (#)";
			return FetchResult::Failed;
		}
		std::filesystem::path target;
		if (!AsPath(systemId, target, error))
			return FetchResult::Refused;
		std::filesystem::path base;
		const bool haveBase = !baseUri.empty() && AsPath(baseUri, base, error);
		if (!target.is_absolute())
		{
			if (baseUri.empty())
			{
				error = "there is no base URI to resolve it against";
				return FetchResult::Refused;
			}
			if (!haveBase)
			{
				error = "it is relative to " + baseUri + ", and " + error;
				return FetchResult::Refused;
			}
			target = base.parent_path() / target;  // a path with a root directory but no drive keeps the base's drive
		}
		resolvedUri = target.lexically_normal().u8string();
		// Before anything touches the path: no other machine, no device.
		if (!MayReadEntityFile(resolvedUri, haveBase ? base.u8string() : std::string(), error))
			return FetchResult::Refused;
		std::error_code ec;
		const std::filesystem::path file = std::filesystem::u8path(resolvedUri);
		if (!std::filesystem::is_regular_file(file, ec))
		{
			error = "cannot open " + resolvedUri + (std::filesystem::exists(file, ec) ? " (it is not a file)" : "");
			return FetchResult::Failed;
		}
		const uintmax_t size = std::filesystem::file_size(file, ec);
		if (ec || size > maxBytes)
		{
			error = resolvedUri + " is larger than " + std::to_string(maxBytes) + " bytes";
			return FetchResult::Failed;
		}
		if (!ReadFile(resolvedUri, bytes, error))
			return FetchResult::Failed;
		return FetchResult::Read;
	};
}

}	// namespace kx::host
