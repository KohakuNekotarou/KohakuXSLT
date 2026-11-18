// Interned names. A node's name is a fingerprint - one number for (namespace URI, local name) -
// plus a prefix code, so names compare as integers. One pool serves one transformation; it is not
// thread-safe.
#pragma once

#include <cstdint>
#include <deque>
#include <string>
#include <string_view>
#include <unordered_map>

namespace kx
{

using Fingerprint = uint32_t;  // (namespace URI, local name)
using PrefixCode = uint32_t;   // 0 is the empty prefix
using UriCode = uint32_t;	   // 0 is "no namespace"

constexpr const char* kXmlNamespace = "http://www.w3.org/XML/1998/namespace";
constexpr const char* kXmlnsNamespace = "http://www.w3.org/2000/xmlns/";

class NamePool
{
public:
	NamePool();
	NamePool(const NamePool&) = delete;
	NamePool& operator=(const NamePool&) = delete;

	UriCode AllocateUri(std::string_view uri);
	PrefixCode AllocatePrefix(std::string_view prefix);
	Fingerprint Allocate(std::string_view uri, std::string_view local);
	Fingerprint Allocate(UriCode uri, std::string_view local);

	// Looks a name up without adding it; false when the pool has never seen it.
	bool Find(std::string_view uri, std::string_view local, Fingerprint& out) const;

	std::string_view Uri(Fingerprint fp) const;
	UriCode UriCodeOf(Fingerprint fp) const;
	std::string_view Local(Fingerprint fp) const;
	std::string_view Prefix(PrefixCode prefix) const;
	std::string_view UriText(UriCode uri) const;

	UriCode XmlUri() const { return xmlUri_; }
	PrefixCode XmlPrefix() const { return xmlPrefix_; }

private:
	struct NameEntry
	{
		UriCode uri;
		std::string local;
	};

	// deques: elements never move, so the string_views handed out stay valid.
	std::deque<std::string> uris_;
	std::unordered_map<std::string_view, UriCode> uriCodes_;
	std::deque<std::string> prefixes_;
	std::unordered_map<std::string_view, PrefixCode> prefixCodes_;
	std::deque<NameEntry> names_;
	std::unordered_map<std::string, Fingerprint> nameCodes_;  // key: uri code, '\x01', local name
	UriCode xmlUri_ = 0;
	PrefixCode xmlPrefix_ = 0;

	static std::string NameKey(UriCode uri, std::string_view local);
};

// The interned name of an element, attribute or processing instruction.
struct NodeName
{
	Fingerprint fp = 0;
	PrefixCode prefix = 0;
};

}	// namespace kx
