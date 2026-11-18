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

QName NameOf(const Token& t)
{
	QName q;
	q.prefix = t.prefix;
	q.uri = t.uri;
	q.local = t.local;
	q.braced = t.kind == TokenKind::BracedName;
	return q;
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

	QName TakeEQName(const char* what)
	{
		if (!IsEQName(Peek()))
			FailExpected(Peek(), what, false);
		return NameOf(Take());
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
			binding->name = TakeEQName("a variable name");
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
				call->name = NameOf(Take());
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

	// RelativePathExpr: StepExpr ("/" StepExpr)*
	std::unique_ptr<Ast> ParsePath()
	{
		const Token& start = Peek();
		std::unique_ptr<Ast> first = ParseStepExpr();
		if (!AtSymbol("/"))
			return first;
		std::unique_ptr<Ast> path = Make(AstKind::Path, start);
		path->children.push_back(std::move(first));
		while (AtSymbol("/"))
		{
			Take();
			path->children.push_back(ParseStepExpr());
		}
		return path;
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
			if (AtSymbol("(", 1) || AtSymbol("#", 1))
				return true;
			return AtSymbol("{", 1) && (IsKeyword(t, "map") || IsKeyword(t, "array"));
		default:
			return false;
		}
	}

	// StepExpr: PostfixExpr | AxisStep
	std::unique_ptr<Ast> ParseStepExpr()
	{
		if (AtPrimary())
			return ParsePostfix();
		return ParseAxisStep();
	}

	// AxisStep: a name test on the child axis, then predicates.
	std::unique_ptr<Ast> ParseAxisStep()
	{
		const Token& t = Peek();
		if (!IsEQName(t))
			Unexpected(t);
		std::unique_ptr<Ast> step = Make(AstKind::Step, t);
		step->axis = Axis::Child;
		step->test = std::make_unique<NodeTest>();
		step->test->name = NameOf(Take());
		while (AtSymbol("["))
			step->children.push_back(ParsePredicate());
		return step;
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
		{
			const AstKind kind = t.kind == TokenKind::Integer	? AstKind::Integer
								 : t.kind == TokenKind::Decimal ? AstKind::Decimal
								 : t.kind == TokenKind::Double	? AstKind::Double
																: AstKind::String;
			std::unique_ptr<Ast> literal = Make(kind, t);
			literal->text = Take().text;
			return literal;
		}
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
			{
				std::unique_ptr<Ast> lookup = Make(AstKind::UnaryLookup, Take());
				ParseKeySpecifier(*lookup);
				return lookup;
			}
			break;
		case TokenKind::Name:
		case TokenKind::BracedName:
			if (IsKeyword(t, "function") && AtSymbol("(", 1))
				return ParseInlineFunction();
			if (IsKeyword(t, "map") && AtSymbol("{", 1))
				return ParseMap();
			if (IsKeyword(t, "array") && AtSymbol("{", 1))
				return ParseCurlyArray();
			if (AtSymbol("#", 1))
				return ParseFunctionRef();
			return ParseFunctionCall();
		default:
			break;
		}
		Unexpected(t);
	}

	// VarRef: "$" EQName
	std::unique_ptr<Ast> ParseVarRef()
	{
		std::unique_ptr<Ast> var = Make(AstKind::VarRef, Take());
		var->name = TakeEQName("a variable name");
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
	std::unique_ptr<Ast> ParseFunctionCall()
	{
		std::unique_ptr<Ast> call = Make(AstKind::FunctionCall, Peek());
		call->name = NameOf(Take());
		ParseArguments(*call);
		return call;
	}

	// NamedFunctionRef: EQName "#" IntegerLiteral
	std::unique_ptr<Ast> ParseFunctionRef()
	{
		std::unique_ptr<Ast> ref = Make(AstKind::NamedFunctionRef, Peek());
		ref->name = NameOf(Take());
		Take();	 // '#'
		if (Peek().kind != TokenKind::Integer)
			FailExpected(Peek(), "the arity (an integer) after '#'", false);
		ref->text = Take().text;
		return ref;
	}

	// InlineFunctionExpr: "function" "(" ParamList? ")" ("as" SequenceType)? FunctionBody
	std::unique_ptr<Ast> ParseInlineFunction()
	{
		std::unique_ptr<Ast> function = Make(AstKind::InlineFunction, Take());
		ExpectSymbol("(");
		if (!AtSymbol(")"))
		{
			for (;;)
			{
				std::unique_ptr<Ast> param = Make(AstKind::Param, ExpectSymbol("$"));
				param->name = TakeEQName("a parameter name");
				if (AtKeyword("as"))
				{
					Take();
					param->type = ParseSequenceType();
				}
				function->children.push_back(std::move(param));
				if (!AtSymbol(","))
					break;
				Take();
			}
		}
		ExpectSymbol(")");
		if (AtKeyword("as"))
		{
			Take();
			function->type = ParseSequenceType();
		}
		const Token& open = ExpectSymbol("{");
		if (AtSymbol("}"))
			function->children.push_back(Make(AstKind::Empty, open));
		else
			function->children.push_back(ParseExpr());
		ExpectSymbol("}");
		return function;
	}

	// MapConstructor: "map" "{" (ExprSingle ":" ExprSingle ("," ExprSingle ":" ExprSingle)*)? "}"
	std::unique_ptr<Ast> ParseMap()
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
	std::unique_ptr<Ast> ParseSquareArray()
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
	std::unique_ptr<Ast> ParseCurlyArray()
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
		auto type = std::make_unique<SequenceType>();
		if (AtKeyword("empty-sequence") && AtSymbol("(", 1))
		{
			Take();
			Take();
			ExpectSymbol(")");
			type->kind = SequenceType::Kind::EmptySequence;
			return type;
		}
		if (AtKeyword("item") && AtSymbol("(", 1))
		{
			Take();
			Take();
			ExpectSymbol(")");
			type->kind = SequenceType::Kind::Item;
		}
		else
		{
			type->kind = SequenceType::Kind::Atomic;
			type->atomic = TakeEQName("a sequence type");
		}
		if (AtSymbol("?") || AtSymbol("*") || AtSymbol("+"))
			type->occurrence = Take().text[0];
		return type;
	}

	// SingleType: SimpleTypeName "?"?
	std::unique_ptr<SequenceType> ParseSingleType()
	{
		auto type = std::make_unique<SequenceType>();
		type->kind = SequenceType::Kind::Atomic;
		type->atomic = TakeEQName("a type name");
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

}	// namespace kx::xpath
