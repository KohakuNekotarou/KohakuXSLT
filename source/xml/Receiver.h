// The events a parsed document (or, later, a transformation's result) is delivered as.
#pragma once

#include "xml/NamePool.h"

#include <cstdint>
#include <string_view>
#include <vector>

namespace kx
{

// A namespace declaration: prefix code 0 with a URI code is a default namespace; URI code 0 undeclares it.
struct NamespaceBinding
{
	PrefixCode prefix = 0;
	UriCode uri = 0;
};

using NamespaceList = std::vector<NamespaceBinding>;

// Attribute flags, from the DTD (and xml:id).
constexpr uint8_t kAttrIsId = 1;
constexpr uint8_t kAttrIsIdrefs = 2;

class Receiver
{
public:
	virtual ~Receiver() = default;

	virtual void StartDocument(std::string_view baseUri) = 0;
	virtual void EndDocument() = 0;
	// declaredHere: the namespace declarations written on this element's start tag.
	virtual void StartElement(const NodeName& name, const NamespaceList& declaredHere) = 0;
	// Every attribute of the element comes between StartElement and EndStartTag.
	virtual void Attribute(const NodeName& name, std::string_view value, uint8_t flags) = 0;
	virtual void EndStartTag() = 0;
	virtual void EndElement() = 0;
	virtual void Characters(std::string_view text) = 0;
	virtual void Comment(std::string_view text) = 0;
	virtual void ProcessingInstruction(std::string_view target, std::string_view data) = 0;
};

}	// namespace kx
