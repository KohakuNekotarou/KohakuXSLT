// The syntax tree of an XPath 3.1 expression as the parser builds it. Names are kept as written (their
// prefixes are resolved by static analysis). A chain of operators of one precedence level is one node, so
// the tree is never deeper than the expression's nesting; what the grammar only spells is not kept
// (parentheses; several for / let / some / every bindings become nested single ones).
#pragma once

#include "tree/Axis.h"

#include <cstdint>
#include <memory>
#include <string>
#include <vector>

namespace kx::xpath
{

struct QName
{
	std::string prefix;
	std::string uri;  // a braced name's
	std::string local;
	bool braced = false;  // written Q{uri}local
};

// "local", "prefix:local" or "Q{uri}local".
std::string Display(const QName& name);

// A NameTest or a KindTest (XPath 3.1 sections 3.3.2.1 and 2.5.5).
struct NodeTest
{
	enum class Kind : uint8_t
	{
		Name,		  // name
		Wildcard,	  // "*", or name holds the known part: prefix ("p:*"), local ("*:l"), or braced uri ("Q{u}*")
		AnyKind,	  // node()
		Document,	  // document-node(), with documentElement when it names an element test
		Element,	  // element(), element(*), element(name), element(name-or-*, type), element(..., type?)
		Attribute,	  // attribute(), attribute(*), attribute(name), attribute(name-or-*, type)
		SchemaElement,
		SchemaAttribute,
		PI,		  // processing-instruction(), with piTarget when one is named
		Comment,  // comment()
		Text,	  // text()
		NamespaceNode,	// namespace-node()
	};
	Kind kind = Kind::Name;
	QName name;
	bool hasName = false;	   // Element / Attribute: a name or '*' was written
	bool wildcardName = false;  // Element / Attribute: it was '*'
	bool hasType = false;	   // Element / Attribute: a type name was written
	QName typeName;
	bool nillable = false;	// Element: the type name had '?'
	std::string piTarget;	// as written: an NCName, or a string literal's value
	std::unique_ptr<NodeTest> documentElement;
};

// The test as XPath writes it: "p:*", "element(a, xs:string?)", "document-node(element(r))".
std::string Display(const NodeTest& test);

struct SequenceType
{
	enum class Kind : uint8_t
	{
		EmptySequence,
		Item,			// item()
		KindTest,		// kindTest
		Atomic,			// atomic (an atomic or union type name)
		AnyFunction,	// function(*)
		TypedFunction,	// function(params...) as result
		AnyMap,			// map(*)
		TypedMap,		// map(atomic, params[0])
		AnyArray,		// array(*)
		TypedArray,		// array(params[0])
	};
	Kind kind = Kind::Item;
	std::unique_ptr<NodeTest> kindTest;
	QName atomic;
	std::vector<std::unique_ptr<SequenceType>> params;
	std::unique_ptr<SequenceType> result;
	bool parenthesized = false;	 // the item type was written in parentheses
	char occurrence = 0;		 // 0 (exactly one), '?', '*' or '+'
};

// The type as XPath writes it: "xs:integer?", "item()*", "(function() as xs:int)?".
std::string Display(const SequenceType& type);

enum class AstKind : uint8_t
{
	// primaries
	Integer,		   // text: as written
	Decimal,		   // text: as written
	Double,			   // text: as written
	String,			   // text: the value
	VarRef,			   // name
	ContextItem,	   // .
	Empty,			   // ()
	FunctionCall,	   // name; children: the arguments
	Placeholder,	   // ? as an argument
	NamedFunctionRef,  // name; text: the arity
	InlineFunction,	   // children: Param..., then the body; type: the declared result type, if any
	Param,			   // name; type, if declared
	MapConstructor,	   // children: MapEntry...
	MapEntry,		   // children: key, value
	SquareArray,	   // children: the members
	CurlyArray,		   // children: the expression, if any
	UnaryLookup,	   // text: the key (an NCName, an integer or "*"), or children[0]: the key expression
	// postfix
	Postfix,	// children: the primary, then Predicate / Arguments / Lookup in order
	Predicate,	// children: the expression
	Arguments,	// children: the arguments
	Lookup,		// as UnaryLookup
	// paths
	Path,  // children: the steps, joined by '/' ("//" is already a descendant-or-self::node() step)
	Root,  // a leading '/': the root of the tree the context node is in
	Step,  // axis, test; children: Predicate...
	// operators
	Sequence,		  // children: two or more
	For,			  // name: the variable; children: the sequence, the return expression
	Let,			  // name; children: the value, the return expression
	Some,			  // name; children: the sequence, the test
	Every,			  // name; children: the sequence, the test
	If,				  // children: condition, then, else
	Or,				  // children: two or more
	And,			  // children: two or more
	GeneralCompare,	  // text: = != < <= > >=; children: two
	ValueCompare,	  // text: eq ne lt le gt ge; children: two
	NodeCompare,	  // text: is << >>; children: two
	Concat,			  // || ; children: two or more
	Range,			  // to ; children: two
	Additive,		  // children: two or more; ops[i] ("+" or "-") stands before children[i + 1]
	Multiplicative,	  // as Additive with "*", "div", "idiv", "mod"
	Union,			  // children: two or more
	IntersectExcept,  // as Additive with "intersect", "except"
	InstanceOf,		  // children: the operand; type
	TreatAs,		  // children: the operand; type
	CastableAs,		  // children: the operand; type (atomic, occurrence 0 or '?')
	CastAs,			  // children: the operand; type (atomic, occurrence 0 or '?')
	Arrow,			  // children: the operand, then FunctionCall / DynamicCall without it, in order
	Unary,			  // text: "-" or "+"; children: the operand
	SimpleMap,		  // ! ; children: two or more
	DynamicCall,	  // in an Arrow: children: the function expression, then the arguments
};

struct Ast
{
	explicit Ast(AstKind k) : kind(k) {}
	~Ast();	 // not recursive: no tree is too deep to free
	Ast(const Ast&) = delete;
	Ast& operator=(const Ast&) = delete;

	AstKind kind;
	std::string text;
	QName name;
	std::vector<std::unique_ptr<Ast>> children;
	std::vector<std::string> ops;
	Axis axis = Axis::Child;
	std::unique_ptr<NodeTest> test;
	std::unique_ptr<SequenceType> type;
	// Where it is in the expression: its first token, an operator's own token for an operator node (1-based,
	// the column counting code points).
	uint32_t line = 0;
	uint32_t column = 0;
};

// The tree as an S-expression, for tests and diagnostics: "(additive (integer 1) + (integer 2))".
// Not recursive.
std::string DumpAst(const Ast& ast);

}	// namespace kx::xpath
