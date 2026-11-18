#include "xml/NamePool.h"

namespace kx
{

NamePool::NamePool()
{
	AllocateUri("");	   // 0: no namespace
	AllocatePrefix("");	   // 0: no prefix
	Allocate(0, "");	   // fingerprint 0: no name (text, comments, documents)
	xmlUri_ = AllocateUri(kXmlNamespace);
	xmlPrefix_ = AllocatePrefix("xml");
}

UriCode NamePool::AllocateUri(std::string_view uri)
{
	const auto it = uriCodes_.find(uri);
	if (it != uriCodes_.end())
		return it->second;
	uris_.emplace_back(uri);
	const UriCode code = static_cast<UriCode>(uris_.size() - 1);
	uriCodes_.emplace(std::string_view(uris_.back()), code);
	return code;
}

PrefixCode NamePool::AllocatePrefix(std::string_view prefix)
{
	const auto it = prefixCodes_.find(prefix);
	if (it != prefixCodes_.end())
		return it->second;
	prefixes_.emplace_back(prefix);
	const PrefixCode code = static_cast<PrefixCode>(prefixes_.size() - 1);
	prefixCodes_.emplace(std::string_view(prefixes_.back()), code);
	return code;
}

std::string NamePool::NameKey(UriCode uri, std::string_view local)
{
	std::string key = std::to_string(uri);
	key += '\x01';
	key.append(local);
	return key;
}

Fingerprint NamePool::Allocate(UriCode uri, std::string_view local)
{
	std::string key = NameKey(uri, local);
	const auto it = nameCodes_.find(key);
	if (it != nameCodes_.end())
		return it->second;
	names_.push_back(NameEntry{uri, std::string(local)});
	const Fingerprint fp = static_cast<Fingerprint>(names_.size() - 1);
	nameCodes_.emplace(std::move(key), fp);
	return fp;
}

Fingerprint NamePool::Allocate(std::string_view uri, std::string_view local)
{
	return Allocate(AllocateUri(uri), local);
}

bool NamePool::Find(std::string_view uri, std::string_view local, Fingerprint& out) const
{
	const auto u = uriCodes_.find(uri);
	if (u == uriCodes_.end())
		return false;
	const auto it = nameCodes_.find(NameKey(u->second, local));
	if (it == nameCodes_.end())
		return false;
	out = it->second;
	return true;
}

std::string_view NamePool::Uri(Fingerprint fp) const
{
	return uris_[names_[fp].uri];
}

UriCode NamePool::UriCodeOf(Fingerprint fp) const
{
	return names_[fp].uri;
}

std::string_view NamePool::Local(Fingerprint fp) const
{
	return names_[fp].local;
}

std::string_view NamePool::Prefix(PrefixCode prefix) const
{
	return prefixes_[prefix];
}

std::string_view NamePool::UriText(UriCode uri) const
{
	return uris_[uri];
}

}	// namespace kx
