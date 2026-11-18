#include "tree/Axis.h"

#include <algorithm>
#include <utility>

namespace kx
{

namespace
{

bool IsContainer(NodeKind kind)
{
	return kind == NodeKind::Document || kind == NodeKind::Element;
}

// The namespace nodes of element e (see InScopeBindings).
std::vector<NodeRef> InScopeNamespaces(const Document& doc, uint32_t e)
{
	std::vector<NodeRef> nodes;
	for (const NamespaceBinding& b : InScopeBindings(doc, e))
		nodes.push_back(NodeRef{&doc, e, -2 - static_cast<int32_t>(b.prefix)});
	return nodes;
}

}	// namespace

std::vector<NamespaceBinding> InScopeBindings(const Document& doc, uint32_t element)
{
	std::vector<std::pair<PrefixCode, UriCode>> seen;
	for (uint32_t x = element; x != Document::kNone; x = doc.ParentOf(x))
	{
		if (doc.KindOf(x) != NodeKind::Element)
			continue;
		const uint32_t first = doc.FirstNamespaceOf(x);
		for (uint32_t n = first; n < first + doc.NamespaceCountOf(x); ++n)
		{
			const NamespaceBinding b = doc.NamespaceDeclaration(n);
			const bool known = std::any_of(seen.begin(), seen.end(), [&](const auto& s) { return s.first == b.prefix; });
			if (!known)
				seen.emplace_back(b.prefix, b.uri);
		}
	}
	const PrefixCode xml = doc.Pool().XmlPrefix();
	if (!std::any_of(seen.begin(), seen.end(), [&](const auto& s) { return s.first == xml; }))
		seen.emplace_back(xml, doc.Pool().XmlUri());
	std::sort(seen.begin(), seen.end());
	std::vector<NamespaceBinding> bindings;
	for (const auto& s : seen)
	{
		if (s.second == 0)
			continue;  // xmlns="": no default namespace here
		bindings.push_back(NamespaceBinding{s.first, s.second});
	}
	return bindings;
}

AxisIterator IterateAxis(const NodeRef& origin, Axis axis)
{
	AxisIterator it;
	it.doc_ = origin.doc;
	const Document& doc = *origin.doc;
	const bool tree = origin.IsTreeNode();
	const NodeKind kind = origin.Kind();
	switch (axis)
	{
	case Axis::Self:
		it.mode_ = AxisIterator::Mode::Single;
		it.self_ = origin;
		break;
	case Axis::Parent:
		if (const std::optional<NodeRef> parent = origin.Parent())
		{
			it.mode_ = AxisIterator::Mode::Single;
			it.self_ = *parent;
		}
		break;
	case Axis::Child:
		if (tree && IsContainer(kind))
		{
			it.mode_ = AxisIterator::Mode::Siblings;
			it.cursor_ = doc.FirstChildOf(origin.index);
		}
		break;
	case Axis::Descendant:
	case Axis::DescendantOrSelf:
		if (axis == Axis::DescendantOrSelf)
		{
			it.pendingSelf_ = true;
			it.self_ = origin;
		}
		if (tree && IsContainer(kind))
		{
			it.mode_ = AxisIterator::Mode::Descendants;
			it.cursor_ = origin.index + 1;
			it.depth_ = doc.DepthOf(origin.index);
		}
		break;
	case Axis::Ancestor:
	case Axis::AncestorOrSelf:
		if (axis == Axis::AncestorOrSelf)
		{
			it.pendingSelf_ = true;
			it.self_ = origin;
		}
		it.mode_ = AxisIterator::Mode::Parents;
		it.cursor_ = tree ? doc.ParentOf(origin.index) : origin.index;
		break;
	case Axis::FollowingSibling:
		if (tree && origin.index != 0)
		{
			it.mode_ = AxisIterator::Mode::Siblings;
			it.cursor_ = doc.NextSiblingOf(origin.index);
		}
		break;
	case Axis::PrecedingSibling:
		if (tree && doc.ParentOf(origin.index) != Document::kNone)
		{
			for (uint32_t c = doc.FirstChildOf(doc.ParentOf(origin.index)); c != origin.index; c = doc.NextSiblingOf(c))
				it.list_.push_back(doc.Node(c));
			std::reverse(it.list_.begin(), it.list_.end());
			it.mode_ = AxisIterator::Mode::List;
		}
		break;
	case Axis::Following:
		if (tree)
		{
			uint32_t k = origin.index + 1;
			const uint32_t depth = doc.DepthOf(origin.index);
			while (k < doc.NodeCount() && doc.DepthOf(k) > depth)
				++k;
			it.cursor_ = k;
		}
		else
		{
			it.cursor_ = origin.index + 1;	// an attribute's or namespace node's element's descendants follow it
		}
		it.mode_ = AxisIterator::Mode::Forward;
		break;
	case Axis::Preceding:
		// For an attribute or namespace node, its element is its parent: the same as the element's preceding.
		it.back_ = static_cast<int64_t>(origin.index) - 1;
		it.nextAncestor_ = doc.ParentOf(origin.index);
		it.mode_ = AxisIterator::Mode::Preceding;
		break;
	case Axis::Attribute:
		if (tree && kind == NodeKind::Element)
		{
			it.mode_ = AxisIterator::Mode::Attributes;
			it.cursor_ = doc.FirstAttributeOf(origin.index);
			it.end_ = it.cursor_ + doc.AttributeCountOf(origin.index);
		}
		break;
	case Axis::Namespace:
		if (tree && kind == NodeKind::Element)
		{
			it.list_ = InScopeNamespaces(doc, origin.index);
			it.mode_ = AxisIterator::Mode::List;
		}
		break;
	}
	return it;
}

bool AxisIterator::Next(NodeRef& out)
{
	if (pendingSelf_)
	{
		pendingSelf_ = false;
		out = self_;
		return true;
	}
	switch (mode_)
	{
	case Mode::Empty:
		return false;
	case Mode::Single:
		mode_ = Mode::Empty;
		out = self_;
		return true;
	case Mode::Siblings:
		if (cursor_ == Document::kNone)
			return false;
		out = doc_->Node(cursor_);
		cursor_ = doc_->NextSiblingOf(cursor_);
		return true;
	case Mode::Descendants:
		if (cursor_ >= doc_->NodeCount() || doc_->DepthOf(cursor_) <= depth_)
			return false;
		out = doc_->Node(cursor_++);
		return true;
	case Mode::Forward:
		if (cursor_ >= doc_->NodeCount())
			return false;
		out = doc_->Node(cursor_++);
		return true;
	case Mode::Parents:
		if (cursor_ == Document::kNone)
			return false;
		out = doc_->Node(cursor_);
		cursor_ = doc_->ParentOf(cursor_);
		return true;
	case Mode::Preceding:
		while (back_ >= 0)
		{
			const uint32_t i = static_cast<uint32_t>(back_);
			--back_;
			if (i == nextAncestor_)
			{
				nextAncestor_ = doc_->ParentOf(i);
				continue;
			}
			out = doc_->Node(i);
			return true;
		}
		return false;
	case Mode::Attributes:
		if (cursor_ >= end_)
			return false;
		out = doc_->AttributeNode(cursor_++);
		return true;
	case Mode::List:
		if (listPos_ >= list_.size())
			return false;
		out = list_[listPos_++];
		return true;
	}
	return false;
}

}	// namespace kx
