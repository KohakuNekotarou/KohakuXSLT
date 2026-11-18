// Writing XML out: the xml output method of XSLT and XQuery Serialization, so far as M0 needs it.
#pragma once

#include "tree/Document.h"
#include "xml/NamePool.h"
#include "xml/Receiver.h"

#include <string>
#include <string_view>
#include <vector>

namespace kx
{

struct SerializeOptions
{
	bool omitXmlDeclaration = false;
};

// Writes Receiver events as UTF-8 XML. A start tag stays open until content or the end comes, so an
// element with no content is written as <a/>. Namespace fixup: a prefix an element or attribute uses
// without a declaration in scope gets one on that element.
class XmlSerializer : public Receiver
{
public:
	XmlSerializer(std::string& out, const NamePool& pool, SerializeOptions options);

	void StartDocument(std::string_view baseUri) override;
	void EndDocument() override;
	void StartElement(const NodeName& name, const NamespaceList& declaredHere) override;
	void Attribute(const NodeName& name, std::string_view value, uint8_t flags) override;
	void EndStartTag() override;
	void EndElement() override;
	void Characters(std::string_view text) override;
	void Comment(std::string_view text) override;
	void ProcessingInstruction(std::string_view target, std::string_view data) override;

private:
	std::string& out_;
	const NamePool& pool_;
	SerializeOptions options_;
	bool started_ = false;	// the XML declaration has been dealt with
	bool tagOpen_ = false;	// "<name ..." written, its '>' not yet
	std::vector<NodeName> open_;
	std::vector<NamespaceBinding> bindings_;  // the declarations written, innermost last
	std::vector<size_t> scopes_;			  // bindings_.size() at each open element

	void Begin();
	void CloseTag();
	void WriteQName(const NodeName& name);
	bool BoundTo(PrefixCode prefix, UriCode uri) const;
	void Declare(PrefixCode prefix, UriCode uri);
};

// Serializes a node (a document, an element and its subtree, or a text, comment or processing
// instruction) without recursion. An element written on its own carries the namespaces it has in scope.
void SerializeNode(const NodeRef& node, const NamePool& pool, const SerializeOptions& options, std::string& out);

}	// namespace kx
