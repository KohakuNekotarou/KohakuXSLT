// The thirteen XPath axes over a Document. Forward axes come in document order, reverse axes
// (parent, ancestor, ancestor-or-self, preceding-sibling, preceding) nearest first, as XPath's
// steps deliver them before sorting.
#pragma once

#include "tree/Document.h"

#include <cstdint>
#include <vector>

namespace kx
{

enum class Axis
{
	Child,
	Descendant,
	DescendantOrSelf,
	Parent,
	Ancestor,
	AncestorOrSelf,
	FollowingSibling,
	PrecedingSibling,
	Following,
	Preceding,
	Attribute,
	Namespace,
	Self,
};

class AxisIterator
{
public:
	AxisIterator() = default;

	// The next node on the axis; false when there are no more.
	bool Next(NodeRef& out);

private:
	friend AxisIterator IterateAxis(const NodeRef& origin, Axis axis);

	enum class Mode
	{
		Empty,
		Single,			 // one node
		Siblings,		 // tree nodes along next-sibling links
		Descendants,	 // tree nodes after cursor_ while deeper than depth_
		Forward,		 // every tree node from cursor_ to the end
		Parents,		 // tree nodes along parent links
		Preceding,		 // tree nodes before cursor_, nearest first, skipping ancestors
		Attributes,		 // attribute entries cursor_ .. end_
		List,			 // nodes worked out in advance
	};

	Mode mode_ = Mode::Empty;
	const Document* doc_ = nullptr;
	bool pendingSelf_ = false;	// the origin comes first (the -or-self axes)
	NodeRef self_;
	uint32_t cursor_ = 0;
	uint32_t end_ = 0;
	uint32_t depth_ = 0;
	uint32_t nextAncestor_ = 0;
	int64_t back_ = 0;	// Preceding's cursor (it runs below 0)
	std::vector<NodeRef> list_;
	size_t listPos_ = 0;
};

AxisIterator IterateAxis(const NodeRef& origin, Axis axis);

// The namespace bindings in scope at an element - what its namespace axis holds: every prefix bound
// (the innermost declaration wins), always xml, never an undeclared default. Ordered by prefix code.
std::vector<NamespaceBinding> InScopeBindings(const Document& doc, uint32_t element);

}	// namespace kx
