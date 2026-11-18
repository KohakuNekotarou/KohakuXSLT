// Reading the test suites' own XML files with the library's parser and tree.
#pragma once

#include "tree/Document.h"
#include "xml/NamePool.h"

#include <memory>
#include <string>
#include <string_view>
#include <vector>

namespace kx::suites
{

// The document at path, external DTDs and entities read from files; nullptr with error set when it cannot be read.
std::shared_ptr<Document> Load(const std::string& path, NamePool& pool, std::string& error);

std::string_view LocalName(const NodeRef& n);

// The value of the element's no-namespace attribute named local, or "".
std::string Attribute(const NodeRef& element, std::string_view local);

// True when the element has a no-namespace attribute named local.
bool HasAttribute(const NodeRef& element, std::string_view local);

std::vector<NodeRef> ChildElements(const NodeRef& parent);

// line and a line end to stdout.
void Print(const std::string& line);

}	// namespace kx::suites
