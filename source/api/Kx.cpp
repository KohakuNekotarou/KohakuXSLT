// The entry points declared in kx/kx.h. Nothing the library throws gets past them.
#include "kx/kx.h"

#include "core/Error.h"
#include "host/FileResolver.h"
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

namespace
{

// Runs work, turning anything it throws into error. True when it returned true.
template <typename Work>
bool Guarded(std::string& error, Work work)
{
	try
	{
		if (!work())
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

std::shared_ptr<Document> ReadDocument(const std::string& path, NamePool& pool, std::string& error)
{
	std::string bytes;
	if (!host::ReadFile(path, bytes, error))
		return nullptr;
	ParseOptions options;
	options.baseUri = path;
	options.decoder = host::WindowsDecodeHook();
	options.resolver = host::FileEntityResolver();
	return ParseDocument(bytes, options, pool);
}

}	// namespace

bool CopyXmlFile(const std::string& inUtf8Path, const std::string& outUtf8Path, std::string& error)
{
	return Guarded(error, [&]() {
		NamePool pool;
		const std::shared_ptr<Document> doc = ReadDocument(inUtf8Path, pool, error);
		if (!doc)
			return false;
		std::string text;
		SerializeNode(doc->Root(), pool, SerializeOptions(), text);
		return host::WriteFile(outUtf8Path, text, error);
	});
}

bool CheckXmlFile(const std::string& utf8Path, std::string& error)
{
	return Guarded(error, [&]() {
		NamePool pool;
		return ReadDocument(utf8Path, pool, error) != nullptr;
	});
}

bool CopyXml(const std::string& inBytes, const std::string& baseUri, std::string& outUtf8, std::string& error)
{
	return Guarded(error, [&]() {
		NamePool pool;
		ParseOptions options;
		options.baseUri = baseUri;
		options.decoder = host::WindowsDecodeHook();
		options.resolver = host::FileEntityResolver();
		const std::shared_ptr<Document> doc = ParseDocument(inBytes, options, pool);
		std::string text;
		SerializeNode(doc->Root(), pool, SerializeOptions(), text);
		outUtf8 = std::move(text);
		return true;
	});
}

}	// namespace kx
