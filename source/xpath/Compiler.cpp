// Compiling the syntax tree into the expression tree: names resolved in the static context (namespace prefixes,
// variables to slots), literals made values, the static errors raised. What this version does not do yet
// is KXNI0001.
#include "xpath/XPath.h"

#include "core/Decimal.h"
#include "core/Double.h"
#include "core/Error.h"
#include "core/Integer.h"
#include "xdm/Type.h"
#include "xpath/Ast.h"
#include "xpath/Expr.h"
#include "xpath/NodeTest.h"
#include "xpath/Parser.h"
#include "xpath/SequenceTypes.h"

#include <utility>

namespace kx::xpath
{

CompiledXPath::CompiledXPath(std::unique_ptr<Expr> root, uint32_t slotCount, size_t externalCount)
	: root_(std::move(root)), slotCount_(slotCount), externalCount_(externalCount)
{
}

CompiledXPath::~CompiledXPath() = default;

namespace
{

Place PlaceOf(const Ast& ast)
{
	return Place{ast.line, ast.column};
}

[[noreturn]] void StaticError(const char* code, const std::string& message, const Ast& at)
{
	throw XPathError(code, message, at.line, at.column);
}

[[noreturn]] void NotYet(const std::string& what, const Ast& at)
{
	StaticError("KXNI0001", what + " not implemented yet", at);
}

// A function's name with the prefix its specification uses (fn:, math:, map:, array:), however it was written,
// so that the same missing function is always named the same way.
std::string CanonicalName(const std::string& uri, const QName& name)
{
	if (uri == kFnNamespace)
		return "fn:" + name.local;
	if (uri == kMathNamespace)
		return "math:" + name.local;
	if (uri == kMapNamespace)
		return "map:" + name.local;
	if (uri == kArrayNamespace)
		return "array:" + name.local;
	return Display(name);
}

xdm::CompareOp CompareOpOf(const std::string& op)
{
	if (op == "=" || op == "eq")
		return xdm::CompareOp::Eq;
	if (op == "!=" || op == "ne")
		return xdm::CompareOp::Ne;
	if (op == "<" || op == "lt")
		return xdm::CompareOp::Lt;
	if (op == "<=" || op == "le")
		return xdm::CompareOp::Le;
	if (op == ">" || op == "gt")
		return xdm::CompareOp::Gt;
	return xdm::CompareOp::Ge;
}

xdm::ArithOp ArithOpOf(const std::string& op)
{
	if (op == "+")
		return xdm::ArithOp::Add;
	if (op == "-")
		return xdm::ArithOp::Subtract;
	if (op == "*")
		return xdm::ArithOp::Multiply;
	if (op == "div")
		return xdm::ArithOp::Divide;
	if (op == "idiv")
		return xdm::ArithOp::IntegerDivide;
	return xdm::ArithOp::Mod;
}

class Compiler
{
public:
	Compiler(const StaticContext& sc, NamePool& pool) : sc_(sc), pool_(pool), namespaces_(MakeNamespaces(sc)) {}

	ExprPtr Compile(const Ast& ast)
	{
		switch (ast.kind)
		{
		case AstKind::Integer:
		case AstKind::Decimal:
		case AstKind::Double:
		case AstKind::String:
			return CompileLiteral(ast);
		case AstKind::VarRef:
			return CompileVariable(ast);
		case AstKind::ContextItem:
			return MakeContextItem(PlaceOf(ast));
		case AstKind::Empty:
			return MakeEmpty(PlaceOf(ast));
		case AstKind::Sequence:
			return MakeSequence(CompileAll(ast.children), PlaceOf(ast));
		case AstKind::For:
		case AstKind::Let:
		case AstKind::Some:
		case AstKind::Every:
			return CompileBinding(ast);
		case AstKind::If:
			return CompileIf(ast);
		case AstKind::Or:
		case AstKind::And:
			return MakeLogical(ast.kind == AstKind::And, CompileAll(ast.children), PlaceOf(ast));
		case AstKind::GeneralCompare:
		case AstKind::ValueCompare:
			return CompileComparison(ast);
		case AstKind::Concat:
			return MakeConcat(CompileAll(ast.children), PlaceOf(ast));
		case AstKind::Range:
			return CompileRange(ast);
		case AstKind::Additive:
		case AstKind::Multiplicative:
			return CompileArithmetic(ast);
		case AstKind::Unary:
			return CompileUnary(ast);
		case AstKind::SimpleMap:
			return MakeSimpleMap(CompileAll(ast.children), PlaceOf(ast));
		case AstKind::Postfix:
			return CompilePostfix(ast);
		case AstKind::InstanceOf:
		case AstKind::TreatAs:
		case AstKind::CastableAs:
		case AstKind::CastAs:
			return CompileTypeExpression(ast);
		case AstKind::FunctionCall:
			return CompileFunctionCall(ast, nullptr);
		case AstKind::Arrow:
			return CompileArrow(ast);
		default:
			return CompileNotYet(ast);
		}
	}

	uint32_t SlotCount() const { return slotCount_; }

private:
	struct Binding
	{
		std::string uri;
		std::string local;
		uint32_t slot;
	};

	const StaticContext& sc_;
	NamePool& pool_;
	NamespacesPtr namespaces_;
	std::vector<Binding> scope_;  // the local variables in scope, innermost last
	uint32_t slotCount_ = 0;

	static NamespacesPtr MakeNamespaces(const StaticContext& sc)
	{
		auto ns = std::make_shared<StaticNamespaces>();
		ns->bindings = sc.namespaces;
		ns->bindings["xml"] = kXmlNamespace;
		ns->defaultElementNamespace = sc.defaultElementNamespace;
		return ns;
	}

	std::string UriOf(const QName& name, const std::string& unprefixedUri, const Ast& at) const
	{
		return ResolveUri(name, sc_, unprefixedUri, PlaceOf(at));
	}

	// The target type of cast as / castable as: a generalized atomic type (XPath 3.1 section 3.14.2).
	CastTarget CastTargetOf(const SequenceType& type, const Ast& at) const
	{
		const std::string uri = UriOf(type.atomic, sc_.defaultElementNamespace, at);
		const std::string& local = type.atomic.local;
		CastTarget target;
		target.allowEmpty = type.occurrence == '?';
		if (uri == xdm::kXsNamespace)
		{
			if (local == "NOTATION" || local == "anySimpleType" || local == "anyAtomicType")
				StaticError("XPST0080", "nothing can be cast to xs:" + local, at);
			if (local == "anyType" || local == "untyped")
				StaticError("XQST0052", "xs:" + local + " is not a simple type", at);
			if (xdm::TypeNamed(local, target.type))
				return target;
			if (local == "numeric")
			{
				target.kind = CastTarget::Kind::Numeric;
				return target;
			}
			if (local == "error")
			{
				target.kind = CastTarget::Kind::Error;
				return target;
			}
			if (IsPendingAtomicType(local) || IsListType(local))
				NotYet("casts to xs:" + local + " are", at);
		}
		StaticError("XPST0051", "the type " + Display(type.atomic) + " is not an atomic type", at);
	}

	std::vector<ExprPtr> CompileAll(const std::vector<std::unique_ptr<Ast>>& children)
	{
		std::vector<ExprPtr> out;
		out.reserve(children.size());
		for (const std::unique_ptr<Ast>& child : children)
			out.push_back(Compile(*child));
		return out;
	}

	__declspec(noinline) ExprPtr CompileLiteral(const Ast& ast)
	{
		switch (ast.kind)
		{
		case AstKind::Integer:
		{
			kx::Integer value;
			if (!kx::Integer::Parse(ast.text, value))
				StaticError("XPST0003", "not an integer: " + ast.text, ast);
			return MakeLiteral(xdm::Atomic::FromInteger(std::move(value)), PlaceOf(ast));
		}
		case AstKind::Decimal:
		{
			kx::Decimal value;
			if (!kx::Decimal::Parse(ast.text, value))
				StaticError("XPST0003", "not a decimal: " + ast.text, ast);
			return MakeLiteral(xdm::Atomic::FromDecimal(std::move(value)), PlaceOf(ast));
		}
		case AstKind::Double:
		{
			double value = 0;
			if (!kx::ParseDouble(ast.text, value))
				StaticError("XPST0003", "not a double: " + ast.text, ast);
			return MakeLiteral(xdm::Atomic::FromDouble(value), PlaceOf(ast));
		}
		default:
			return MakeLiteral(xdm::Atomic::FromString(ast.text), PlaceOf(ast));
		}
	}

	__declspec(noinline) ExprPtr CompileVariable(const Ast& ast)
	{
		const std::string uri = UriOf(ast.name, std::string(), ast);
		for (auto it = scope_.rbegin(); it != scope_.rend(); ++it)
		{
			if (it->local == ast.name.local && it->uri == uri)
				return MakeLocalVariable(it->slot, PlaceOf(ast));
		}
		for (size_t i = 0; i < sc_.variables.size(); ++i)
		{
			if (sc_.variables[i].local == ast.name.local && sc_.variables[i].uri == uri)
				return MakeExternalVariable(i, PlaceOf(ast));
		}
		StaticError("XPST0008", "the variable $" + Display(ast.name) + " is not declared", ast);
	}

	// for / let / some / every with one binding: the bound expression is compiled outside the variable's
	// scope, the body inside it.
	__declspec(noinline) ExprPtr CompileBinding(const Ast& ast)
	{
		ExprPtr bound = Compile(*ast.children[0]);
		const std::string uri = UriOf(ast.name, std::string(), ast);
		const uint32_t slot = slotCount_++;
		scope_.push_back(Binding{uri, ast.name.local, slot});
		ExprPtr body = Compile(*ast.children[1]);
		scope_.pop_back();
		switch (ast.kind)
		{
		case AstKind::For:
			return MakeFor(slot, std::move(bound), std::move(body), PlaceOf(ast));
		case AstKind::Let:
			return MakeLet(slot, std::move(bound), std::move(body), PlaceOf(ast));
		default:
			return MakeQuantified(ast.kind == AstKind::Every, slot, std::move(bound), std::move(body), PlaceOf(ast));
		}
	}

	__declspec(noinline) ExprPtr CompileIf(const Ast& ast)
	{
		ExprPtr condition = Compile(*ast.children[0]);
		ExprPtr then = Compile(*ast.children[1]);
		ExprPtr otherwise = Compile(*ast.children[2]);
		return MakeIf(std::move(condition), std::move(then), std::move(otherwise), PlaceOf(ast));
	}

	__declspec(noinline) ExprPtr CompileComparison(const Ast& ast)
	{
		ExprPtr left = Compile(*ast.children[0]);
		ExprPtr right = Compile(*ast.children[1]);
		const xdm::CompareOp op = CompareOpOf(ast.text);
		if (ast.kind == AstKind::ValueCompare)
			return MakeValueCompare(op, std::move(left), std::move(right), PlaceOf(ast));
		return MakeGeneralCompare(op, std::move(left), std::move(right), namespaces_, PlaceOf(ast));
	}

	__declspec(noinline) ExprPtr CompileRange(const Ast& ast)
	{
		ExprPtr from = Compile(*ast.children[0]);
		ExprPtr to = Compile(*ast.children[1]);
		return MakeRange(std::move(from), std::move(to), PlaceOf(ast));
	}

	__declspec(noinline) ExprPtr CompileArithmetic(const Ast& ast)
	{
		std::vector<xdm::ArithOp> ops;
		ops.reserve(ast.ops.size());
		for (const std::string& op : ast.ops)
			ops.push_back(ArithOpOf(op));
		return MakeArithmetic(CompileAll(ast.children), std::move(ops), PlaceOf(ast));
	}

	__declspec(noinline) ExprPtr CompileUnary(const Ast& ast)
	{
		return MakeUnary(ast.text == "-", Compile(*ast.children[0]), PlaceOf(ast));
	}

	// A primary followed by predicates (argument lists and lookups come with function items, M1d).
	__declspec(noinline) ExprPtr CompilePostfix(const Ast& ast)
	{
		ExprPtr base = Compile(*ast.children[0]);
		std::vector<ExprPtr> predicates;
		for (size_t i = 1; i < ast.children.size(); ++i)
		{
			const Ast& part = *ast.children[i];
			if (part.kind != AstKind::Predicate)
				NotYet(part.kind == AstKind::Arguments ? "dynamic function calls are" : "lookups are", part);
			predicates.push_back(Compile(*part.children[0]));
		}
		return MakeFilter(std::move(base), std::move(predicates), PlaceOf(ast));
	}

	__declspec(noinline) ExprPtr CompileTypeExpression(const Ast& ast)
	{
		ExprPtr operand = Compile(*ast.children[0]);
		switch (ast.kind)
		{
		case AstKind::InstanceOf:
			return MakeInstanceOf(std::move(operand), ResolveSequenceType(*ast.type, sc_, pool_, PlaceOf(ast)), PlaceOf(ast));
		case AstKind::TreatAs:
			return MakeTreatAs(std::move(operand), ResolveSequenceType(*ast.type, sc_, pool_, PlaceOf(ast)), PlaceOf(ast));
		default:
			return MakeCast(std::move(operand), CastTargetOf(*ast.type, ast), namespaces_, ast.kind == AstKind::CastableAs, PlaceOf(ast));
		}
	}

	// A static function call; first, when given, is the operand of an arrow (the first argument).
	__declspec(noinline) ExprPtr CompileFunctionCall(const Ast& call, ExprPtr first)
	{
		std::vector<ExprPtr> args;
		args.reserve(call.children.size() + 1);
		if (first)
			args.push_back(std::move(first));
		for (const std::unique_ptr<Ast>& child : call.children)
		{
			if (child->kind == AstKind::Placeholder)
				NotYet("partial function applications are", *child);
			args.push_back(Compile(*child));
		}
		const std::string uri = UriOf(call.name, sc_.defaultFunctionNamespace, call);
		const FunctionLibrary& library = sc_.functions != nullptr ? *sc_.functions : CoreFunctions();
		const FunctionDef* def = library.Find(uri, call.name.local, args.size());
		if (def == nullptr)
		{
			const std::string arity = "#" + std::to_string(args.size());
			if (IsSpecFunction(uri, call.name.local, args.size()))
				NotYet(CanonicalName(uri, call.name) + arity + " is", call);
			if (uri == xdm::kXsNamespace && args.size() == 1 && (IsPendingAtomicType(call.name.local) || IsListType(call.name.local)))
				NotYet("xs:" + call.name.local + arity + " is", call);
			StaticError("XPST0017", "there is no function " + Display(call.name) + arity, call);
		}
		CallSite site{namespaces_, sc_.baseUri, PlaceOf(call)};
		return MakeFunctionCall(*def, std::move(args), std::move(site), PlaceOf(call));
	}

	// E => f(a) => g(): f(E, a), then g of that.
	__declspec(noinline) ExprPtr CompileArrow(const Ast& ast)
	{
		ExprPtr base = Compile(*ast.children[0]);
		for (size_t i = 1; i < ast.children.size(); ++i)
		{
			const Ast& call = *ast.children[i];
			if (call.kind != AstKind::FunctionCall)
				NotYet("dynamic function calls are", call);
			base = CompileFunctionCall(call, std::move(base));
		}
		return base;
	}

	__declspec(noinline) ExprPtr CompileNotYet(const Ast& ast)
	{
		switch (ast.kind)
		{
		case AstKind::Path:
		case AstKind::Root:
		case AstKind::Step:
		case AstKind::Union:
		case AstKind::IntersectExcept:
		case AstKind::NodeCompare:
			NotYet("paths and node operators are", ast);
		case AstKind::MapConstructor:
			NotYet("maps are", ast);
		case AstKind::SquareArray:
		case AstKind::CurlyArray:
			NotYet("arrays are", ast);
		case AstKind::UnaryLookup:
			NotYet("lookups are", ast);
		case AstKind::InlineFunction:
		case AstKind::NamedFunctionRef:
		case AstKind::DynamicCall:
		case AstKind::Placeholder:
			NotYet("function items are", ast);
		default:
			NotYet("this kind of expression is", ast);
		}
	}
};

}	// namespace

std::shared_ptr<const CompiledXPath> CompileXPath(std::string_view text, const StaticContext& sc, NamePool& pool)
{
	const std::unique_ptr<Ast> ast = ParseXPath(text);
	Compiler compiler(sc, pool);
	ExprPtr root = compiler.Compile(*ast);
	return std::make_shared<CompiledXPath>(std::move(root), compiler.SlotCount(), sc.variables.size());
}

xdm::Sequence Evaluate(const CompiledXPath& expr, DynamicContext& dc)
{
	if (dc.variables.size() < expr.ExternalCount())
		throw XPathError("XPDY0002", "the expression has " + std::to_string(expr.ExternalCount()) + " external variables, " +
										 std::to_string(dc.variables.size()) + " values were given",
						 0, 0);
	const DynamicContext::EvaluationScope scope(dc, expr.SlotCount());
	return expr.Root().Evaluate(dc);
}

}	// namespace kx::xpath
