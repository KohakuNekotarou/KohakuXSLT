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

}	// namespace

EntityResolver FileEntityResolver()
{
	return [](const std::string& systemId, const std::string& baseUri, std::string& bytes, std::string& resolvedUri,
			  std::string& error) -> FetchResult {
		if (systemId.find('#') != std::string::npos)
		{
			error = "a system identifier cannot have a fragment identifier (#)";
			return FetchResult::Failed;
		}
		std::filesystem::path target;
		if (!AsPath(systemId, target, error))
			return FetchResult::Refused;
		if (!target.is_absolute())
		{
			if (baseUri.empty())
			{
				error = "there is no base URI to resolve it against";
				return FetchResult::Refused;
			}
			std::filesystem::path base;
			if (!AsPath(baseUri, base, error))
			{
				error = "it is relative to " + baseUri + ", and " + error;
				return FetchResult::Refused;
			}
			target = base.parent_path() / target;  // a path with a root directory but no drive keeps the base's drive
		}
		resolvedUri = target.lexically_normal().u8string();
		if (!ReadFile(resolvedUri, bytes, error))
			return FetchResult::Failed;
		return FetchResult::Read;
	};
}

}	// namespace kx::host
