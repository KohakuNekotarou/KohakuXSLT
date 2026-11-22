#include "xpath/Functions.h"

#include "core/Error.h"
#include "xdm/Type.h"

#include <cstring>
#include <utility>
#include <variant>

namespace kx::xpath
{

namespace
{

std::string Key(std::string_view uri, std::string_view local)
{
	std::string key(uri);
	key += '\x01';
	key += local;
	return key;
}

struct SpecFunction
{
	const char* prefix;	 // fn, math, map or array
	const char* local;
	int minArity;
	int maxArity;  // -1: any number from minArity up
};

// Every function of F&O 3.1 with its arities, taken from the signatures in the specification's text
// (work/xslt3/specs/xpath-functions-31.html, 2017-03-21).
constexpr SpecFunction kSpecFunctions[] = {
	{"array", "append", 2, 2}, {"array", "filter", 2, 2}, {"array", "flatten", 1, 1}, {"array", "fold-left", 3, 3},
	{"array", "fold-right", 3, 3}, {"array", "for-each", 2, 2}, {"array", "for-each-pair", 3, 3},
	{"array", "get", 2, 2}, {"array", "head", 1, 1}, {"array", "insert-before", 3, 3}, {"array", "join", 1, 1},
	{"array", "put", 3, 3}, {"array", "remove", 2, 2}, {"array", "reverse", 1, 1}, {"array", "size", 1, 1},
	{"array", "sort", 1, 3}, {"array", "subarray", 2, 3}, {"array", "tail", 1, 1}, {"fn", "QName", 2, 2},
	{"fn", "abs", 1, 1}, {"fn", "adjust-date-to-timezone", 1, 2}, {"fn", "adjust-dateTime-to-timezone", 1, 2},
	{"fn", "adjust-time-to-timezone", 1, 2}, {"fn", "analyze-string", 2, 3}, {"fn", "apply", 2, 2},
	{"fn", "available-environment-variables", 0, 0}, {"fn", "avg", 1, 1}, {"fn", "base-uri", 0, 1},
	{"fn", "boolean", 1, 1}, {"fn", "ceiling", 1, 1}, {"fn", "codepoint-equal", 2, 2},
	{"fn", "codepoints-to-string", 1, 1}, {"fn", "collation-key", 1, 2}, {"fn", "collection", 0, 1},
	{"fn", "compare", 2, 3}, {"fn", "concat", 2, -1}, {"fn", "contains", 2, 3}, {"fn", "contains-token", 2, 3},
	{"fn", "count", 1, 1}, {"fn", "current-date", 0, 0}, {"fn", "current-dateTime", 0, 0},
	{"fn", "current-time", 0, 0}, {"fn", "data", 0, 1}, {"fn", "dateTime", 2, 2}, {"fn", "day-from-date", 1, 1},
	{"fn", "day-from-dateTime", 1, 1}, {"fn", "days-from-duration", 1, 1}, {"fn", "deep-equal", 2, 3},
	{"fn", "default-collation", 0, 0}, {"fn", "default-language", 0, 0}, {"fn", "distinct-values", 1, 2},
	{"fn", "doc", 1, 1}, {"fn", "doc-available", 1, 1}, {"fn", "document-uri", 0, 1}, {"fn", "element-with-id", 1, 2},
	{"fn", "empty", 1, 1}, {"fn", "encode-for-uri", 1, 1}, {"fn", "ends-with", 2, 3},
	{"fn", "environment-variable", 1, 1}, {"fn", "error", 0, 3}, {"fn", "escape-html-uri", 1, 1},
	{"fn", "exactly-one", 1, 1}, {"fn", "exists", 1, 1}, {"fn", "false", 0, 0}, {"fn", "filter", 2, 2},
	{"fn", "floor", 1, 1}, {"fn", "fold-left", 3, 3}, {"fn", "fold-right", 3, 3}, {"fn", "for-each", 2, 2},
	{"fn", "for-each-pair", 3, 3}, {"fn", "format-date", 2, 5}, {"fn", "format-dateTime", 2, 5},
	{"fn", "format-integer", 2, 3}, {"fn", "format-number", 2, 3}, {"fn", "format-time", 2, 5},
	{"fn", "function-arity", 1, 1}, {"fn", "function-lookup", 2, 2}, {"fn", "function-name", 1, 1},
	{"fn", "generate-id", 0, 1}, {"fn", "has-children", 0, 1}, {"fn", "head", 1, 1},
	{"fn", "hours-from-dateTime", 1, 1}, {"fn", "hours-from-duration", 1, 1}, {"fn", "hours-from-time", 1, 1},
	{"fn", "id", 1, 2}, {"fn", "idref", 1, 2}, {"fn", "implicit-timezone", 0, 0}, {"fn", "in-scope-prefixes", 1, 1},
	{"fn", "index-of", 2, 3}, {"fn", "innermost", 1, 1}, {"fn", "insert-before", 3, 3}, {"fn", "iri-to-uri", 1, 1},
	{"fn", "json-doc", 1, 2}, {"fn", "json-to-xml", 1, 2}, {"fn", "lang", 1, 2}, {"fn", "last", 0, 0},
	{"fn", "load-xquery-module", 1, 2}, {"fn", "local-name", 0, 1}, {"fn", "local-name-from-QName", 1, 1},
	{"fn", "lower-case", 1, 1}, {"fn", "matches", 2, 3}, {"fn", "max", 1, 2}, {"fn", "min", 1, 2},
	{"fn", "minutes-from-dateTime", 1, 1}, {"fn", "minutes-from-duration", 1, 1}, {"fn", "minutes-from-time", 1, 1},
	{"fn", "month-from-date", 1, 1}, {"fn", "month-from-dateTime", 1, 1}, {"fn", "months-from-duration", 1, 1},
	{"fn", "name", 0, 1}, {"fn", "namespace-uri", 0, 1}, {"fn", "namespace-uri-for-prefix", 2, 2},
	{"fn", "namespace-uri-from-QName", 1, 1}, {"fn", "nilled", 0, 1}, {"fn", "node-name", 0, 1},
	{"fn", "normalize-space", 0, 1}, {"fn", "normalize-unicode", 1, 2}, {"fn", "not", 1, 1}, {"fn", "number", 0, 1},
	{"fn", "one-or-more", 1, 1}, {"fn", "outermost", 1, 1}, {"fn", "parse-ietf-date", 1, 1}, {"fn", "parse-json", 1, 2},
	{"fn", "parse-xml", 1, 1}, {"fn", "parse-xml-fragment", 1, 1}, {"fn", "path", 0, 1}, {"fn", "position", 0, 0},
	{"fn", "prefix-from-QName", 1, 1}, {"fn", "random-number-generator", 0, 1}, {"fn", "remove", 2, 2},
	{"fn", "replace", 3, 4}, {"fn", "resolve-QName", 2, 2}, {"fn", "resolve-uri", 1, 2}, {"fn", "reverse", 1, 1},
	{"fn", "root", 0, 1}, {"fn", "round", 1, 2}, {"fn", "round-half-to-even", 1, 2}, {"fn", "seconds-from-dateTime", 1, 1},
	{"fn", "seconds-from-duration", 1, 1}, {"fn", "seconds-from-time", 1, 1}, {"fn", "serialize", 1, 2},
	{"fn", "sort", 1, 3}, {"fn", "starts-with", 2, 3}, {"fn", "static-base-uri", 0, 0}, {"fn", "string", 0, 1},
	{"fn", "string-join", 1, 2}, {"fn", "string-length", 0, 1}, {"fn", "string-to-codepoints", 1, 1},
	{"fn", "subsequence", 2, 3}, {"fn", "substring", 2, 3}, {"fn", "substring-after", 2, 3},
	{"fn", "substring-before", 2, 3}, {"fn", "sum", 1, 2}, {"fn", "tail", 1, 1}, {"fn", "timezone-from-date", 1, 1},
	{"fn", "timezone-from-dateTime", 1, 1}, {"fn", "timezone-from-time", 1, 1}, {"fn", "tokenize", 1, 3},
	{"fn", "trace", 1, 2}, {"fn", "transform", 1, 1}, {"fn", "translate", 3, 3}, {"fn", "true", 0, 0},
	{"fn", "unordered", 1, 1}, {"fn", "unparsed-text", 1, 2}, {"fn", "unparsed-text-available", 1, 2},
	{"fn", "unparsed-text-lines", 1, 2}, {"fn", "upper-case", 1, 1}, {"fn", "uri-collection", 0, 1},
	{"fn", "xml-to-json", 1, 2}, {"fn", "year-from-date", 1, 1}, {"fn", "year-from-dateTime", 1, 1},
	{"fn", "years-from-duration", 1, 1}, {"fn", "zero-or-one", 1, 1}, {"map", "contains", 2, 2},
	{"map", "entry", 2, 2}, {"map", "find", 2, 2}, {"map", "for-each", 2, 2}, {"map", "get", 2, 2},
	{"map", "keys", 1, 1}, {"map", "merge", 1, 2}, {"map", "put", 3, 3}, {"map", "remove", 2, 2},
	{"map", "size", 1, 1}, {"math", "acos", 1, 1}, {"math", "asin", 1, 1}, {"math", "atan", 1, 1},
	{"math", "atan2", 2, 2}, {"math", "cos", 1, 1}, {"math", "exp", 1, 1}, {"math", "exp10", 1, 1},
	{"math", "log", 1, 1}, {"math", "log10", 1, 1}, {"math", "pi", 0, 0}, {"math", "pow", 2, 2},
	{"math", "sin", 1, 1}, {"math", "sqrt", 1, 1}, {"math", "tan", 1, 1},
};

const char* PrefixOf(std::string_view uri)
{
	if (uri == kFnNamespace)
		return "fn";
	if (uri == kMathNamespace)
		return "math";
	if (uri == kMapNamespace)
		return "map";
	if (uri == kArrayNamespace)
		return "array";
	return nullptr;
}

// The library's own pool, for the names in signature types (kind tests: no names are used there).
NamePool& SignaturePool()
{
	static NamePool pool;
	return pool;
}

}	// namespace

void FunctionLibrary::Add(FunctionDef def)
{
	byName_[Key(def.uri, def.local)].push_back(std::make_unique<FunctionDef>(std::move(def)));
}

const FunctionDef* FunctionLibrary::Find(std::string_view uri, std::string_view local, size_t arity) const
{
	const auto it = byName_.find(Key(uri, local));
	if (it == byName_.end())
		return nullptr;
	for (const std::unique_ptr<FunctionDef>& def : it->second)
	{
		if (def->params.size() == arity || (def->variadic && arity >= def->params.size()))
			return def.get();
	}
	return nullptr;
}

bool FunctionLibrary::HasName(std::string_view uri, std::string_view local) const
{
	return byName_.count(Key(uri, local)) != 0;
}

void Define(FunctionLibrary& library, const char* uri, const char* local, std::initializer_list<const char*> params, FunctionImpl impl, bool variadic)
{
	static const StaticContext sc;
	FunctionDef def;
	def.uri = uri;
	def.local = local;
	for (const char* p : params)
		def.params.push_back(ParseResolvedSequenceType(p, sc, SignaturePool()));
	def.variadic = variadic;
	def.impl = std::move(impl);
	library.Add(std::move(def));
}

const FunctionLibrary& CoreFunctions()
{
	static const FunctionLibrary library = [] {
		FunctionLibrary lib;
		RegisterCoreFunctions(lib);
		RegisterConstructorFunctions(lib);
		return lib;
	}();
	return library;
}

bool IsSpecFunction(std::string_view uri, std::string_view local, size_t arity)
{
	const char* prefix = PrefixOf(uri);
	if (prefix == nullptr)
		return false;
	for (const SpecFunction& f : kSpecFunctions)
	{
		if (std::strcmp(f.prefix, prefix) == 0 && local == f.local)
			return arity >= static_cast<size_t>(f.minArity) && (f.maxArity < 0 || arity <= static_cast<size_t>(f.maxArity));
	}
	return false;
}

xdm::Sequence BooleanValue(bool value)
{
	return {xdm::Atomic::FromBoolean(value)};
}

xdm::Sequence IntegerValue(int64_t value)
{
	return {xdm::Atomic::FromInteger(kx::Integer(value))};
}

xdm::Sequence StringOf(std::string value, xdm::Type type)
{
	return {xdm::Atomic::FromString(std::move(value), type)};
}

const xdm::Atomic* OptionalAtomic(const xdm::Sequence& arg)
{
	return arg.empty() ? nullptr : std::get_if<xdm::Atomic>(&arg.front());
}

void CheckCollation(const xdm::Sequence& collation)
{
	const xdm::Atomic* uri = OptionalAtomic(collation);
	if (uri != nullptr && uri->AsString() != kCodepointCollation)
		throw XPathError("FOCH0002", "the collation " + uri->AsString() + " is not supported", 0, 0);
}

}	// namespace kx::xpath
