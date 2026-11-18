#include "xdm/Operators.h"

#include "core/Error.h"

#include <algorithm>
#include <cmath>

namespace kx::xdm
{

namespace
{

[[noreturn]] void Fail(const char* code, const std::string& message)
{
	throw XPathError(code, message, 0, 0);
}

std::string TypeName(Type type)
{
	return std::string("xs:") + LocalName(type);
}

// The numeric types in the order of promotion (XPath 3.1 B.1).
enum class Numeric
{
	Integer,
	Decimal,
	Float,
	Double,
};

Numeric KindOf(const Atomic& a)
{
	const Type t = a.GetType();
	if (t == Type::Double)
		return Numeric::Double;
	if (t == Type::Float)
		return Numeric::Float;
	return IsSubtype(t, Type::Integer) ? Numeric::Integer : Numeric::Decimal;
}

// An arithmetic operand: xs:untypedAtomic as xs:double, anything else that is not a number refused.
Atomic Operand(const Atomic& a)
{
	if (a.GetType() == Type::UntypedAtomic)
		return Cast(a, Type::Double, nullptr);
	if (!IsNumeric(a.GetType()))
		Fail("XPTY0004", "an arithmetic operand must be a number, not an " + TypeName(a.GetType()));
	return a;
}

kx::Decimal AsDecimalValue(const Atomic& a)
{
	return KindOf(a) == Numeric::Integer ? kx::Decimal(a.AsInteger()) : a.AsDecimal();
}

float AsFloatValue(const Atomic& a)
{
	switch (KindOf(a))
	{
	case Numeric::Integer:
		return kx::Decimal(a.AsInteger()).ToFloat();
	case Numeric::Decimal:
		return a.AsDecimal().ToFloat();
	default:
		return a.AsFloat();
	}
}

double AsDoubleValue(const Atomic& a)
{
	switch (KindOf(a))
	{
	case Numeric::Integer:
		return a.AsInteger().ToDouble();
	case Numeric::Decimal:
		return a.AsDecimal().ToDouble();
	case Numeric::Float:
		return a.AsFloat();
	default:
		return a.AsDouble();
	}
}

[[noreturn]] void DivisionByZero()
{
	Fail("FOAR0001", "division by zero");
}

// idiv on doubles (a float division is done in float before it gets here): F&O 3.1 section 4.2.5.
Atomic IntegerDivideReal(double a, double b, double quotient)
{
	if (b == 0)
		DivisionByZero();
	if (std::isnan(a) || std::isnan(b) || std::isinf(a))
		Fail("FOAR0002", "idiv of NaN or of an infinity");
	if (std::isinf(b))
		return Atomic::FromInteger(kx::Integer(0));
	const double q = std::trunc(quotient);
	if (!std::isfinite(q))
		Fail("FOAR0002", "the result of idiv is too large");
	return Atomic::FromInteger(kx::Integer::FromDouble(q));
}

bool IsStringLike(Type primitive)
{
	return primitive == Type::String || primitive == Type::AnyUri;
}

bool Holds(CompareOp op, int c)
{
	switch (op)
	{
	case CompareOp::Eq:
		return c == 0;
	case CompareOp::Ne:
		return c != 0;
	case CompareOp::Lt:
		return c < 0;
	case CompareOp::Le:
		return c <= 0;
	case CompareOp::Gt:
		return c > 0;
	case CompareOp::Ge:
		return c >= 0;
	}
	return false;
}

template <typename Real>
int CompareReal(Real x, Real y, bool& unordered)
{
	unordered = std::isnan(x) || std::isnan(y);
	return x < y ? -1 : (x > y ? 1 : 0);
}

}	// namespace

Atomic Arithmetic(ArithOp op, const Atomic& left, const Atomic& right)
{
	const Atomic a = Operand(left);
	const Atomic b = Operand(right);
	switch (std::max(KindOf(a), KindOf(b)))
	{
	case Numeric::Integer:
	{
		const kx::Integer& x = a.AsInteger();
		const kx::Integer& y = b.AsInteger();
		switch (op)
		{
		case ArithOp::Add:
			return Atomic::FromInteger(x + y);
		case ArithOp::Subtract:
			return Atomic::FromInteger(x - y);
		case ArithOp::Multiply:
			return Atomic::FromInteger(x * y);
		case ArithOp::Divide:
		{
			kx::Decimal q;
			if (!kx::Decimal::Divide(kx::Decimal(x), kx::Decimal(y), q))
				DivisionByZero();
			return Atomic::FromDecimal(q);
		}
		case ArithOp::IntegerDivide:
		case ArithOp::Mod:
		{
			kx::Integer q;
			kx::Integer r;
			if (!kx::Integer::DivMod(x, y, q, r))
				DivisionByZero();
			return Atomic::FromInteger(op == ArithOp::Mod ? r : q);
		}
		}
		break;
	}
	case Numeric::Decimal:
	{
		const kx::Decimal x = AsDecimalValue(a);
		const kx::Decimal y = AsDecimalValue(b);
		switch (op)
		{
		case ArithOp::Add:
			return Atomic::FromDecimal(x + y);
		case ArithOp::Subtract:
			return Atomic::FromDecimal(x - y);
		case ArithOp::Multiply:
			return Atomic::FromDecimal(x * y);
		case ArithOp::Divide:
		{
			kx::Decimal q;
			if (!kx::Decimal::Divide(x, y, q))
				DivisionByZero();
			return Atomic::FromDecimal(q);
		}
		case ArithOp::IntegerDivide:
		{
			kx::Integer q;
			if (!kx::Decimal::IntegerDivide(x, y, q))
				DivisionByZero();
			return Atomic::FromInteger(q);
		}
		case ArithOp::Mod:
		{
			kx::Decimal r;
			if (!kx::Decimal::Mod(x, y, r))
				DivisionByZero();
			return Atomic::FromDecimal(r);
		}
		}
		break;
	}
	case Numeric::Float:
	{
		const float x = AsFloatValue(a);
		const float y = AsFloatValue(b);
		switch (op)
		{
		case ArithOp::Add:
			return Atomic::FromFloat(x + y);
		case ArithOp::Subtract:
			return Atomic::FromFloat(x - y);
		case ArithOp::Multiply:
			return Atomic::FromFloat(x * y);
		case ArithOp::Divide:
			return Atomic::FromFloat(x / y);
		case ArithOp::IntegerDivide:
			return IntegerDivideReal(x, y, y == 0 ? 0 : static_cast<double>(x / y));
		case ArithOp::Mod:
			return Atomic::FromFloat(std::fmod(x, y));
		}
		break;
	}
	case Numeric::Double:
	{
		const double x = AsDoubleValue(a);
		const double y = AsDoubleValue(b);
		switch (op)
		{
		case ArithOp::Add:
			return Atomic::FromDouble(x + y);
		case ArithOp::Subtract:
			return Atomic::FromDouble(x - y);
		case ArithOp::Multiply:
			return Atomic::FromDouble(x * y);
		case ArithOp::Divide:
			return Atomic::FromDouble(x / y);
		case ArithOp::IntegerDivide:
			return IntegerDivideReal(x, y, y == 0 ? 0 : x / y);
		case ArithOp::Mod:
			return Atomic::FromDouble(std::fmod(x, y));
		}
		break;
	}
	}
	Fail("XPTY0004", "an arithmetic operation that is not known");
}

Atomic Negate(const Atomic& value)
{
	const Atomic a = Operand(value);
	switch (KindOf(a))
	{
	case Numeric::Integer:
		return Atomic::FromInteger(-a.AsInteger());
	case Numeric::Decimal:
		return Atomic::FromDecimal(-a.AsDecimal());
	case Numeric::Float:
		return Atomic::FromFloat(-a.AsFloat());
	default:
		return Atomic::FromDouble(-a.AsDouble());
	}
}

Atomic UnaryPlus(const Atomic& value)
{
	return Operand(value);
}

bool ValueCompare(CompareOp op, const Atomic& left, const Atomic& right)
{
	const Atomic a = left.GetType() == Type::UntypedAtomic ? Atomic::FromString(left.AsString()) : left;
	const Atomic b = right.GetType() == Type::UntypedAtomic ? Atomic::FromString(right.AsString()) : right;
	const Type pa = PrimitiveOf(a.GetType());
	const Type pb = PrimitiveOf(b.GetType());
	int c = 0;
	bool unordered = false;
	if (IsNumeric(a.GetType()) && IsNumeric(b.GetType()))
	{
		switch (std::max(KindOf(a), KindOf(b)))
		{
		case Numeric::Integer:
			c = Compare(a.AsInteger(), b.AsInteger());
			break;
		case Numeric::Decimal:
			c = Compare(AsDecimalValue(a), AsDecimalValue(b));
			break;
		case Numeric::Float:
			c = CompareReal(AsFloatValue(a), AsFloatValue(b), unordered);
			break;
		case Numeric::Double:
			c = CompareReal(AsDoubleValue(a), AsDoubleValue(b), unordered);
			break;
		}
	}
	else if (IsStringLike(pa) && IsStringLike(pb))
	{
		const int r = a.AsString().compare(b.AsString());  // UTF-8 byte order is code point order
		c = r < 0 ? -1 : (r > 0 ? 1 : 0);
	}
	else if (pa == Type::Boolean && pb == Type::Boolean)
	{
		c = static_cast<int>(a.AsBoolean()) - static_cast<int>(b.AsBoolean());
	}
	else if ((pa == Type::QName || pa == Type::Notation) && pa == pb)
	{
		if (op != CompareOp::Eq && op != CompareOp::Ne)
			Fail("XPTY0004", TypeName(a.GetType()) + " values have no order");
		const QNameValue& x = a.AsQName();
		const QNameValue& y = b.AsQName();
		const bool equal = x.uri == y.uri && x.local == y.local;
		return op == CompareOp::Eq ? equal : !equal;
	}
	else
	{
		Fail("XPTY0004", "an " + TypeName(a.GetType()) + " and an " + TypeName(b.GetType()) + " cannot be compared");
	}
	if (unordered)
		return op == CompareOp::Ne;
	return Holds(op, c);
}

bool GeneralComparePair(CompareOp op, const Atomic& a, const Atomic& b, const PrefixResolver* resolver)
{
	const bool untypedA = a.GetType() == Type::UntypedAtomic;
	const bool untypedB = b.GetType() == Type::UntypedAtomic;
	if (untypedA == untypedB)
		return ValueCompare(op, a, b);	// both untyped compare as strings there
	const Atomic& untyped = untypedA ? a : b;
	const Atomic& other = untypedA ? b : a;
	const Type target = IsNumeric(other.GetType()) ? Type::Double : PrimitiveOf(other.GetType());
	const Atomic cast = Cast(untyped, target, resolver);
	return untypedA ? ValueCompare(op, cast, b) : ValueCompare(op, a, cast);
}

}	// namespace kx::xdm
