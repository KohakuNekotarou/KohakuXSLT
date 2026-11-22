// Recursive descent over the token list, with the binary operators read by precedence climbing (one
// function for all their levels, so a nesting level costs a handful of stack frames, not one per level).
// A chain of one level is one node. Every way back into a whole expression goes through ExprSingle, which
// counts the nesting.
#include "xpath/Parser.h"

#include "core/Error.h"
#include "xpath/Lexer.h"

#include <utility>

namespace kx::xpath
{

namespace
{

constexpr const char* kSyntax = "XPST0003";

// The binding power of an operator level; a higher one binds tighter (XPath 3.1 section 3, the grammar's order).
enum Level : int
{
	kNoLevel = 0,
	kOr,
	kAnd,
	kCompare,
	kConcat,
	kRange,
	kAdditive,
	kMultiplicative,
	kUnion,
	kIntersectExcept,
	kInstanceOf,
	kTreat,
	kCastable,
	kCast,
	kAnyLevel,
};

std::string Describe(const Token& t)
{
	switch (t.kind)
	{
	case TokenKind::End:
		return "the end of the expression";
	case TokenKind::String:
		return "a string literal";
	default:
		return "'" + t.text + "'";
	}
}

bool IsSymbol(const Token& t, std::string_view symbol)
{
	return t.kind == TokenKind::Symbol && t.text == symbol;
}

// An unprefixed name spelled keyword.
bool IsKeyword(const Token& t, std::string_view keyword)
{
	return t.kind == TokenKind::Name && t.prefix.empty() && t.text == keyword;
}

bool IsEQName(const Token& t)
{
	return t.kind == TokenKind::Name || t.kind == TokenKind::BracedName;
}

std::unique_ptr<Ast> Make(AstKind kind, const Token& at)
{
	auto node = std::make_unique<Ast>(kind);
	node->line = at.line;
	node->column = at.column;
	return node;
}

AstKind ChainKind(int level)
{
	switch (level)
	{
	case kOr:
		return AstKind::Or;
	case kAnd:
		return AstKind::And;
	case kConcat:
		return AstKind::Concat;
	case kAdditive:
		return AstKind::Additive;
	case kMultiplicative:
		return AstKind::Multiplicative;
	case kUnion:
		return AstKind::Union;
	default:
		return AstKind::IntersectExcept;
	}
}

// Levels whose operators differ in meaning, so a chain keeps which one stood where.
bool IsMixed(int level)
{
	return level == kAdditive || level == kMultiplicative || level == kIntersectExcept;
}

AstKind CompareKind(const Token& op)
{
	if (op.kind == TokenKind::Name)
		return op.text == "is" ? AstKind::NodeCompare : AstKind::ValueCompare;
	return op.text == "<<" || op.text == ">>" ? AstKind::NodeCompare : AstKind::GeneralCompare;
}

// The lists are static: one built in the caller (an initializer_list) would sit in the frame of the recursive
// functions that ask.
template <size_t N>
bool IsOneOf(const std::string& name, const char* const (&names)[N])
{
	for (const char* n : names)
	{
		if (name == n)
			return true;
	}
	return false;
}

// Names no function may have unprefixed, since the syntax takes them (XPath 3.1 A.3).
bool IsReservedFunctionName(const std::string& name)
{
	static const char* const names[] = {"array",		  "attribute", "comment", "document-node", "element",
										"empty-sequence", "function",  "if",	  "item",		   "map",
										"namespace-node", "node",	   "processing-instruction",   "schema-attribute",
										"schema-element", "switch",	   "text",	  "typeswitch"};
	return IsOneOf(name, names);
}

// The names a KindTest starts with.
bool IsKindTestName(const std::string& name)
{
	static const char* const names[] = {"attribute", "comment", "document-node", "element", "namespace-node",
										"node", "processing-instruction", "schema-attribute", "schema-element", "text"};
	return IsOneOf(name, names);
}

// The axis called name (XPath 3.1 section 3.3.2.1); false when there is none.
bool AxisNamed(const std::string& name, Axis& axis)
{
	static const struct
	{
		const char* name;
		Axis axis;
	} axes[] = {
		{"child", Axis::Child},
		{"descendant", Axis::Descendant},
		{"attribute", Axis::Attribute},
		{"self", Axis::Self},
		{"descendant-or-self", Axis::DescendantOrSelf},
		{"following-sibling", Axis::FollowingSibling},
		{"following", Axis::Following},
		{"namespace", Axis::Namespace},
		{"parent", Axis::Parent},
		{"ancestor", Axis::Ancestor},
		{"preceding-sibling", Axis::PrecedingSibling},
		{"preceding", Axis::Preceding},
		{"ancestor-or-self", Axis::AncestorOrSelf},
	};
	for (const auto& a : axes)
	{
		if (name == a.name)
		{
			axis = a.axis;
			return true;
		}
	}
	return false;
}

// descendant-or-self::node(), what "//" stands for.
std::unique_ptr<Ast> DescendantOrSelfStep(const Token& at)
{
	std::unique_ptr<Ast> step = Make(AstKind::Step, at);
	step->axis = Axis::DescendantOrSelf;
	step->test = std::make_unique<NodeTest>();
	step->test->kind = NodeTest::Kind::AnyKind;
	return step;
}

class Parser
{
public:
	explicit Parser(std::string_view expression) : tokens_(Tokenize(expression)) {}

	std::unique_ptr<Ast> Run()
	{
		std::unique_ptr<Ast> expression = ParseExpr();
		if (Peek().kind != TokenKind::End)
			Unexpected(Peek());
		return expression;
	}

	std::unique_ptr<SequenceType> RunSequenceType()
	{
		std::unique_ptr<SequenceType> type = ParseSequenceType();
		if (Peek().kind != TokenKind::End)
			Unexpected(Peek());
		return type;
	}

private:
	std::vector<Token> tokens_;	 // ends with an End token
	size_t pos_ = 0;
	size_t depth_ = 0;	// ExprSingle nesting

	// Counts one level of nesting while it lives.
	class Nest
	{
	public:
		Nest(Parser& parser, const Token& at) : parser_(parser)
		{
			if (++parser_.depth_ > kMaxNesting)
				parser_.Fail(at, "the expression is nested too deeply");
		}
		~Nest() { --parser_.depth_; }
		Nest(const Nest&) = delete;
		Nest& operator=(const Nest&) = delete;

	private:
		Parser& parser_;
	};

	// ---- tokens

	const Token& Peek(size_t ahead = 0) const
	{
		const size_t i = pos_ + ahead;
		return i < tokens_.size() ? tokens_[i] : tokens_.back();
	}

	const Token& Take()
	{
		const Token& t = tokens_[pos_];
		if (pos_ + 1 < tokens_.size())
			++pos_;
		return t;
	}

	bool AtSymbol(std::string_view symbol, size_t ahead = 0) const { return IsSymbol(Peek(ahead), symbol); }
	bool AtKeyword(std::string_view keyword, size_t ahead = 0) const { return IsKeyword(Peek(ahead), keyword); }

	// The error helpers stay out of line and build their messages themselves: string temporaries built in
	// the recursive functions would enlarge every one of their frames, and so the stack a nesting level costs.
	[[noreturn]] __declspec(noinline) void Fail(const Token& at, const char* message) const
	{
		throw XPathError(kSyntax, message, at.line, at.column);
	}

	[[noreturn]] __declspec(noinline) void Unexpected(const Token& t) const
	{
		throw XPathError(kSyntax, Describe(t) + " is not expected here", t.line, t.column);
	}

	// "'<the token>' <what>".
	[[noreturn]] __declspec(noinline) void FailAbout(const Token& t, const char* what) const
	{
		throw XPathError(kSyntax, "'" + t.text + "' " + what, t.line, t.column);
	}

	// "expected <what> but found <the token>"; quoted puts what in quotes (a symbol or a keyword).
	[[noreturn]] __declspec(noinline) void FailExpected(const Token& found, std::string_view what, bool quoted) const
	{
		std::string message = quoted ? "expected '" : "expected ";
		message.append(what);
		message += quoted ? "' but found " : " but found ";
		message += Describe(found);
		throw XPathError(kSyntax, message, found.line, found.column);
	}

	const Token& ExpectSymbol(std::string_view symbol)
	{
		if (!AtSymbol(symbol))
			FailExpected(Peek(), symbol, true);
		return Take();
	}

	const Token& ExpectKeyword(std::string_view keyword)
	{
		if (!AtKeyword(keyword))
			FailExpected(Peek(), keyword, true);
		return Take();
	}

	// Takes the current token, an EQName, into out (a QName returned by value would be a temporary in the
	// frame of every recursive function that takes a name).
	__declspec(noinline) void TakeEQName(QName& out, const char* what)
	{
		const Token& t = Peek();
		if (!IsEQName(t))
			FailExpected(t, what, false);
		out.prefix = t.prefix;
		out.uri = t.uri;
		out.local = t.local;
		out.braced = t.kind == TokenKind::BracedName;
		Take();
	}

	// ---- Expr and ExprSingle

	// Expr: ExprSingle ("," ExprSingle)*
	std::unique_ptr<Ast> ParseExpr()
	{
		const Token& start = Peek();
		std::unique_ptr<Ast> first = ParseExprSingle();
		if (!AtSymbol(","))
			return first;
		std::unique_ptr<Ast> sequence = Make(AstKind::Sequence, start);
		sequence->children.push_back(std::move(first));
		while (AtSymbol(","))
		{
			Take();
			sequence->children.push_back(ParseExprSingle());
		}
		return sequence;
	}

	std::unique_ptr<Ast> ParseExprSingle()
	{
		const Token& t = Peek();
		const Nest nest(*this, t);
		if ((IsKeyword(t, "for") || IsKeyword(t, "some") || IsKeyword(t, "every")) && AtSymbol("$", 1))
			return ParseBindings(IsKeyword(t, "for") ? AstKind::For : IsKeyword(t, "some") ? AstKind::Some : AstKind::Every);
		if (IsKeyword(t, "let") && AtSymbol("$", 1))
			return ParseBindings(AstKind::Let);
		if (IsKeyword(t, "if") && AtSymbol("(", 1))
			return ParseIf();
		return ParseBinary(kOr);
	}

	// for / let / some / every: one or more "$name in E" (let: "$name := E") bindings, then the body after
	// "return" (some / every: "satisfies"). Each binding becomes a node holding the next one.
	std::unique_ptr<Ast> ParseBindings(AstKind kind)
	{
		Take();	 // the keyword
		std::vector<std::unique_ptr<Ast>> bindings;
		for (;;)
		{
			const Token& dollar = ExpectSymbol("$");
			std::unique_ptr<Ast> binding = Make(kind, dollar);
			TakeEQName(binding->name, "a variable name");
			if (kind == AstKind::Let)
				ExpectSymbol(":=");
			else
				ExpectKeyword("in");
			binding->children.push_back(ParseExprSingle());
			bindings.push_back(std::move(binding));
			if (!AtSymbol(","))
				break;
			Take();
		}
		ExpectKeyword(kind == AstKind::For || kind == AstKind::Let ? "return" : "satisfies");
		std::unique_ptr<Ast> body = ParseExprSingle();
		while (!bindings.empty())
		{
			std::unique_ptr<Ast> binding = std::move(bindings.back());
			bindings.pop_back();
			binding->children.push_back(std::move(body));
			body = std::move(binding);
		}
		return body;
	}

	// if ( Expr ) then ExprSingle else ExprSingle
	std::unique_ptr<Ast> ParseIf()
	{
		std::unique_ptr<Ast> node = Make(AstKind::If, Take());
		ExpectSymbol("(");
		node->children.push_back(ParseExpr());
		ExpectSymbol(")");
		ExpectKeyword("then");
		node->children.push_back(ParseExprSingle());
		ExpectKeyword("else");
		node->children.push_back(ParseExprSingle());
		return node;
	}

	// ---- binary operators, and the postfix type operators among them

	// The level of the operator at the current token, or kNoLevel.
	int OperatorLevel() const
	{
		const Token& t = Peek();
		if (t.kind == TokenKind::Symbol)
		{
			const std::string& s = t.text;
			if (s == "=" || s == "!=" || s == "<" || s == "<=" || s == ">" || s == ">=" || s == "<<" || s == ">>")
				return kCompare;
			if (s == "||")
				return kConcat;
			if (s == "+" || s == "-")
				return kAdditive;
			if (s == "*")
				return kMultiplicative;
			if (s == "|")
				return kUnion;
			return kNoLevel;
		}
		if (t.kind != TokenKind::Name || !t.prefix.empty())
			return kNoLevel;
		const std::string& k = t.text;
		if (k == "or")
			return kOr;
		if (k == "and")
			return kAnd;
		if (k == "eq" || k == "ne" || k == "lt" || k == "le" || k == "gt" || k == "ge" || k == "is")
			return kCompare;
		if (k == "to")
			return kRange;
		if (k == "div" || k == "idiv" || k == "mod")
			return kMultiplicative;
		if (k == "union")
			return kUnion;
		if (k == "intersect" || k == "except")
			return kIntersectExcept;
		if (k == "instance" && AtKeyword("of", 1))
			return kInstanceOf;
		if (k == "treat" && AtKeyword("as", 1))
			return kTreat;
		if (k == "castable" && AtKeyword("as", 1))
			return kCastable;
		if (k == "cast" && AtKeyword("as", 1))
			return kCast;
		return kNoLevel;
	}

	// Operators of level minLevel and tighter. After an operator of some level only operators of that level
	// (left-associative ones) or looser may follow; after a comparison, a range or a type operator only looser
	// ones - the grammar allows each of those at most once.
	std::unique_ptr<Ast> ParseBinary(int minLevel)
	{
		std::unique_ptr<Ast> left = ParseArrow();
		int ceiling = kAnyLevel;
		Ast* chain = nullptr;  // the node this loop is lengthening, at chainLevel
		int chainLevel = kNoLevel;
		for (;;)
		{
			const int level = OperatorLevel();
			if (level == kNoLevel || level < minLevel || level > ceiling)
				return left;
			const Token& op = Take();
			if (level >= kInstanceOf)
			{
				Take();	 // "of" or "as"
				const AstKind kind = level == kInstanceOf ? AstKind::InstanceOf
									 : level == kTreat	  ? AstKind::TreatAs
									 : level == kCastable ? AstKind::CastableAs
														  : AstKind::CastAs;
				std::unique_ptr<Ast> node = Make(kind, op);
				node->children.push_back(std::move(left));
				node->type = level <= kTreat ? ParseSequenceType() : ParseSingleType();
				left = std::move(node);
				chain = nullptr;
				ceiling = level - 1;
				continue;
			}
			if (level == kCompare || level == kRange)
			{
				std::unique_ptr<Ast> node = Make(level == kRange ? AstKind::Range : CompareKind(op), op);
				if (level == kCompare)
					node->text = op.text;
				node->children.push_back(std::move(left));
				node->children.push_back(ParseBinary(level + 1));
				left = std::move(node);
				chain = nullptr;
				ceiling = level - 1;
				continue;
			}
			std::unique_ptr<Ast> right = ParseBinary(level + 1);
			if (chain == nullptr || chainLevel != level)
			{
				std::unique_ptr<Ast> node = Make(ChainKind(level), op);
				node->children.push_back(std::move(left));
				chain = node.get();
				chainLevel = level;
				left = std::move(node);
			}
			if (IsMixed(level))
				chain->ops.push_back(op.text);
			chain->children.push_back(std::move(right));
			ceiling = level;
		}
	}

	// ArrowExpr: UnaryExpr ("=>" ArrowFunctionSpecifier ArgumentList)*
	std::unique_ptr<Ast> ParseArrow()
	{
		std::unique_ptr<Ast> operand = ParseUnary();
		if (!AtSymbol("=>"))
			return operand;
		return ParseArrowChain(std::move(operand));
	}

	// The "=>" calls after an arrow expression's operand.
	__declspec(noinline) std::unique_ptr<Ast> ParseArrowChain(std::unique_ptr<Ast> operand)
	{
		std::unique_ptr<Ast> arrow = Make(AstKind::Arrow, Peek());
		arrow->children.push_back(std::move(operand));
		while (AtSymbol("=>"))
		{
			Take();
			const Token& at = Peek();
			std::unique_ptr<Ast> call;
			if (IsEQName(at))
			{
				call = Make(AstKind::FunctionCall, at);
				TakeEQName(call->name, "a name");
			}
			else if (IsSymbol(at, "$") || IsSymbol(at, "("))
			{
				call = Make(AstKind::DynamicCall, at);
				call->children.push_back(IsSymbol(at, "$") ? ParseVarRef() : ParseParenthesized());
			}
			else
			{
				FailExpected(at, "a function name, a variable or a parenthesized expression after '=>'", false);
			}
			ParseArguments(*call);
			arrow->children.push_back(std::move(call));
		}
		return arrow;
	}

	// UnaryExpr: ("-" | "+")* ValueExpr. Signs in a row become one: "-" for an odd number of them, else "+".
	std::unique_ptr<Ast> ParseUnary()
	{
		const Token& first = Peek();
		size_t minus = 0;
		bool signed_ = false;
		while (AtSymbol("-") || AtSymbol("+"))
		{
			if (AtSymbol("-"))
				++minus;
			Take();
			signed_ = true;
		}
		std::unique_ptr<Ast> operand = ParseSimpleMap();
		if (!signed_)
			return operand;
		std::unique_ptr<Ast> node = Make(AstKind::Unary, first);
		node->text = minus % 2 == 1 ? "-" : "+";
		node->children.push_back(std::move(operand));
		return node;
	}

	// SimpleMapExpr: PathExpr ("!" PathExpr)*
	std::unique_ptr<Ast> ParseSimpleMap()
	{
		std::unique_ptr<Ast> first = ParsePath();
		if (!AtSymbol("!"))
			return first;
		std::unique_ptr<Ast> node = Make(AstKind::SimpleMap, Peek());
		node->children.push_back(std::move(first));
		while (AtSymbol("!"))
		{
			Take();
			node->children.push_back(ParsePath());
		}
		return node;
	}

	// ---- paths

	// PathExpr: "/" RelativePathExpr? | "//" RelativePathExpr | RelativePathExpr, a RelativePathExpr being
	// StepExpr (("/" | "//") StepExpr)*. After a leading '/', whatever can start a relative path belongs to
	// it (XPath 3.1 A.1.2, leading-lone-slash): "/ * 5" is "/*" and then a stray 5.
	std::unique_ptr<Ast> ParsePath()
	{
		if (AtSymbol("/") || AtSymbol("//"))
			return ParseRootedPath();
		const Token& start = Peek();
		std::unique_ptr<Ast> first = ParseStepExpr();
		if (!AtSymbol("/") && !AtSymbol("//"))
			return first;
		std::unique_ptr<Ast> path = Make(AstKind::Path, start);
		path->children.push_back(std::move(first));
		ParseMoreSteps(*path);
		return path;
	}

	// A path that starts with '/' or '//'.
	__declspec(noinline) std::unique_ptr<Ast> ParseRootedPath()
	{
		const Token& start = Take();
		std::unique_ptr<Ast> root = Make(AstKind::Root, start);
		if (IsSymbol(start, "/") && !AtRelativePathStart())
			return root;
		std::unique_ptr<Ast> path = Make(AstKind::Path, start);
		path->children.push_back(std::move(root));
		if (IsSymbol(start, "//"))
			path->children.push_back(DescendantOrSelfStep(start));
		path->children.push_back(ParseStepExpr());
		ParseMoreSteps(*path);
		return path;
	}

	// ("/" StepExpr | "//" StepExpr)*, appended to path.
	__declspec(noinline) void ParseMoreSteps(Ast& path)
	{
		while (AtSymbol("/") || AtSymbol("//"))
		{
			const Token& slash = Take();
			if (IsSymbol(slash, "//"))
				path.children.push_back(DescendantOrSelfStep(slash));
			path.children.push_back(ParseStepExpr());
		}
	}

	// An unprefixed kind-test name and "(".
	bool AtKindTest() const
	{
		const Token& t = Peek();
		return t.kind == TokenKind::Name && t.prefix.empty() && AtSymbol("(", 1) && IsKindTestName(t.text);
	}

	// True when the current token begins a PrimaryExpr (and so a PostfixExpr), not an AxisStep.
	bool AtPrimary() const
	{
		const Token& t = Peek();
		switch (t.kind)
		{
		case TokenKind::Integer:
		case TokenKind::Decimal:
		case TokenKind::Double:
		case TokenKind::String:
			return true;
		case TokenKind::Symbol:
			return t.text == "$" || t.text == "(" || t.text == "." || t.text == "[" || t.text == "?";
		case TokenKind::Name:
		case TokenKind::BracedName:
			if (AtSymbol("#", 1))
				return true;
			if (AtSymbol("(", 1))
				return !AtKindTest();
			return AtSymbol("{", 1) && (IsKeyword(t, "map") || IsKeyword(t, "array"));
		default:
			return false;
		}
	}

	// True when the current token can begin a StepExpr.
	bool AtRelativePathStart() const
	{
		if (AtPrimary())
			return true;
		const Token& t = Peek();
		return IsEQName(t) || t.kind == TokenKind::Wildcard || IsSymbol(t, "*") || IsSymbol(t, "@") || IsSymbol(t, "..");
	}

	// StepExpr: PostfixExpr | AxisStep
	std::unique_ptr<Ast> ParseStepExpr()
	{
		if (AtPrimary())
			return ParsePostfix();
		return ParseAxisStep();
	}

	// AxisStep: (axis "::" | "@")? NodeTest, or "..", then predicates. With no axis written it is the child axis -
	// the attribute axis for an attribute test, the namespace axis for a namespace-node test (XPath 3.1 3.3.5).
	std::unique_ptr<Ast> ParseAxisStep()
	{
		std::unique_ptr<Ast> step = ParseStepHead();
		while (AtSymbol("["))
			step->children.push_back(ParsePredicate());
		return step;
	}

	// An axis step without its predicates.
	__declspec(noinline) std::unique_ptr<Ast> ParseStepHead()
	{
		const Token& t = Peek();
		std::unique_ptr<Ast> step = Make(AstKind::Step, t);
		if (IsSymbol(t, ".."))
		{
			Take();
			step->axis = Axis::Parent;
			step->test = std::make_unique<NodeTest>();
			step->test->kind = NodeTest::Kind::AnyKind;
		}
		else if (IsSymbol(t, "@"))
		{
			Take();
			step->axis = Axis::Attribute;
			step->test = ParseNodeTest();
		}
		else if (t.kind == TokenKind::Name && t.prefix.empty() && AtSymbol("::", 1))
		{
			if (!AxisNamed(t.text, step->axis))
				FailAbout(t, "is not the name of an axis");
			Take();
			Take();	 // "::"
			step->test = ParseNodeTest();
		}
		else
		{
			step->test = ParseNodeTest();
			const NodeTest::Kind kind = step->test->kind;
			step->axis = kind == NodeTest::Kind::Attribute || kind == NodeTest::Kind::SchemaAttribute ? Axis::Attribute
						 : kind == NodeTest::Kind::NamespaceNode									   ? Axis::Namespace
																									   : Axis::Child;
		}
		return step;
	}

	// NodeTest: KindTest | EQName | Wildcard ("*", "p:*", "*:l", "Q{u}*").
	__declspec(noinline) std::unique_ptr<NodeTest> ParseNodeTest()
	{
		if (AtKindTest())
			return ParseKindTest();
		const Token& t = Peek();
		auto test = std::make_unique<NodeTest>();
		if (IsSymbol(t, "*") || t.kind == TokenKind::Wildcard)
		{
			test->kind = NodeTest::Kind::Wildcard;
			test->name.prefix = t.prefix;
			test->name.local = t.local;
			test->name.uri = t.uri;
			test->name.braced = t.kind == TokenKind::Wildcard && t.text.compare(0, 2, "Q{") == 0;
			Take();
			return test;
		}
		if (!IsEQName(t))
			FailExpected(t, "a name test or a kind test", false);
		test->kind = NodeTest::Kind::Name;
		TakeEQName(test->name, "a name");
		return test;
	}

	// KindTest (XPath 3.1 section 2.5.5), its name and "(" at the current token.
	__declspec(noinline) std::unique_ptr<NodeTest> ParseKindTest()
	{
		using Kind = NodeTest::Kind;
		const std::string& k = Take().text;
		Take();	 // '('
		auto test = std::make_unique<NodeTest>();
		if (k == "node")
		{
			test->kind = Kind::AnyKind;
		}
		else if (k == "text")
		{
			test->kind = Kind::Text;
		}
		else if (k == "comment")
		{
			test->kind = Kind::Comment;
		}
		else if (k == "namespace-node")
		{
			test->kind = Kind::NamespaceNode;
		}
		else if (k == "processing-instruction")
		{
			// PITest: "processing-instruction" "(" (NCName | StringLiteral)? ")"
			test->kind = Kind::PI;
			const Token& target = Peek();
			if ((target.kind == TokenKind::Name && target.prefix.empty()) || target.kind == TokenKind::String)
				test->piTarget = Take().text;
			else if (!IsSymbol(target, ")"))
				FailExpected(target, "a name, a string literal or ')'", false);
		}
		else if (k == "element" || k == "attribute")
		{
			// "(" ((Name | "*") ("," TypeName)?)? ")", an element's type name possibly followed by "?"
			test->kind = k == "element" ? Kind::Element : Kind::Attribute;
			if (!AtSymbol(")"))
			{
				test->hasName = true;
				if (AtSymbol("*"))
				{
					Take();
					test->wildcardName = true;
				}
				else
				{
					TakeEQName(test->name, k == "element" ? "an element name or '*'" : "an attribute name or '*'");
				}
				if (AtSymbol(","))
				{
					Take();
					test->hasType = true;
					TakeEQName(test->typeName, "a type name");
					if (test->kind == Kind::Element && AtSymbol("?"))
					{
						Take();
						test->nillable = true;
					}
				}
			}
		}
		else if (k == "schema-element" || k == "schema-attribute")
		{
			test->kind = k == "schema-element" ? Kind::SchemaElement : Kind::SchemaAttribute;
			test->hasName = true;
			TakeEQName(test->name, k == "schema-element" ? "an element name" : "an attribute name");
		}
		else
		{
			// DocumentTest: "document-node" "(" (ElementTest | SchemaElementTest)? ")"
			test->kind = Kind::Document;
			if (!AtSymbol(")"))
			{
				if (!(AtKeyword("element") || AtKeyword("schema-element")) || !AtSymbol("(", 1))
					FailExpected(Peek(), "element(...), schema-element(...) or ')'", false);
				test->documentElement = ParseKindTest();
			}
		}
		ExpectSymbol(")");
		return test;
	}

	// Predicate: "[" Expr "]"
	std::unique_ptr<Ast> ParsePredicate()
	{
		std::unique_ptr<Ast> predicate = Make(AstKind::Predicate, Take());
		predicate->children.push_back(ParseExpr());
		ExpectSymbol("]");
		return predicate;
	}

	// PostfixExpr: PrimaryExpr (Predicate | ArgumentList | Lookup)*
	std::unique_ptr<Ast> ParsePostfix()
	{
		const Token& start = Peek();
		std::unique_ptr<Ast> primary = ParsePrimary();
		if (!AtSymbol("[") && !AtSymbol("(") && !AtSymbol("?"))
			return primary;
		return ParsePostfixChain(std::move(primary), start);
	}

	// The predicates, argument lists and lookups after a primary expression that starts at start.
	__declspec(noinline) std::unique_ptr<Ast> ParsePostfixChain(std::unique_ptr<Ast> primary, const Token& start)
	{
		std::unique_ptr<Ast> node = Make(AstKind::Postfix, start);
		node->children.push_back(std::move(primary));
		for (;;)
		{
			if (AtSymbol("["))
			{
				node->children.push_back(ParsePredicate());
			}
			else if (AtSymbol("("))
			{
				std::unique_ptr<Ast> arguments = Make(AstKind::Arguments, Peek());
				ParseArguments(*arguments);
				node->children.push_back(std::move(arguments));
			}
			else if (AtSymbol("?"))
			{
				std::unique_ptr<Ast> lookup = Make(AstKind::Lookup, Take());
				ParseKeySpecifier(*lookup);
				node->children.push_back(std::move(lookup));
			}
			else
			{
				return node;
			}
		}
	}

	// ArgumentList: "(" (Argument ("," Argument)*)? ")", appended to call's children. A lone "?" is a placeholder.
	void ParseArguments(Ast& call)
	{
		ExpectSymbol("(");
		if (AtSymbol(")"))
		{
			Take();
			return;
		}
		for (;;)
		{
			if (AtSymbol("?") && (AtSymbol(",", 1) || AtSymbol(")", 1)))
				call.children.push_back(Make(AstKind::Placeholder, Take()));
			else
				call.children.push_back(ParseExprSingle());
			if (!AtSymbol(","))
				break;
			Take();
		}
		ExpectSymbol(")");
	}

	// KeySpecifier: NCName | IntegerLiteral | ParenthesizedExpr | "*"
	void ParseKeySpecifier(Ast& lookup)
	{
		const Token& k = Peek();
		if ((k.kind == TokenKind::Name && k.prefix.empty()) || k.kind == TokenKind::Integer || IsSymbol(k, "*"))
		{
			lookup.text = Take().text;
			return;
		}
		if (IsSymbol(k, "("))
		{
			lookup.children.push_back(ParseParenthesized());
			return;
		}
		FailExpected(k, "a name, an integer, '*' or a parenthesized expression after '?'", false);
	}

	// ---- primary expressions

	std::unique_ptr<Ast> ParsePrimary()
	{
		const Token& t = Peek();
		switch (t.kind)
		{
		case TokenKind::Integer:
		case TokenKind::Decimal:
		case TokenKind::Double:
		case TokenKind::String:
			return ParseLiteral();
		case TokenKind::Symbol:
			if (t.text == "$")
				return ParseVarRef();
			if (t.text == "(")
				return ParseParenthesized();
			if (t.text == ".")
				return Make(AstKind::ContextItem, Take());
			if (t.text == "[")
				return ParseSquareArray();
			if (t.text == "?")
				return ParseUnaryLookup();
			break;
		case TokenKind::Name:
		case TokenKind::BracedName:
			if (IsKeyword(t, "function") && AtSymbol("(", 1))
				return ParseInlineFunction();
			if (IsKeyword(t, "map") && AtSymbol("{", 1))
				return ParseMap();
			if (IsKeyword(t, "array") && AtSymbol("{", 1))
				return ParseCurlyArray();
			// A function call or reference may not use these names unprefixed (XPath 3.1 A.1.2, reserved-function-names).
			if (t.kind == TokenKind::Name && t.prefix.empty() && IsReservedFunctionName(t.text))
				FailAbout(t, "is a reserved name: a function of that name needs a prefix");
			if (AtSymbol("#", 1))
				return ParseFunctionRef();
			return ParseFunctionCall();
		default:
			break;
		}
		Unexpected(t);
	}

	// A numeric or string literal.
	__declspec(noinline) std::unique_ptr<Ast> ParseLiteral()
	{
		const Token& t = Peek();
		const AstKind kind = t.kind == TokenKind::Integer	? AstKind::Integer
							 : t.kind == TokenKind::Decimal ? AstKind::Decimal
							 : t.kind == TokenKind::Double	? AstKind::Double
															: AstKind::String;
		std::unique_ptr<Ast> literal = Make(kind, t);
		literal->text = Take().text;
		return literal;
	}

	// UnaryLookup: "?" KeySpecifier
	__declspec(noinline) std::unique_ptr<Ast> ParseUnaryLookup()
	{
		std::unique_ptr<Ast> lookup = Make(AstKind::UnaryLookup, Take());
		ParseKeySpecifier(*lookup);
		return lookup;
	}

	// VarRef: "$" EQName
	__declspec(noinline) std::unique_ptr<Ast> ParseVarRef()
	{
		std::unique_ptr<Ast> var = Make(AstKind::VarRef, Take());
		TakeEQName(var->name, "a variable name");
		return var;
	}

	// ParenthesizedExpr: "(" Expr? ")" - the expression itself, or Empty.
	std::unique_ptr<Ast> ParseParenthesized()
	{
		const Token& open = Take();
		if (AtSymbol(")"))
		{
			Take();
			return Make(AstKind::Empty, open);
		}
		std::unique_ptr<Ast> inner = ParseExpr();
		ExpectSymbol(")");
		return inner;
	}

	// EQName ArgumentList
	__declspec(noinline) std::unique_ptr<Ast> ParseFunctionCall()
	{
		std::unique_ptr<Ast> call = Make(AstKind::FunctionCall, Peek());
		TakeEQName(call->name, "a name");
		ParseArguments(*call);
		return call;
	}

	// NamedFunctionRef: EQName "#" IntegerLiteral
	__declspec(noinline) std::unique_ptr<Ast> ParseFunctionRef()
	{
		std::unique_ptr<Ast> ref = Make(AstKind::NamedFunctionRef, Peek());
		TakeEQName(ref->name, "a name");
		Take();	 // '#'
		if (Peek().kind != TokenKind::Integer)
			FailExpected(Peek(), "the arity (an integer) after '#'", false);
		ref->text = Take().text;
		return ref;
	}

	// InlineFunctionExpr: "function" "(" ParamList? ")" ("as" SequenceType)? FunctionBody
	__declspec(noinline) std::unique_ptr<Ast> ParseInlineFunction()
	{
		std::unique_ptr<Ast> function = Make(AstKind::InlineFunction, Take());
		ParseSignature(*function);
		const Token& open = ExpectSymbol("{");
		if (AtSymbol("}"))
			function->children.push_back(Make(AstKind::Empty, open));
		else
			function->children.push_back(ParseExpr());
		ExpectSymbol("}");
		return function;
	}

	// "(" ParamList? ")" ("as" SequenceType)? of an inline function: its Param children and its result type.
	__declspec(noinline) void ParseSignature(Ast& function)
	{
		ExpectSymbol("(");
		if (!AtSymbol(")"))
		{
			for (;;)
			{
				std::unique_ptr<Ast> param = Make(AstKind::Param, ExpectSymbol("$"));
				TakeEQName(param->name, "a parameter name");
				if (AtKeyword("as"))
				{
					Take();
					param->type = ParseSequenceType();
				}
				function.children.push_back(std::move(param));
				if (!AtSymbol(","))
					break;
				Take();
			}
		}
		ExpectSymbol(")");
		if (AtKeyword("as"))
		{
			Take();
			function.type = ParseSequenceType();
		}
	}

	// MapConstructor: "map" "{" (ExprSingle ":" ExprSingle ("," ExprSingle ":" ExprSingle)*)? "}"
	__declspec(noinline) std::unique_ptr<Ast> ParseMap()
	{
		std::unique_ptr<Ast> map = Make(AstKind::MapConstructor, Take());
		ExpectSymbol("{");
		if (!AtSymbol("}"))
		{
			for (;;)
			{
				std::unique_ptr<Ast> entry = Make(AstKind::MapEntry, Peek());
				entry->children.push_back(ParseExprSingle());
				ExpectSymbol(":");
				entry->children.push_back(ParseExprSingle());
				map->children.push_back(std::move(entry));
				if (!AtSymbol(","))
					break;
				Take();
			}
		}
		ExpectSymbol("}");
		return map;
	}

	// SquareArrayConstructor: "[" (ExprSingle ("," ExprSingle)*)? "]"
	__declspec(noinline) std::unique_ptr<Ast> ParseSquareArray()
	{
		std::unique_ptr<Ast> array = Make(AstKind::SquareArray, Take());
		if (!AtSymbol("]"))
		{
			for (;;)
			{
				array->children.push_back(ParseExprSingle());
				if (!AtSymbol(","))
					break;
				Take();
			}
		}
		ExpectSymbol("]");
		return array;
	}

	// CurlyArrayConstructor: "array" "{" Expr? "}"
	__declspec(noinline) std::unique_ptr<Ast> ParseCurlyArray()
	{
		std::unique_ptr<Ast> array = Make(AstKind::CurlyArray, Take());
		ExpectSymbol("{");
		if (!AtSymbol("}"))
			array->children.push_back(ParseExpr());
		ExpectSymbol("}");
		return array;
	}

	// ---- types

	// SequenceType: "empty-sequence" "(" ")" | ItemType OccurrenceIndicator?. A '?', '*' or '+' right after the
	// item type is always its occurrence indicator (XPath 3.1 A.1.2, occurrence-indicators).
	std::unique_ptr<SequenceType> ParseSequenceType()
	{
		if (AtKeyword("empty-sequence") && AtSymbol("(", 1))
		{
			Take();
			Take();
			ExpectSymbol(")");
			auto type = std::make_unique<SequenceType>();
			type->kind = SequenceType::Kind::EmptySequence;
			return type;
		}
		std::unique_ptr<SequenceType> type = ParseItemType();
		if (AtSymbol("?") || AtSymbol("*") || AtSymbol("+"))
			type->occurrence = Take().text[0];
		return type;
	}

	// ItemType (XPath 3.1 section 2.5.4): a kind test, item(), function(*), function(T, ...) as T, map(*),
	// map(K, T), array(*), array(T), an atomic or union type name, or an item type in parentheses.
	std::unique_ptr<SequenceType> ParseItemType()
	{
		using Kind = SequenceType::Kind;
		const Token& t = Peek();
		const Nest nest(*this, t);	// function, map and array types hold sequence types
		auto type = std::make_unique<SequenceType>();
		if (AtKindTest())
		{
			type->kind = Kind::KindTest;
			type->kindTest = ParseKindTest();
			return type;
		}
		if (AtSymbol("(", 1) && (IsKeyword(t, "item") || IsKeyword(t, "function") || IsKeyword(t, "map") || IsKeyword(t, "array")))
		{
			const std::string& k = Take().text;
			Take();	 // '('
			if (k == "item")
			{
				ExpectSymbol(")");
				type->kind = Kind::Item;
				return type;
			}
			if (AtSymbol("*"))
			{
				Take();
				ExpectSymbol(")");
				type->kind = k == "function" ? Kind::AnyFunction : k == "map" ? Kind::AnyMap : Kind::AnyArray;
				return type;
			}
			if (k == "function")
			{
				type->kind = Kind::TypedFunction;
				if (!AtSymbol(")"))
				{
					for (;;)
					{
						type->params.push_back(ParseSequenceType());
						if (!AtSymbol(","))
							break;
						Take();
					}
				}
				ExpectSymbol(")");
				ExpectKeyword("as");
				type->result = ParseSequenceType();
				return type;
			}
			if (k == "map")
			{
				type->kind = Kind::TypedMap;
				TakeEQName(type->atomic, "an atomic type name");
				ExpectSymbol(",");
				type->params.push_back(ParseSequenceType());
				ExpectSymbol(")");
				return type;
			}
			type->kind = Kind::TypedArray;
			type->params.push_back(ParseSequenceType());
			ExpectSymbol(")");
			return type;
		}
		if (IsSymbol(t, "("))
		{
			Take();
			type = ParseItemType();
			ExpectSymbol(")");
			type->parenthesized = true;
			return type;
		}
		type->kind = Kind::Atomic;
		TakeEQName(type->atomic, "a sequence type");
		return type;
	}

	// SingleType: SimpleTypeName "?"?
	__declspec(noinline) std::unique_ptr<SequenceType> ParseSingleType()
	{
		auto type = std::make_unique<SequenceType>();
		type->kind = SequenceType::Kind::Atomic;
		TakeEQName(type->atomic, "a type name");
		if (AtSymbol("?"))
			type->occurrence = Take().text[0];
		return type;
	}
};

}	// namespace

std::unique_ptr<Ast> ParseXPath(std::string_view expression)
{
	return Parser(expression).Run();
}

std::unique_ptr<SequenceType> ParseSequenceType(std::string_view text)
{
	return Parser(text).RunSequenceType();
}

}	// namespace kx::xpath
