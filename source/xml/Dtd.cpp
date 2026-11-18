#include "xml/Dtd.h"

namespace kx
{

const AttributeDecl* DtdModel::FindAttribute(std::string_view element, std::string_view attr) const
{
	const auto it = attributeLists.find(std::string(element));
	if (it == attributeLists.end())
		return nullptr;
	for (const AttributeDecl& d : it->second)
	{
		if (d.name == attr)
			return &d;
	}
	return nullptr;
}

std::string NormalizeTokenized(std::string_view value)
{
	std::string out;
	out.reserve(value.size());
	bool pendingSpace = false;
	for (const char c : value)
	{
		if (c == ' ')
		{
			pendingSpace = !out.empty();
			continue;
		}
		if (pendingSpace)
		{
			out += ' ';
			pendingSpace = false;
		}
		out += c;
	}
	return out;
}

}	// namespace kx
