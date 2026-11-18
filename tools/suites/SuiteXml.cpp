#include "suites/SuiteXml.h"

#include "core/Error.h"
#include "host/FileResolver.h"
#include "host/Files.h"
#include "host/WinDecoder.h"
#include "tree/Axis.h"
#include "tree/TreeBuilder.h"

#include <cstdio>

namespace kx::suites
{

std::shared_ptr<Document> Load(const std::string& path, NamePool& pool, std::string& error)
{
	std::string bytes;
	if (!host::ReadFile(path, bytes, error))
		return nullptr;
	ParseOptions options;
	options.baseUri = path;
	options.decoder = host::WindowsDecodeHook();
	options.resolver = host::FileEntityResolver();
	try
	{
		return ParseDocument(bytes, options, pool);
	}
	catch (const XmlError& e)
	{
		error = e.Describe();
		return nullptr;
	}
}

std::string_view LocalName(const NodeRef& n)
{
	return n.doc->Pool().Local(n.Name().fp);
}

namespace
{

// The index of the element's no-namespace attribute named local, or false.
bool FindAttribute(const NodeRef& element, std::string_view local, uint32_t& index)
{
	const Document& doc = *element.doc;
	const uint32_t first = doc.FirstAttributeOf(element.index);
	for (uint32_t a = first; a < first + doc.AttributeCountOf(element.index); ++a)
	{
		const NodeName name = doc.AttributeName(a);
		if (doc.Pool().UriCodeOf(name.fp) == 0 && doc.Pool().Local(name.fp) == local)
		{
			index = a;
			return true;
		}
	}
	return false;
}

}	// namespace

std::string Attribute(const NodeRef& element, std::string_view local)
{
	uint32_t index = 0;
	if (!FindAttribute(element, local, index))
		return std::string();
	return std::string(element.doc->AttributeValue(index));
}

bool HasAttribute(const NodeRef& element, std::string_view local)
{
	uint32_t index = 0;
	return FindAttribute(element, local, index);
}

std::vector<NodeRef> ChildElements(const NodeRef& parent)
{
	std::vector<NodeRef> children;
	AxisIterator it = IterateAxis(parent, Axis::Child);
	NodeRef n;
	while (it.Next(n))
	{
		if (n.Kind() == NodeKind::Element)
			children.push_back(n);
	}
	return children;
}

void Print(const std::string& line)
{
	std::fwrite(line.data(), 1, line.size(), stdout);
	std::fputc('\n', stdout);
}

}	// namespace kx::suites
