#include "xpath/Ast.h"

#include <utility>

namespace kx::xpath
{

Ast::~Ast()
{
	// Children are taken apart from a list of our own, so freeing a deep tree uses no stack per level.
	std::vector<std::unique_ptr<Ast>> pending = std::move(children);
	while (!pending.empty())
	{
		std::unique_ptr<Ast> node = std::move(pending.back());
		pending.pop_back();
		for (std::unique_ptr<Ast>& child : node->children)
			pending.push_back(std::move(child));
		node->children.clear();
	}
}

std::string Display(const QName& name)
{
	if (name.braced)
		return "Q{" + name.uri + "}" + name.local;
	if (!name.prefix.empty())
		return name.prefix + ":" + name.local;
	return name.local;
}

std::string Display(const NodeTest& test)
{
	using Kind = NodeTest::Kind;
	switch (test.kind)
	{
	case Kind::Name:
		return Display(test.name);
	case Kind::Wildcard:
		if (test.name.braced)
			return "Q{" + test.name.uri + "}*";
		if (!test.name.prefix.empty())
			return test.name.prefix + ":*";
		if (!test.name.local.empty())
			return "*:" + test.name.local;
		return "*";
	case Kind::AnyKind:
		return "node()";
	case Kind::Document:
		return "document-node(" + (test.documentElement ? Display(*test.documentElement) : std::string()) + ")";
	case Kind::Element:
	case Kind::Attribute:
	{
		std::string s = test.kind == Kind::Element ? "element(" : "attribute(";
		if (test.hasName)
			s += test.wildcardName ? "*" : Display(test.name);
		if (test.hasType)
			s += ", " + Display(test.typeName) + (test.nillable ? "?" : "");
		return s + ")";
	}
	case Kind::SchemaElement:
		return "schema-element(" + Display(test.name) + ")";
	case Kind::SchemaAttribute:
		return "schema-attribute(" + Display(test.name) + ")";
	case Kind::PI:
		return "processing-instruction(" + test.piTarget + ")";
	case Kind::Comment:
		return "comment()";
	case Kind::Text:
		return "text()";
	case Kind::NamespaceNode:
		return "namespace-node()";
	}
	return "?";
}

std::string Display(const SequenceType& type)
{
	using Kind = SequenceType::Kind;
	std::string s;
	switch (type.kind)
	{
	case Kind::EmptySequence:
		return "empty-sequence()";
	case Kind::Item:
		s = "item()";
		break;
	case Kind::KindTest:
		s = type.kindTest ? Display(*type.kindTest) : std::string("?");
		break;
	case Kind::Atomic:
		s = Display(type.atomic);
		break;
	case Kind::AnyFunction:
		s = "function(*)";
		break;
	case Kind::TypedFunction:
		s = "function(";
		for (size_t i = 0; i < type.params.size(); ++i)
			s += (i == 0 ? "" : ", ") + Display(*type.params[i]);
		s += ") as " + (type.result ? Display(*type.result) : std::string("?"));
		break;
	case Kind::AnyMap:
		s = "map(*)";
		break;
	case Kind::TypedMap:
		s = "map(" + Display(type.atomic) + ", " + (type.params.empty() ? std::string("?") : Display(*type.params[0])) + ")";
		break;
	case Kind::AnyArray:
		s = "array(*)";
		break;
	case Kind::TypedArray:
		s = "array(" + (type.params.empty() ? std::string("?") : Display(*type.params[0])) + ")";
		break;
	}
	if (type.parenthesized)
		s = "(" + s + ")";
	if (type.occurrence != 0)
		s += type.occurrence;
	return s;
}

namespace
{

const char* AxisName(Axis axis)
{
	switch (axis)
	{
	case Axis::Child:
		return "child";
	case Axis::Descendant:
		return "descendant";
	case Axis::DescendantOrSelf:
		return "descendant-or-self";
	case Axis::Parent:
		return "parent";
	case Axis::Ancestor:
		return "ancestor";
	case Axis::AncestorOrSelf:
		return "ancestor-or-self";
	case Axis::FollowingSibling:
		return "following-sibling";
	case Axis::PrecedingSibling:
		return "preceding-sibling";
	case Axis::Following:
		return "following";
	case Axis::Preceding:
		return "preceding";
	case Axis::Attribute:
		return "attribute";
	case Axis::Namespace:
		return "namespace";
	case Axis::Self:
		return "self";
	}
	return "?";
}

std::string Quoted(const std::string& value)
{
	std::string s = "\"";
	for (const char c : value)
	{
		if (c == '"' || c == '\\')
			s += '\\';
		s += c;
	}
	return s + "\"";
}

// What follows the opening parenthesis: the node's name and its own fields.
std::string Head(const Ast& a)
{
	switch (a.kind)
	{
	case AstKind::Integer:
		return "integer " + a.text;
	case AstKind::Decimal:
		return "decimal " + a.text;
	case AstKind::Double:
		return "double " + a.text;
	case AstKind::String:
		return "string " + Quoted(a.text);
	case AstKind::VarRef:
		return "var " + Display(a.name);
	case AstKind::ContextItem:
		return "context";
	case AstKind::Empty:
		return "empty";
	case AstKind::FunctionCall:
		return "call " + Display(a.name);
	case AstKind::Placeholder:
		return "placeholder";
	case AstKind::NamedFunctionRef:
		return "ref " + Display(a.name) + " " + a.text;
	case AstKind::InlineFunction:
		return "function";
	case AstKind::Param:
		return "param " + Display(a.name) + (a.type ? " " + Display(*a.type) : std::string());
	case AstKind::MapConstructor:
		return "map";
	case AstKind::MapEntry:
		return "entry";
	case AstKind::SquareArray:
		return "square-array";
	case AstKind::CurlyArray:
		return "curly-array";
	case AstKind::UnaryLookup:
		return a.children.empty() ? "unary-lookup " + a.text : "unary-lookup";
	case AstKind::Postfix:
		return "postfix";
	case AstKind::Predicate:
		return "predicate";
	case AstKind::Arguments:
		return "arguments";
	case AstKind::Lookup:
		return a.children.empty() ? "lookup " + a.text : "lookup";
	case AstKind::Path:
		return "path";
	case AstKind::Root:
		return "root";
	case AstKind::Step:
		return std::string("step ") + AxisName(a.axis) + "::" + (a.test ? Display(*a.test) : std::string("?"));
	case AstKind::Sequence:
		return "sequence";
	case AstKind::For:
		return "for " + Display(a.name);
	case AstKind::Let:
		return "let " + Display(a.name);
	case AstKind::Some:
		return "some " + Display(a.name);
	case AstKind::Every:
		return "every " + Display(a.name);
	case AstKind::If:
		return "if";
	case AstKind::Or:
		return "or";
	case AstKind::And:
		return "and";
	case AstKind::GeneralCompare:
	case AstKind::ValueCompare:
	case AstKind::NodeCompare:
		return a.text;
	case AstKind::Concat:
		return "concat";
	case AstKind::Range:
		return "range";
	case AstKind::Additive:
		return "additive";
	case AstKind::Multiplicative:
		return "multiplicative";
	case AstKind::Union:
		return "union";
	case AstKind::IntersectExcept:
		return "intersect-except";
	case AstKind::InstanceOf:
		return "instance-of";
	case AstKind::TreatAs:
		return "treat-as";
	case AstKind::CastableAs:
		return "castable-as";
	case AstKind::CastAs:
		return "cast-as";
	case AstKind::Arrow:
		return "arrow";
	case AstKind::Unary:
		return a.text == "-" ? "minus" : "plus";
	case AstKind::SimpleMap:
		return "simple-map";
	case AstKind::DynamicCall:
		return "dynamic-call";
	}
	return "?";
}

// What stands between the head (or the previous child) and child i: an operator, an inline function's result type.
std::string Before(const Ast& a, size_t i)
{
	if (i > 0 && i - 1 < a.ops.size())
		return " " + a.ops[i - 1];
	if (a.kind == AstKind::InlineFunction && a.type && i + 1 == a.children.size())
		return " (as " + Display(*a.type) + ")";
	return std::string();
}

// What comes after the children: a type written after the operand.
std::string Tail(const Ast& a)
{
	switch (a.kind)
	{
	case AstKind::InstanceOf:
	case AstKind::TreatAs:
	case AstKind::CastableAs:
	case AstKind::CastAs:
		return a.type ? " " + Display(*a.type) : std::string();
	default:
		return std::string();
	}
}

}	// namespace

std::string DumpAst(const Ast& ast)
{
	struct Frame
	{
		const Ast* node;
		size_t next;
	};
	std::string out = "(" + Head(ast);
	std::vector<Frame> stack{{&ast, 0}};
	while (!stack.empty())
	{
		const Ast* node = stack.back().node;
		const size_t i = stack.back().next;
		if (i < node->children.size())
		{
			++stack.back().next;
			const Ast* child = node->children[i].get();
			out += Before(*node, i) + " (" + Head(*child);
			stack.push_back(Frame{child, 0});
			continue;
		}
		out += Tail(*node) + ")";
		stack.pop_back();
	}
	return out;
}

}	// namespace kx::xpath
