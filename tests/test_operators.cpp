#include "Test.h"

#include "core/Error.h"
#include "xdm/Item.h"
#include "xdm/Operators.h"

#include <cstdint>
#include <limits>
#include <string>

namespace
{

using namespace kx::xdm;

const double kNaN = std::numeric_limits<double>::quiet_NaN();
const double kInf = std::numeric_limits<double>::infinity();

std::string Show(const Atomic& a)
{
	return std::string(LocalName(a.GetType())) + " " + StringValue(a);
}

// "<type> <value>" of a op b, or the error's code.
std::string A(ArithOp op, const Atomic& a, const Atomic& b)
{
	try
	{
		return Show(Arithmetic(op, a, b));
	}
	catch (const kx::XPathError& e)
	{
		return e.code;
	}
}

// "true", "false" or the error's code.
std::string V(CompareOp op, const Atomic& a, const Atomic& b)
{
	try
	{
		return ValueCompare(op, a, b) ? "true" : "false";
	}
	catch (const kx::XPathError& e)
	{
		return e.code;
	}
}

std::string G(CompareOp op, const Atomic& a, const Atomic& b)
{
	try
	{
		return GeneralComparePair(op, a, b) ? "true" : "false";
	}
	catch (const kx::XPathError& e)
	{
		return e.code;
	}
}

template <typename Unary>
std::string Un(Unary unary, const Atomic& a)
{
	try
	{
		return Show(unary(a));
	}
	catch (const kx::XPathError& e)
	{
		return e.code;
	}
}

Atomic I(const std::string& lexical, Type type = Type::Integer)
{
	kx::Integer v;
	kx::Integer::Parse(lexical, v);
	return Atomic::FromInteger(v, type);
}

Atomic Dec(const std::string& lexical)
{
	kx::Decimal v;
	kx::Decimal::Parse(lexical, v);
	return Atomic::FromDecimal(v);
}

Atomic D(double v)
{
	return Atomic::FromDouble(v);
}

Atomic F(float v)
{
	return Atomic::FromFloat(v);
}

Atomic S(const std::string& s, Type type = Type::String)
{
	return Atomic::FromString(s, type);
}

Atomic U(const std::string& s)
{
	return Atomic::FromString(s, Type::UntypedAtomic);
}

Atomic B(bool v)
{
	return Atomic::FromBoolean(v);
}

}	// namespace

KX_TEST(arith_integer_and_promotion)
{
	KX_CHECK_EQ(A(ArithOp::Add, I("2"), I("3")), std::string("integer 5"));
	KX_CHECK_EQ(A(ArithOp::Divide, I("7"), I("2")), std::string("decimal 3.5"));
	KX_CHECK_EQ(A(ArithOp::Divide, I("10"), I("4")), std::string("decimal 2.5"));
	KX_CHECK_EQ(A(ArithOp::IntegerDivide, I("7"), I("2")), std::string("integer 3"));
	KX_CHECK_EQ(A(ArithOp::IntegerDivide, I("-7"), I("2")), std::string("integer -3"));
	KX_CHECK_EQ(A(ArithOp::Mod, I("-7"), I("2")), std::string("integer -1"));
	KX_CHECK_EQ(A(ArithOp::Mod, I("7"), I("-2")), std::string("integer 1"));
	KX_CHECK_EQ(A(ArithOp::Add, I("9223372036854775807"), I("1")), std::string("integer 9223372036854775808"));
	KX_CHECK_EQ(A(ArithOp::Subtract, I("0"), I("-9223372036854775808")), std::string("integer 9223372036854775808"));
	KX_CHECK_EQ(A(ArithOp::Multiply, I("4294967296"), I("4294967296")), std::string("integer 18446744073709551616"));
	KX_CHECK_EQ(A(ArithOp::Add, I("1"), Dec("0.5")), std::string("decimal 1.5"));
	KX_CHECK_EQ(A(ArithOp::Add, I("1"), D(0.5)), std::string("double 1.5"));
	KX_CHECK_EQ(A(ArithOp::Add, F(1.5f), Dec("0.25")), std::string("float 1.75"));
	KX_CHECK_EQ(A(ArithOp::Add, F(1.5f), D(0.25)), std::string("double 1.75"));
	KX_CHECK_EQ(A(ArithOp::Add, U("3"), I("1")), std::string("double 4"));
	KX_CHECK_EQ(A(ArithOp::Add, I("1", Type::Byte), I("1", Type::Byte)), std::string("integer 2"));
	KX_CHECK_EQ(A(ArithOp::Multiply, Dec("0.1"), I("3")), std::string("decimal 0.3"));
	KX_CHECK_EQ(A(ArithOp::Multiply, D(0.1), I("3")), std::string("double 0.30000000000000004"));
	KX_CHECK_EQ(A(ArithOp::Divide, Dec("1"), Dec("3")), "decimal 0." + std::string(40, '3'));
	KX_CHECK_EQ(A(ArithOp::Mod, D(7.5), D(2)), std::string("double 1.5"));
	KX_CHECK_EQ(A(ArithOp::Mod, D(-7.5), D(2)), std::string("double -1.5"));
	KX_CHECK_EQ(A(ArithOp::IntegerDivide, D(7.5), D(2)), std::string("integer 3"));
	KX_CHECK_EQ(A(ArithOp::IntegerDivide, F(7.5f), F(2)), std::string("integer 3"));
	KX_CHECK_EQ(A(ArithOp::IntegerDivide, D(-7.5), D(2)), std::string("integer -3"));
	KX_CHECK_EQ(A(ArithOp::IntegerDivide, D(1), D(kInf)), std::string("integer 0"));
	KX_CHECK_EQ(A(ArithOp::IntegerDivide, Dec("10.5"), I("3")), std::string("integer 3"));
	KX_CHECK_EQ(A(ArithOp::Mod, Dec("10.5"), I("3")), std::string("decimal 1.5"));
}

KX_TEST(arith_errors)
{
	KX_CHECK_EQ(A(ArithOp::Divide, I("1"), I("0")), std::string("FOAR0001"));
	KX_CHECK_EQ(A(ArithOp::IntegerDivide, I("1"), I("0")), std::string("FOAR0001"));
	KX_CHECK_EQ(A(ArithOp::Mod, I("1"), I("0")), std::string("FOAR0001"));
	KX_CHECK_EQ(A(ArithOp::Divide, Dec("1.5"), Dec("0.0")), std::string("FOAR0001"));
	KX_CHECK_EQ(A(ArithOp::Divide, D(1), I("0")), std::string("double INF"));
	KX_CHECK_EQ(A(ArithOp::Divide, D(-1), I("0")), std::string("double -INF"));
	KX_CHECK_EQ(A(ArithOp::Divide, D(0), I("0")), std::string("double NaN"));
	KX_CHECK_EQ(A(ArithOp::Mod, D(1), D(0)), std::string("double NaN"));
	KX_CHECK_EQ(A(ArithOp::IntegerDivide, D(1), I("0")), std::string("FOAR0001"));
	KX_CHECK_EQ(A(ArithOp::IntegerDivide, D(kInf), I("1")), std::string("FOAR0002"));
	KX_CHECK_EQ(A(ArithOp::IntegerDivide, D(kNaN), I("1")), std::string("FOAR0002"));
	KX_CHECK_EQ(A(ArithOp::IntegerDivide, D(1), D(kNaN)), std::string("FOAR0002"));
	KX_CHECK_EQ(A(ArithOp::IntegerDivide, D(1e308), D(1e-308)), std::string("FOAR0002"));
	KX_CHECK_EQ(A(ArithOp::Add, S("a"), I("1")), std::string("XPTY0004"));
	KX_CHECK_EQ(A(ArithOp::Add, B(true), I("1")), std::string("XPTY0004"));
	KX_CHECK_EQ(A(ArithOp::Add, U("a"), I("1")), std::string("FORG0001"));
}

KX_TEST(arith_unary)
{
	KX_CHECK_EQ(Un(Negate, I("0")), std::string("integer 0"));
	KX_CHECK_EQ(Un(Negate, D(0.0)), std::string("double -0"));
	KX_CHECK_EQ(Un(Negate, I("-9223372036854775808")), std::string("integer 9223372036854775808"));
	KX_CHECK_EQ(Un(Negate, I("5", Type::Byte)), std::string("integer -5"));
	KX_CHECK_EQ(Un(Negate, U("1")), std::string("double -1"));
	KX_CHECK_EQ(Un(Negate, Dec("2.5")), std::string("decimal -2.5"));
	KX_CHECK_EQ(Un(Negate, F(1.5f)), std::string("float -1.5"));
	KX_CHECK_EQ(Un(Negate, S("1")), std::string("XPTY0004"));
	KX_CHECK_EQ(Un(UnaryPlus, U("2")), std::string("double 2"));
	KX_CHECK_EQ(Un(UnaryPlus, I("5", Type::Byte)), std::string("byte 5"));
	KX_CHECK_EQ(Un(UnaryPlus, B(true)), std::string("XPTY0004"));
}

KX_TEST(value_compare)
{
	KX_CHECK_EQ(V(CompareOp::Eq, I("1"), Dec("1.0")), std::string("true"));
	KX_CHECK_EQ(V(CompareOp::Eq, I("1"), D(1)), std::string("true"));
	KX_CHECK_EQ(V(CompareOp::Eq, Dec("0.1"), D(0.1)), std::string("true"));	// the decimal is promoted to double
	KX_CHECK_EQ(V(CompareOp::Eq, F(0.1f), D(0.1)), std::string("false"));
	KX_CHECK_EQ(V(CompareOp::Eq, Dec("0.1"), F(0.1f)), std::string("true"));
	KX_CHECK_EQ(V(CompareOp::Eq, D(kNaN), D(kNaN)), std::string("false"));
	KX_CHECK_EQ(V(CompareOp::Ne, D(kNaN), D(kNaN)), std::string("true"));
	KX_CHECK_EQ(V(CompareOp::Lt, D(kNaN), I("1")), std::string("false"));
	KX_CHECK_EQ(V(CompareOp::Ge, D(kNaN), I("1")), std::string("false"));
	KX_CHECK_EQ(V(CompareOp::Eq, D(-0.0), I("0")), std::string("true"));
	KX_CHECK_EQ(V(CompareOp::Eq, I("9007199254740993"), D(9007199254740992.0)), std::string("true"));	// integer -> double
	KX_CHECK_EQ(V(CompareOp::Lt, I("-1" + std::string(30, '0')), I("1")), std::string("true"));
	KX_CHECK_EQ(V(CompareOp::Eq, I("5", Type::Byte), I("5")), std::string("true"));
	KX_CHECK_EQ(V(CompareOp::Lt, S("a"), S("b")), std::string("true"));
	KX_CHECK_EQ(V(CompareOp::Lt, S("Z"), S("a")), std::string("true"));
	KX_CHECK_EQ(V(CompareOp::Lt, S("\xE3\x81\x82"), S("\xE3\x81\x84")), std::string("true"));
	KX_CHECK_EQ(V(CompareOp::Lt, S("z"), S("\xE3\x81\x82")), std::string("true"));
	KX_CHECK_EQ(V(CompareOp::Le, S("abc"), S("abc")), std::string("true"));
	KX_CHECK_EQ(V(CompareOp::Ne, S("abc"), S("abc")), std::string("false"));
	KX_CHECK_EQ(V(CompareOp::Eq, S("a", Type::AnyUri), S("a")), std::string("true"));
	KX_CHECK_EQ(V(CompareOp::Eq, U("a"), S("a")), std::string("true"));
	KX_CHECK_EQ(V(CompareOp::Eq, U("10"), I("10")), std::string("XPTY0004"));	 // untypedAtomic is a string here
	KX_CHECK_EQ(V(CompareOp::Lt, B(false), B(true)), std::string("true"));
	KX_CHECK_EQ(V(CompareOp::Eq, Atomic::FromQName({"p", "u", "l"}), Atomic::FromQName({"q", "u", "l"})), std::string("true"));
	KX_CHECK_EQ(V(CompareOp::Eq, Atomic::FromQName({"p", "u", "l"}), Atomic::FromQName({"p", "v", "l"})), std::string("false"));
	KX_CHECK_EQ(V(CompareOp::Lt, Atomic::FromQName({"", "", "a"}), Atomic::FromQName({"", "", "b"})), std::string("XPTY0004"));
	KX_CHECK_EQ(V(CompareOp::Eq, I("1"), S("1")), std::string("XPTY0004"));
	KX_CHECK_EQ(V(CompareOp::Eq, B(true), I("1")), std::string("XPTY0004"));
}

KX_TEST(general_compare_pairs)
{
	KX_CHECK_EQ(G(CompareOp::Eq, U("1"), I("1")), std::string("true"));	// as double
	KX_CHECK_EQ(G(CompareOp::Eq, U(" 1 "), I("1")), std::string("true"));
	KX_CHECK_EQ(G(CompareOp::Eq, U("1.0"), U("1")), std::string("false"));  // both untyped: as strings
	KX_CHECK_EQ(G(CompareOp::Eq, U("true"), B(true)), std::string("true"));  // cast to the other's type
	KX_CHECK_EQ(G(CompareOp::Eq, U("x"), I("1")), std::string("FORG0001"));
	KX_CHECK_EQ(G(CompareOp::Lt, U("2"), D(10)), std::string("true"));
	KX_CHECK_EQ(G(CompareOp::Lt, S("2"), U("10")), std::string("false"));  // as strings
	KX_CHECK_EQ(G(CompareOp::Eq, U("a"), S("a", Type::Token)), std::string("true"));  // the primitive type: string
	KX_CHECK_EQ(G(CompareOp::Eq, I("2"), Dec("2.0")), std::string("true"));
}
