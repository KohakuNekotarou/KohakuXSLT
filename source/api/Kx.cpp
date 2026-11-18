// The entry points declared in kx/kx.h. Nothing the library throws gets past them.
#include "kx/kx.h"

#include "core/Error.h"
#include "host/Files.h"
#include "host/WinDecoder.h"
#include "serialize/XmlSerializer.h"
#include "tree/TreeBuilder.h"

#include <exception>

namespace kx
{

const char* Version()
{
	return "Kohaku XSLT 0.0.1";
}

bool CopyXmlFile(const std::string& inUtf8Path, const std::string& outUtf8Path, std::string& error)
{
	try
	{
		std::string bytes;
		if (!host::ReadFile(inUtf8Path, bytes, error))
			return false;
		NamePool pool;
		ParseOptions options;
		options.baseUri = inUtf8Path;
		options.decoder = host::WindowsDecodeHook();
		const std::shared_ptr<Document> doc = ParseDocument(bytes, options, pool);
		std::string text;
		SerializeNode(doc->Root(), pool, SerializeOptions(), text);
		if (!host::WriteFile(outUtf8Path, text, error))
			return false;
		error.clear();
		return true;
	}
	catch (const XmlError& e)
	{
		error = e.Describe();
	}
	catch (const std::exception& e)
	{
		error = e.what();
	}
	catch (...)
	{
		error = "an error of an unknown kind";
	}
	return false;
}

}	// namespace kx
