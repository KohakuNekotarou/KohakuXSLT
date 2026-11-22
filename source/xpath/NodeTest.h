// Node tests resolved against a static context - name tests with their wildcards, and kind tests - as axis
// steps and sequence types use them (XPath 3.1 sections 2.5.5 and 3.3.2.1).
#pragma once

#include "tree/Document.h"
#include "xml/NamePool.h"
#include "xpath/Ast.h"
#include "xpath/Context.h"

#include <cstdint>
#include <memory>
#include <string>

namespace kx::xpath
{

struct NameMatcher
{
	enum class Mode : uint8_t
	{
		Any,	   // *
		Exact,	   // a name
		AnyLocal,  // p:* or Q{uri}*: any local name in uri
		AnyUri,	   // *:local: local in any namespace or none
	};
	Mode mode = Mode::Any;
	std::string uri;
	std::string local;
	Fingerprint fp = 0;				 // Exact: the name in pool
	const NamePool* pool = nullptr;	 // the pool the expression was compiled with

	// By fingerprint when the node's pool is the expression's, else by the name's text.
	bool Matches(const NodeName& name, const NamePool& nodePool) const;
};

struct NodeTestC
{
	enum class Kind : uint8_t
	{
		Principal,	// a name test: a node of the axis's principal node kind with the name
		AnyKind,	// node()
		Document,	// document-node(), document-node(element test)
		Element,
		Attribute,
		PI,
		Comment,
		Text,
		NamespaceNode,
	};
	// What a type name in element(name, type) or attribute(name, type) admits of nodes without type annotations
	// (every node here: there is no schema validation): Untyped for xs:untyped and xs:anyType (elements) and
	// xs:untypedAtomic, xs:anyAtomicType and xs:anySimpleType (attributes), Never for any other type.
	enum class TypeMatch : uint8_t
	{
		Any,
		Untyped,
		Never,
	};
	Kind kind = Kind::AnyKind;
	NameMatcher name;  // Principal, Element and Attribute (Any when no name was written)
	bool hasPiTarget = false;
	std::string piTarget;
	TypeMatch type = TypeMatch::Any;
	std::shared_ptr<const NodeTestC> documentElement;  // Document: the test its element must pass
};

// The namespace URI of a name as written: a braced name's own; a prefixed name's through sc (XPST0081 when the
// prefix is not bound); unprefixedUri for a name with neither. XQST0070 for the xmlns namespace. Errors at at.
std::string ResolveUri(const QName& name, const StaticContext& sc, const std::string& unprefixedUri, Place at);

// The test as written in ast, its names resolved: an unprefixed name gets the default element namespace when
// principalIsElement (the child, descendant, ... axes; element tests), none otherwise (the attribute and
// namespace axes; attribute tests). Throws XPathError at at: XPST0081 (a prefix not bound), XPST0008 (a type
// name that is not known; schema-element and schema-attribute, which need declarations no schema provides),
// XQST0070 (the xmlns namespace).
NodeTestC ResolveNodeTest(const NodeTest& ast, const StaticContext& sc, NamePool& pool, bool principalIsElement, Place at);

// Whether node passes test. principal: the kind a name test selects (Element, or Attribute or Namespace on
// those axes).
bool MatchesNode(const NodeTestC& test, const NodeRef& node, NodeKind principal);

}	// namespace kx::xpath
