#include "Test.h"

#include "core/Double.h"

#include <cmath>
#include <limits>
#include <string>

namespace
{

const double kInf = std::numeric_limits<double>::infinity();

// "ok <value>" or "no".
std::string D(const std::string& lexical)
{
	double v = 0;
	if (!kx::ParseDouble(lexical, v))
		return "no";
	return "ok " + kx::FormatDouble(v);
}

std::string F(const std::string& lexical)
{
	float v = 0;
	if (!kx::ParseFloat(lexical, v))
		return "no";
	return "ok " + kx::FormatFloat(v);
}

}	// namespace

KX_TEST(double_canonical_form)
{
	using kx::FormatDouble;
	KX_CHECK_EQ(FormatDouble(1e6), std::string("1.0E6"));
	KX_CHECK_EQ(FormatDouble(-1e6), std::string("-1.0E6"));
	KX_CHECK_EQ(FormatDouble(999999), std::string("999999"));
	KX_CHECK_EQ(FormatDouble(123456.7), std::string("123456.7"));
	KX_CHECK_EQ(FormatDouble(1234567.0), std::string("1.234567E6"));
	KX_CHECK_EQ(FormatDouble(0.000001), std::string("0.000001"));  // the shortest digits decide (qt3 OrderByClause)
	KX_CHECK_EQ(FormatDouble(-0.000001), std::string("-0.000001"));
	KX_CHECK_EQ(FormatDouble(1e-7), std::string("1.0E-7"));
	KX_CHECK_EQ(FormatDouble(0.0000009999), std::string("9.999E-7"));
	KX_CHECK_EQ(FormatDouble(0.1), std::string("0.1"));
	KX_CHECK_EQ(FormatDouble(1.0 / 3), std::string("0.3333333333333333"));
	KX_CHECK_EQ(FormatDouble(100), std::string("100"));
	KX_CHECK_EQ(FormatDouble(-1.5), std::string("-1.5"));
	KX_CHECK_EQ(FormatDouble(-0.0), std::string("-0"));
	KX_CHECK_EQ(FormatDouble(0.0), std::string("0"));
	KX_CHECK_EQ(FormatDouble(kInf), std::string("INF"));
	KX_CHECK_EQ(FormatDouble(-kInf), std::string("-INF"));
	KX_CHECK_EQ(FormatDouble(std::numeric_limits<double>::quiet_NaN()), std::string("NaN"));
	KX_CHECK_EQ(FormatDouble(1.5e300), std::string("1.5E300"));
	KX_CHECK_EQ(FormatDouble(12345678901.0), std::string("1.2345678901E10"));
	KX_CHECK_EQ(FormatDouble(2e-6), std::string("0.000002"));
	KX_CHECK_EQ(FormatDouble(5e-324), std::string("5.0E-324"));
	KX_CHECK_EQ(FormatDouble(999999.9999999999), std::string("999999.9999999999"));
	KX_CHECK_EQ(FormatDouble(0.00012345), std::string("0.00012345"));
}

KX_TEST(float_canonical_form)
{
	using kx::FormatFloat;
	KX_CHECK_EQ(FormatFloat(0.1f), std::string("0.1"));
	KX_CHECK_EQ(FormatFloat(1e6f), std::string("1.0E6"));
	KX_CHECK_EQ(FormatFloat(16777216.0f), std::string("1.6777216E7"));
	KX_CHECK_EQ(FormatFloat(3.4028235e38f), std::string("3.4028235E38"));
	KX_CHECK_EQ(FormatFloat(1.0f / 3), std::string("0.33333334"));
	KX_CHECK_EQ(FormatFloat(0.000001f), std::string("0.000001"));
	KX_CHECK_EQ(FormatFloat(-0.0f), std::string("-0"));
	KX_CHECK_EQ(FormatFloat(std::numeric_limits<float>::infinity()), std::string("INF"));
}

KX_TEST(double_parse)
{
	KX_CHECK_EQ(D("INF"), std::string("ok INF"));
	KX_CHECK_EQ(D("+INF"), std::string("ok INF"));	// XSD 1.1
	KX_CHECK_EQ(D("-INF"), std::string("ok -INF"));
	KX_CHECK_EQ(D("NaN"), std::string("ok NaN"));
	KX_CHECK_EQ(D("1e3"), std::string("ok 1000"));
	KX_CHECK_EQ(D("1E+3"), std::string("ok 1000"));
	KX_CHECK_EQ(D("1."), std::string("ok 1"));
	KX_CHECK_EQ(D(".5"), std::string("ok 0.5"));
	KX_CHECK_EQ(D("+1.5"), std::string("ok 1.5"));
	KX_CHECK_EQ(D("0001.5e-0001"), std::string("ok 0.15"));
	KX_CHECK_EQ(D("-0"), std::string("ok -0"));
	KX_CHECK_EQ(D("1e400"), std::string("ok INF"));
	KX_CHECK_EQ(D("-1e400"), std::string("ok -INF"));
	KX_CHECK_EQ(D("1e-400"), std::string("ok 0"));
	KX_CHECK_EQ(D("-1e-400"), std::string("ok -0"));
	for (const char* bad : {"inf", "Infinity", "+NaN", "-NaN", "nan", "1e", "1e+", "e3", "", "+", "-", ".", "1.2.3", "0x10", " 1", "1 ",
							"\xEF\xBC\x91", "--1", "1d", "NaN1", "INF0", "1,5"})
		KX_CHECK_EQ(D(bad), std::string("no"));
}

KX_TEST(float_parse)
{
	KX_CHECK_EQ(F("3.4028235E38"), std::string("ok 3.4028235E38"));
	KX_CHECK_EQ(F("1e39"), std::string("ok INF"));
	KX_CHECK_EQ(F("-1e39"), std::string("ok -INF"));
	KX_CHECK_EQ(F("1e-50"), std::string("ok 0"));
	KX_CHECK_EQ(F("0.1"), std::string("ok 0.1"));
	KX_CHECK_EQ(F("+INF"), std::string("ok INF"));
	KX_CHECK_EQ(F("1e"), std::string("no"));
}
