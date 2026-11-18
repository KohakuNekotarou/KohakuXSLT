// Builds a Document from Receiver events.
#pragma once

#include "tree/Document.h"
#include "xml/XmlParser.h"

#include <memory>
#include <string>
#include <string_view>
#include <vector>

namespace kx
{

// Adjacent character data becomes one text node; empty character data makes no node.
class TreeBuilder : public Receiver
{
public:
	explicit TreeBuilder(NamePool& pool);

	// The document built (call after EndDocument).
	std::shared_ptr<Document> Take();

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
	struct Open
	{
		uint32_t index;
		uint32_t lastChild;
	};

	std::shared_ptr<Document> doc_;
	std::vector<Open> open_;
	std::string pendingText_;

	uint32_t AddNode(NodeKind kind, NodeName name, std::string_view text);
	void FlushText();
};

// Parses bytes (any encoding ParseXmlBytes knows) into a Document. Throws XmlError.
std::shared_ptr<Document> ParseDocument(std::string_view bytes, const ParseOptions& options, NamePool& pool);

}	// namespace kx
