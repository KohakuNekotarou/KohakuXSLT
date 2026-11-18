#include "Test.h"

#include "core/Decimal.h"

#include <cmath>
#include <limits>
#include <string>

namespace
{

kx::Decimal P(const std::string& lexical)
{
	kx::Decimal v;
	KX_CHECK(kx::Decimal::Parse(lexical, v));
	return v;
}

std::string S(const kx::Decimal& v)
{
	return v.ToString();
}

bool Parses(const std::string& lexical)
{
	kx::Decimal v;
	return kx::Decimal::Parse(lexical, v);
}

std::string Div(const std::string& a, const std::string& b)
{
	kx::Decimal q;
	if (!kx::Decimal::Divide(P(a), P(b), q))
		return "zero";
	return q.ToString();
}

}	// namespace

KX_TEST(decimal_parse_and_format)
{
	KX_CHECK_EQ(S(P("1.")), std::string("1"));
	KX_CHECK_EQ(S(P(".5")), std::string("0.5"));
	KX_CHECK_EQ(S(P("+1.50")), std::string("1.5"));
	KX_CHECK_EQ(S(P("-0.0")), std::string("0"));
	KX_CHECK_EQ(S(P("00.100")), std::string("0.1"));
	KX_CHECK_EQ(S(P("-12.340")), std::string("-12.34"));
	KX_CHECK_EQ(S(P("-.001")), std::string("-0.001"));
	KX_CHECK_EQ(S(P("12345678901234567890.123")), std::string("12345678901234567890.123"));
	const std::string fifty = "0.12345678901234567890123456789012345678901234567891";
	KX_CHECK_EQ(S(P(fifty)), fifty);
	KX_CHECK_EQ(S(P(fifty + "000")), fifty);	// trailing zeros are not part of the canonical form
	KX_CHECK_EQ(P("1.50").Scale(), 1);
	KX_CHECK_EQ(P("1.50").Mantissa().ToString(), std::string("15"));
	KX_CHECK_EQ(P("100").Scale(), 0);
	KX_CHECK(P("2.000").IsInteger());
	KX_CHECK(!P("2.001").IsInteger());
	KX_CHECK(!Parses(""));
	KX_CHECK(!Parses("."));
	KX_CHECK(!Parses("+"));
	KX_CHECK(!Parses("-."));
	KX_CHECK(!Parses("1e3"));
	KX_CHECK(!Parses("1.2.3"));
	KX_CHECK(!Parses("INF"));
	KX_CHECK(!Parses(" 1"));
	KX_CHECK(!Parses("1,5"));
	KX_CHECK(!Parses("\xEF\xBC\x91"));	// full-width 1
}

KX_TEST(decimal_exact_arithmetic)
{
	KX_CHECK_EQ(S(P("0.1") + P("0.2")), std::string("0.3"));
	KX_CHECK_EQ(S(P("1.1") * P("1.1")), std::string("1.21"));
	KX_CHECK_EQ(S(P("0.000000000000000000000000000001") + P("1")), std::string("1.000000000000000000000000000001"));
	KX_CHECK_EQ(S(P("1.50") - P("0.5")), std::string("1"));
	KX_CHECK_EQ((P("1.50") - P("0.5")).Scale(), 0);
	KX_CHECK_EQ(S(P("-0.1") - P("0.2")), std::string("-0.3"));
	KX_CHECK_EQ(S(-P("2.5")), std::string("-2.5"));
	KX_CHECK_EQ(S(P("123456789012345678901234567890.5") * P("2")), std::string("246913578024691357802469135781"));
	KX_CHECK(Compare(P("0.10"), P("0.1")) == 0);
	KX_CHECK(P("-1.5") < P("-1.4"));
	KX_CHECK(P("0.0000000000000000000000000000000001") > P("0"));
	KX_CHECK(P("10") > P("9.99999999999999999999999"));
}

KX_TEST(decimal_division)
{
	KX_CHECK_EQ(Div("1", "3"), "0." + std::string(40, '3'));
	KX_CHECK_EQ(Div("-2", "3"), "-0." + std::string(40, '6'));	// truncated, not rounded
	KX_CHECK_EQ(Div("1", "8"), std::string("0.125"));
	KX_CHECK_EQ(Div("10", "4"), std::string("2.5"));
	KX_CHECK_EQ(Div("0", "7"), std::string("0"));
	KX_CHECK_EQ(Div("1", "0"), std::string("zero"));
	KX_CHECK_EQ(Div("1", "0.000"), std::string("zero"));
	KX_CHECK_EQ(Div("1", "7").size(), size_t(42));  // "0." and 40 significant digits
	KX_CHECK_EQ(Div("1.5", "0.03"), std::string("50"));
	// The two QT3 cases that need more than 18 digits (op-numeric-divideintg2args-2 and -4).
	kx::Decimal q;
	KX_CHECK(kx::Decimal::Divide(P("830993497117024304"), P("-999999999999999999"), q));
	KX_CHECK_EQ(S(q.RoundHalfEven(18)), std::string("-0.830993497117024305"));
	KX_CHECK(kx::Decimal::Divide(P("-999999999999999999"), P("830993497117024304"), q));
	KX_CHECK_EQ(S(q.RoundHalfEven(18)), std::string("-1.203378851301859738"));
}

KX_TEST(decimal_mod_and_idiv)
{
	kx::Decimal r;
	KX_CHECK(kx::Decimal::Mod(P("10.5"), P("3"), r));
	KX_CHECK_EQ(S(r), std::string("1.5"));
	KX_CHECK(kx::Decimal::Mod(P("-10.5"), P("3"), r));
	KX_CHECK_EQ(S(r), std::string("-1.5"));
	KX_CHECK(kx::Decimal::Mod(P("10.5"), P("-3"), r));
	KX_CHECK_EQ(S(r), std::string("1.5"));
	KX_CHECK(!kx::Decimal::Mod(P("1"), P("0"), r));
	kx::Integer q;
	KX_CHECK(kx::Decimal::IntegerDivide(P("-10.5"), P("3"), q));
	KX_CHECK_EQ(q.ToString(), std::string("-3"));
	KX_CHECK(kx::Decimal::IntegerDivide(P("10.5"), P("0.5"), q));
	KX_CHECK_EQ(q.ToString(), std::string("21"));
	KX_CHECK(!kx::Decimal::IntegerDivide(P("1"), P("0.0"), q));
}

KX_TEST(decimal_rounding)
{
	KX_CHECK_EQ(S(P("2.5").Round(0)), std::string("3"));
	KX_CHECK_EQ(S(P("-2.5").Round(0)), std::string("-2"));	// a tie goes toward positive infinity
	KX_CHECK_EQ(S(P("-2.51").Round(0)), std::string("-3"));
	KX_CHECK_EQ(S(P("2.4999").Round(0)), std::string("2"));
	KX_CHECK_EQ(S(P("2.5").RoundHalfEven(0)), std::string("2"));
	KX_CHECK_EQ(S(P("3.5").RoundHalfEven(0)), std::string("4"));
	KX_CHECK_EQ(S(P("-2.5").RoundHalfEven(0)), std::string("-2"));
	KX_CHECK_EQ(S(P("-3.5").RoundHalfEven(0)), std::string("-4"));
	KX_CHECK_EQ(S(P("1234.5").Round(-2)), std::string("1200"));
	KX_CHECK_EQ(S(P("1250").Round(-2)), std::string("1300"));
	KX_CHECK_EQ(S(P("1250").RoundHalfEven(-2)), std::string("1200"));
	KX_CHECK_EQ(S(P("600").Round(-3)), std::string("1000"));
	KX_CHECK_EQ(S(P("600").Round(-4)), std::string("0"));
	KX_CHECK_EQ(S(P("123.456").Round(-1000000)), std::string("0"));
	KX_CHECK_EQ(S(P("123.456").Round(std::numeric_limits<int64_t>::min())), std::string("0"));
	KX_CHECK_EQ(S(P("-123.456").RoundHalfEven(std::numeric_limits<int64_t>::min())), std::string("0"));
	KX_CHECK_EQ(S(P("123.456").Round(std::numeric_limits<int64_t>::max())), std::string("123.456"));
	KX_CHECK_EQ(S(P("0.004").Round(-1)), std::string("0"));
	KX_CHECK_EQ(S(P("0.125").RoundHalfEven(2)), std::string("0.12"));
	KX_CHECK_EQ(S(P("0.135").RoundHalfEven(2)), std::string("0.14"));
	KX_CHECK_EQ(S(P("1.23").Round(5)), std::string("1.23"));
	KX_CHECK_EQ(S(P("1.23").Round(1000000)), std::string("1.23"));
	KX_CHECK_EQ(S(P("-1.5").Floor()), std::string("-2"));
	KX_CHECK_EQ(S(P("-1.5").Ceiling()), std::string("-1"));
	KX_CHECK_EQ(S(P("1.5").Floor()), std::string("1"));
	KX_CHECK_EQ(S(P("1.5").Ceiling()), std::string("2"));
	KX_CHECK_EQ(S(P("-2").Floor()), std::string("-2"));
	KX_CHECK_EQ(S(P("-0.5").Ceiling()), std::string("0"));
	KX_CHECK_EQ(P("-7.9").ToInteger().ToString(), std::string("-7"));
}

KX_TEST(decimal_double_conversions)
{
	kx::Decimal d;
	KX_CHECK(kx::Decimal::FromDouble(0.1, d));
	KX_CHECK_EQ(S(d), std::string("0.1000000000000000055511151231257827021181583404541015625"));
	KX_CHECK(!kx::Decimal::FromDouble(std::numeric_limits<double>::quiet_NaN(), d));
	KX_CHECK(!kx::Decimal::FromDouble(std::numeric_limits<double>::infinity(), d));
	KX_CHECK(kx::Decimal::FromDouble(-0.0, d));
	KX_CHECK_EQ(S(d), std::string("0"));
	KX_CHECK(kx::Decimal::FromDouble(1e20, d));
	KX_CHECK_EQ(S(d), std::string("100000000000000000000"));
	KX_CHECK(kx::Decimal::FromDouble(-2.5, d));
	KX_CHECK_EQ(S(d), std::string("-2.5"));
	KX_CHECK(kx::Decimal::FromDouble(5e-324, d));
	// The smallest subnormal is 2^-1074 = 5^1074 / 10^1074: "0." and exactly 1074 fractional digits.
	KX_CHECK_EQ(S(d).size(), size_t(2 + 1074));
	KX_CHECK_EQ(S(d).substr(0, 2 + 323 + 10), "0." + std::string(323, '0') + "4940656458");
	KX_CHECK(d.ToDouble() == 5e-324);
	KX_CHECK(P("0.1").ToDouble() == 0.1);
	KX_CHECK(P("123.456").ToDouble() == 123.456);
	KX_CHECK(P("0." + std::string(399, '0') + "1").ToDouble() == 0.0);
	KX_CHECK(P("-0." + std::string(399, '0') + "1").ToDouble() == 0.0);
	KX_CHECK(std::signbit(P("-0." + std::string(399, '0') + "1").ToDouble()));
	KX_CHECK(P("1" + std::string(400, '0')).ToDouble() == std::numeric_limits<double>::infinity());
	KX_CHECK(P("0.1").ToFloat() == 0.1f);
	KX_CHECK(P("1" + std::string(50, '0')).ToFloat() == std::numeric_limits<float>::infinity());
}
