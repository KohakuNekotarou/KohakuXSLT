// A parsed (or constructed) document: an XDM tree held in arrays, read-only once built.
//
// The tree's nodes - document, elements, text, comments, processing instructions - are one array
// in document order (pre-order), so a node's descendants are the entries after it whose depth is
// greater, and its first child is the next entry when that one is deeper. Attributes and namespace
// declarations are separate arrays, each element's run contiguous. Names are interned in the
// NamePool the document was built with.
#pragma once

#include "xml/NamePool.h"
#include "xml/Receiver.h"

#include <cstdint>
#include <memory>
#include <optional>
#include <string>
#include <string_view>
#include <vector>

namespace kx
{

enum class NodeKind : uint8_t
{
	Document,
	Element,
	Attribute,
	Text,
	Comment,
	ProcessingInstruction,
	Namespace,
};

class Document;

// A node of a Document. slot -1 is the tree node at index; slot >= 0 is the attribute with that index
// (index is then its element); slot <= -2 is the namespace node of element index whose prefix code is -2 - slot.
struct NodeRef
{
	const Document* doc = nullptr;
	uint32_t index = 0;
	int32_t slot = -1;

	NodeKind Kind() const;
	// Elements, attributes and processing instructions have names; a namespace node's name is its prefix
	// (no namespace); everything else has fingerprint 0.
	NodeName Name() const;
	std::string StringValue() const;
	std::optional<NodeRef> Parent() const;

	bool IsTreeNode() const { return slot == -1; }
	bool IsAttribute() const { return slot >= 0; }
	bool IsNamespace() const { return slot <= -2; }

	bool operator==(const NodeRef& other) const { return doc == other.doc && index == other.index && slot == other.slot; }
	bool operator!=(const NodeRef& other) const { return !(*this == other); }
};

// Document order: < 0 when a comes first, 0 when they are the same node. Nodes of different
// documents order by the documents' numbers.
int CompareOrder(const NodeRef& a, const NodeRef& b);

class Document
{
public:
	static constexpr uint32_t kNone = 0xFFFFFFFFu;

	explicit Document(NamePool& pool);

	NamePool& Pool() const { return *pool_; }
	uint64_t DocumentNumber() const { return number_; }
	const std::string& BaseUri() const { return baseUri_; }

	size_t NodeCount() const { return nodes_.size(); }
	NodeRef Node(uint32_t index) const { return NodeRef{this, index, -1}; }
	NodeRef Root() const { return Node(0); }
	// The first element child of the root, or the root itself when there is none.
	NodeRef DocumentElement() const;

	NodeKind KindOf(uint32_t i) const { return nodes_[i].kind; }
	uint32_t DepthOf(uint32_t i) const { return nodes_[i].depth; }
	uint32_t ParentOf(uint32_t i) const { return nodes_[i].parent; }
	uint32_t NextSiblingOf(uint32_t i) const { return nodes_[i].next; }
	uint32_t FirstChildOf(uint32_t i) const
	{
		return i + 1 < nodes_.size() && nodes_[i + 1].depth > nodes_[i].depth ? i + 1 : kNone;
	}
	NodeName NameOf(uint32_t i) const { return nodes_[i].name; }
	std::string_view TextOf(uint32_t i) const { return std::string_view(text_).substr(nodes_[i].textStart, nodes_[i].textLength); }

	uint32_t FirstAttributeOf(uint32_t element) const { return nodes_[element].firstAttribute; }
	uint32_t AttributeCountOf(uint32_t element) const { return nodes_[element].attributeCount; }
	NodeRef AttributeNode(uint32_t attribute) const { return NodeRef{this, attributes_[attribute].element, static_cast<int32_t>(attribute)}; }
	NodeName AttributeName(uint32_t attribute) const { return attributes_[attribute].name; }
	std::string_view AttributeValue(uint32_t attribute) const
	{
		return std::string_view(text_).substr(attributes_[attribute].valueStart, attributes_[attribute].valueLength);
	}
	uint8_t AttributeFlags(uint32_t attribute) const { return attributes_[attribute].flags; }

	// The namespace declarations written on an element (not the ones it inherits).
	uint32_t FirstNamespaceOf(uint32_t element) const { return nodes_[element].firstNamespace; }
	uint32_t NamespaceCountOf(uint32_t element) const { return nodes_[element].namespaceCount; }
	NamespaceBinding NamespaceDeclaration(uint32_t n) const { return namespaces_[n]; }

private:
	friend class TreeBuilder;

	struct TreeNode
	{
		NodeKind kind;
		uint32_t depth;
		uint32_t parent;
		uint32_t next;
		NodeName name;
		uint32_t textStart = 0;
		uint32_t textLength = 0;
		uint32_t firstAttribute = 0;
		uint32_t attributeCount = 0;
		uint32_t firstNamespace = 0;
		uint32_t namespaceCount = 0;
	};

	struct AttributeEntry
	{
		NodeName name;
		uint32_t element;
		uint32_t valueStart;
		uint32_t valueLength;
		uint8_t flags;
	};

	NamePool* pool_;
	uint64_t number_;
	std::string baseUri_;
	std::vector<TreeNode> nodes_;
	std::vector<AttributeEntry> attributes_;
	std::vector<NamespaceBinding> namespaces_;
	std::string text_;	// the characters of every text, comment and processing-instruction node and attribute value
};

}	// namespace kx
