// The functions an expression may call by name: their signatures and implementations (XPath 3.1 section
// 3.1.5), the library of the core functions, and the names F&O 3.1 defines.
#pragma once

#include "xdm/Item.h"
#include "xml/NamePool.h"
#include "xpath/Context.h"
#include "xpath/SequenceTypes.h"

#include <functional>
#include <initializer_list>
#include <memory>
#include <string>
#include <string_view>
#include <unordered_map>
#include <vector>

namespace kx::xpath
{

struct StaticNamespaces;

// What a function knows of the call that made it.
struct CallSite
{
	std::shared_ptr<const StaticNamespaces> namespaces;	 // the static context's (xs:QName(), fn:QName ...)
	std::string baseUri;								 // the static base URI ("" when absent)
	Place at;
};

struct CallContext
{
	DynamicContext& dynamic;
	const CallSite& site;
};

// The arguments come converted to the parameters' types by the function conversion rules.
using FunctionImpl = std::function<xdm::Sequence(CallContext& call, std::vector<xdm::Sequence>& args)>;

struct FunctionDef
{
	std::string uri;
	std::string local;
	std::vector<SeqTypeC> params;
	bool variadic = false;	// the last parameter may repeat (fn:concat): any arity from params.size() up
	FunctionImpl impl;
};

class FunctionLibrary
{
public:
	void Add(FunctionDef def);
	// The function of that name and arity; nullptr when there is none.
	const FunctionDef* Find(std::string_view uri, std::string_view local, size_t arity) const;
	// Whether some arity of that name is here.
	bool HasName(std::string_view uri, std::string_view local) const;

private:
	// key: uri, '\x01', local; the definitions own a fixed place (callers keep pointers to them).
	std::unordered_map<std::string, std::vector<std::unique_ptr<FunctionDef>>> byName_;
};

// Defines uri:local, its parameter types written as XPath writes them ("xs:string?", "item()*").
void Define(FunctionLibrary& library, const char* uri, const char* local, std::initializer_list<const char*> params, FunctionImpl impl,
			bool variadic = false);

// The functions of F&O 3.1 this version has, and the constructor functions of its atomic types. Built once;
// immutable afterwards, so any number of threads may use it.
const FunctionLibrary& CoreFunctions();

// Whether F&O 3.1 defines a function of that name and arity (in the fn, math, map or array namespace).
bool IsSpecFunction(std::string_view uri, std::string_view local, size_t arity);

// The families of core functions, one per source file; CoreFunctions calls each once.
void RegisterCoreFunctions(FunctionLibrary& library);		  // FnCore.cpp
void RegisterConstructorFunctions(FunctionLibrary& library);  // FnConstructors.cpp

// --- Helpers for implementations. ---

xdm::Sequence BooleanValue(bool value);
xdm::Sequence IntegerValue(int64_t value);
xdm::Sequence StringOf(std::string value, xdm::Type type = xdm::Type::String);

// The atomic value of an argument converted to an optional atomic type; nullptr for an empty sequence.
const xdm::Atomic* OptionalAtomic(const xdm::Sequence& arg);

// FOCH0002 unless collation (an xs:string argument) names the Unicode codepoint collation.
void CheckCollation(const xdm::Sequence& collation);

}	// namespace kx::xpath
