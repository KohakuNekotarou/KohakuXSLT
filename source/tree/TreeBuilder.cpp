#include "tree/TreeBuilder.h"

#include "core/Error.h"

#include <cstdint>
#include <utility>

namespace kx
{

namespace
{

// Offsets into a document's character buffer are 32-bit.
uint32_t CheckedOffset(size_t size, size_t adding)
{
	if (size + adding > UINT32_MAX)
		throw XmlError("XML-LIMIT", "a document's text is limited to 4 GB", std::string(), 1, 1);
	return static_cast<uint32_t>(size);
}

}	// namespace

TreeBuilder::TreeBuilder(NamePool& pool) : doc_(std::make_shared<Document>(pool)) {}

std::shared_ptr<Document> TreeBuilder::Take()
{
	return std::move(doc_);
}

uint32_t TreeBuilder::AddNode(NodeKind kind, NodeName name, std::string_view text)
{
	Document::TreeNode node;
	node.kind = kind;
	node.depth = open_.empty() ? 0 : doc_->nodes_[open_.back().index].depth + 1;
	node.parent = open_.empty() ? Document::kNone : open_.back().index;
	node.next = Document::kNone;
	node.name = name;
	if (!text.empty())
	{
		node.textStart = CheckedOffset(doc_->text_.size(), text.size());
		node.textLength = static_cast<uint32_t>(text.size());
		doc_->text_.append(text);
	}
	const uint32_t index = static_cast<uint32_t>(doc_->nodes_.size());
	doc_->nodes_.push_back(node);
	if (!open_.empty())
	{
		Open& parent = open_.back();
		if (parent.lastChild != Document::kNone)
			doc_->nodes_[parent.lastChild].next = index;
		parent.lastChild = index;
	}
	return index;
}

void TreeBuilder::FlushText()
{
	if (pendingText_.empty())
		return;
	AddNode(NodeKind::Text, NodeName{}, pendingText_);
	pendingText_.clear();
}

void TreeBuilder::StartDocument(std::string_view baseUri)
{
	doc_->baseUri_ = std::string(baseUri);
	const uint32_t index = AddNode(NodeKind::Document, NodeName{}, std::string_view());
	open_.push_back(Open{index, Document::kNone});
}

void TreeBuilder::EndDocument()
{
	FlushText();
	open_.pop_back();
}

void TreeBuilder::StartElement(const NodeName& name, const NamespaceList& declaredHere)
{
	FlushText();
	const uint32_t index = AddNode(NodeKind::Element, name, std::string_view());
	Document::TreeNode& node = doc_->nodes_[index];
	node.firstNamespace = static_cast<uint32_t>(doc_->namespaces_.size());
	node.namespaceCount = static_cast<uint32_t>(declaredHere.size());
	doc_->namespaces_.insert(doc_->namespaces_.end(), declaredHere.begin(), declaredHere.end());
	node.firstAttribute = static_cast<uint32_t>(doc_->attributes_.size());
	node.attributeCount = 0;
	open_.push_back(Open{index, Document::kNone});
}

void TreeBuilder::Attribute(const NodeName& name, std::string_view value, uint8_t flags)
{
	const uint32_t element = open_.back().index;
	Document::AttributeEntry entry;
	entry.name = name;
	entry.element = element;
	entry.valueStart = CheckedOffset(doc_->text_.size(), value.size());
	entry.valueLength = static_cast<uint32_t>(value.size());
	entry.flags = flags;
	doc_->text_.append(value);
	doc_->attributes_.push_back(entry);
	++doc_->nodes_[element].attributeCount;
}

void TreeBuilder::EndStartTag() {}

void TreeBuilder::EndElement()
{
	FlushText();
	open_.pop_back();
}

void TreeBuilder::Characters(std::string_view text)
{
	pendingText_.append(text);
}

void TreeBuilder::Comment(std::string_view text)
{
	FlushText();
	AddNode(NodeKind::Comment, NodeName{}, text);
}

void TreeBuilder::ProcessingInstruction(std::string_view target, std::string_view data)
{
	FlushText();
	const NodeName name{doc_->Pool().Allocate(UriCode(0), target), 0};
	AddNode(NodeKind::ProcessingInstruction, name, data);
}

std::shared_ptr<Document> ParseDocument(std::string_view bytes, const ParseOptions& options, NamePool& pool)
{
	TreeBuilder builder(pool);
	ParseXmlBytes(bytes, options, pool, builder);
	return builder.Take();
}

}	// namespace kx
