#include "xpath/NodeTest.h"

#include "core/Error.h"
#include "core/XmlChars.h"
#include "xdm/Type.h"
#include "xpath/SequenceTypes.h"

namespace kx::xpath
{

std::string ResolveUri(const QName& name, const StaticContext& sc, const std::string& unprefixedUri, Place at)
{
	std::string uri;
	if (name.braced)
		uri = name.uri;
	else if (name.prefix.empty())
		uri = unprefixedUri;
	else if (!sc.ResolvePrefix(name.prefix, uri))
		throw XPathError("XPST0081", "the namespace prefix " + name.prefix + " is not declared", at.line, at.column);
	if (uri == kXmlnsNamespace)
		throw XPathError("XQST0070", "a name may not be in the namespace " + uri, at.line, at.column);
	return uri;
}

bool NameMatcher::Matches(const NodeName& name, const NamePool& nodePool) const
{
	switch (mode)
	{
	case Mode::Any:
		return true;
	case Mode::Exact:
		if (&nodePool == pool)
			return name.fp == fp;
		return nodePool.Local(name.fp) == local && nodePool.Uri(name.fp) == uri;
	case Mode::AnyLocal:
		return nodePool.Uri(name.fp) == uri;
	case Mode::AnyUri:
		return nodePool.Local(name.fp) == local;
	}
	return false;
}

namespace
{

NameMatcher ExactName(const std::string& uri, const std::string& local, NamePool& pool)
{
	NameMatcher m;
	m.mode = NameMatcher::Mode::Exact;
	m.uri = uri;
	m.local = local;
	m.fp = pool.Allocate(uri, local);
	m.pool = &pool;
	return m;
}

// "*", "p:*", "*:l" or "Q{u}*".
NameMatcher Wildcard(const QName& name, const StaticContext& sc, Place at)
{
	NameMatcher m;
	if (name.braced || !name.prefix.empty())
	{
		m.mode = NameMatcher::Mode::AnyLocal;
		m.uri = ResolveUri(name, sc, std::string(), at);
	}
	else if (!name.local.empty())
	{
		m.mode = NameMatcher::Mode::AnyUri;
		m.local = name.local;
	}
	return m;
}

// What a type name in an element or attribute test admits of nodes that carry no type annotation.
NodeTestC::TypeMatch TypeMatchOf(const QName& typeName, bool element, const StaticContext& sc, Place at)
{
	const std::string uri = ResolveUri(typeName, sc, sc.defaultElementNamespace, at);
	if (uri != xdm::kXsNamespace || !IsKnownXsTypeName(typeName.local))
		throw XPathError("XPST0008", "the type " + Display(typeName) + " is not known", at.line, at.column);
	const std::string& local = typeName.local;
	if (element)
		return local == "untyped" || local == "anyType" ? NodeTestC::TypeMatch::Untyped : NodeTestC::TypeMatch::Never;
	return local == "untypedAtomic" || local == "anyAtomicType" || local == "anySimpleType" ? NodeTestC::TypeMatch::Untyped
																						   : NodeTestC::TypeMatch::Never;
}

// The piTarget of processing-instruction("..."): white space normalized, then an NCName (XPTY0004 otherwise).
std::string PiTarget(const std::string& written, Place at)
{
	std::string out;
	bool space = false;
	for (const char c : written)
	{
		if (c == ' ' || c == '\t' || c == '\n' || c == '\r')
		{
			space = !out.empty();
			continue;
		}
		if (space)
			out += ' ';
		space = false;
		out += c;
	}
	if (!xmlchars::IsNCName(out))
		throw XPathError("XPTY0004", "the processing-instruction target \"" + written + "\" is not an NCName", at.line, at.column);
	return out;
}

}	// namespace

NodeTestC ResolveNodeTest(const NodeTest& ast, const StaticContext& sc, NamePool& pool, bool principalIsElement, Place at)
{
	using K = NodeTest::Kind;
	NodeTestC out;
	switch (ast.kind)
	{
	case K::Name:
		out.kind = NodeTestC::Kind::Principal;
		out.name = ExactName(ResolveUri(ast.name, sc, principalIsElement ? sc.defaultElementNamespace : std::string(), at),
							 ast.name.local, pool);
		return out;
	case K::Wildcard:
		out.kind = NodeTestC::Kind::Principal;
		out.name = Wildcard(ast.name, sc, at);
		return out;
	case K::AnyKind:
		out.kind = NodeTestC::Kind::AnyKind;
		return out;
	case K::Document:
		out.kind = NodeTestC::Kind::Document;
		if (ast.documentElement)
			out.documentElement = std::make_shared<NodeTestC>(ResolveNodeTest(*ast.documentElement, sc, pool, true, at));
		return out;
	case K::Element:
	case K::Attribute:
	{
		const bool element = ast.kind == K::Element;
		out.kind = element ? NodeTestC::Kind::Element : NodeTestC::Kind::Attribute;
		if (ast.hasName && !ast.wildcardName)
			out.name = ExactName(ResolveUri(ast.name, sc, element ? sc.defaultElementNamespace : std::string(), at), ast.name.local, pool);
		if (ast.hasType)
			out.type = TypeMatchOf(ast.typeName, element, sc, at);
		return out;
	}
	case K::SchemaElement:
	case K::SchemaAttribute:
		throw XPathError("XPST0008", "there is no schema, so no declaration for " + Display(ast), at.line, at.column);
	case K::PI:
		out.kind = NodeTestC::Kind::PI;
		if (!ast.piTarget.empty())
		{
			out.hasPiTarget = true;
			out.piTarget = PiTarget(ast.piTarget, at);
		}
		return out;
	case K::Comment:
		out.kind = NodeTestC::Kind::Comment;
		return out;
	case K::Text:
		out.kind = NodeTestC::Kind::Text;
		return out;
	case K::NamespaceNode:
		out.kind = NodeTestC::Kind::NamespaceNode;
		return out;
	}
	return out;
}

namespace
{

// The kind test of an element or attribute: its name and what its type name admits.
bool MatchesNamedKind(const NodeTestC& test, const NodeRef& node)
{
	return test.name.Matches(node.Name(), node.doc->Pool()) && test.type != NodeTestC::TypeMatch::Never;
}

// document-node(E): exactly one element child, which passes E, with only comments and processing instructions
// beside it (XPath 3.1 section 2.5.5.2).
bool MatchesDocumentElement(const NodeTestC& elementTest, const NodeRef& document)
{
	const Document& doc = *document.doc;
	uint32_t element = Document::kNone;
	for (uint32_t child = doc.FirstChildOf(document.index); child != Document::kNone; child = doc.NextSiblingOf(child))
	{
		switch (doc.KindOf(child))
		{
		case NodeKind::Element:
			if (element != Document::kNone)
				return false;
			element = child;
			break;
		case NodeKind::Comment:
		case NodeKind::ProcessingInstruction:
			break;
		default:
			return false;
		}
	}
	return element != Document::kNone && MatchesNode(elementTest, doc.Node(element), NodeKind::Element);
}

}	// namespace

bool MatchesNode(const NodeTestC& test, const NodeRef& node, NodeKind principal)
{
	const NodeKind kind = node.Kind();
	switch (test.kind)
	{
	case NodeTestC::Kind::Principal:
		return kind == principal && test.name.Matches(node.Name(), node.doc->Pool());
	case NodeTestC::Kind::AnyKind:
		return true;
	case NodeTestC::Kind::Document:
		return kind == NodeKind::Document && (!test.documentElement || MatchesDocumentElement(*test.documentElement, node));
	case NodeTestC::Kind::Element:
		return kind == NodeKind::Element && MatchesNamedKind(test, node);
	case NodeTestC::Kind::Attribute:
		return kind == NodeKind::Attribute && MatchesNamedKind(test, node);
	case NodeTestC::Kind::PI:
		return kind == NodeKind::ProcessingInstruction &&
			   (!test.hasPiTarget || node.doc->Pool().Local(node.Name().fp) == test.piTarget);
	case NodeTestC::Kind::Comment:
		return kind == NodeKind::Comment;
	case NodeTestC::Kind::Text:
		return kind == NodeKind::Text;
	case NodeTestC::Kind::NamespaceNode:
		return kind == NodeKind::Namespace;
	}
	return false;
}

}	// namespace kx::xpath
