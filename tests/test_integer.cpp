#include "Test.h"

#include "core/Integer.h"

#include <cstdint>
#include <limits>
#include <string>

namespace
{

kx::Integer P(const std::string& lexical)
{
	kx::Integer v;
	KX_CHECK(kx::Integer::Parse(lexical, v));
	return v;
}

std::string S(const kx::Integer& v)
{
	return v.ToString();
}

bool Parses(const std::string& lexical)
{
	kx::Integer v;
	return kx::Integer::Parse(lexical, v);
}

std::string Hundred()
{
	std::string s;
	for (int i = 0; i < 10; ++i)
		s += "1234567890";
	return s;
}

constexpr int64_t kMax = std::numeric_limits<int64_t>::max();
constexpr int64_t kMin = std::numeric_limits<int64_t>::min();

}	// namespace

KX_TEST(integer_parse_and_format)
{
	KX_CHECK_EQ(S(P("0")), std::string("0"));
	KX_CHECK_EQ(S(P("-0")), std::string("0"));
	KX_CHECK_EQ(S(P("+12")), std::string("12"));
	KX_CHECK_EQ(S(P("007")), std::string("7"));
	KX_CHECK_EQ(S(P("-9223372036854775808")), std::string("-9223372036854775808"));
	KX_CHECK_EQ(S(P(Hundred())), Hundred());
	KX_CHECK_EQ(S(P("-" + Hundred())), "-" + Hundred());
	KX_CHECK_EQ(S(P("000000000000000000000000000000000000000042")), std::string("42"));
	KX_CHECK(!Parses(""));
	KX_CHECK(!Parses("+"));
	KX_CHECK(!Parses("-"));
	KX_CHECK(!Parses("--1"));
	KX_CHECK(!Parses("1.0"));
	KX_CHECK(!Parses(" 1"));
	KX_CHECK(!Parses("1 "));
	KX_CHECK(!Parses("1e3"));
	KX_CHECK(!Parses("0x10"));
	KX_CHECK(!Parses("\xEF\xBC\x91\xEF\xBC\x92\xEF\xBC\x93"));	 // full-width 123
	KX_CHECK(P("9223372036854775807").FitsInt64());
	KX_CHECK(!P("9223372036854775808").FitsInt64());
	KX_CHECK_EQ(P("-9223372036854775808").ToInt64(), kMin);
}

KX_TEST(integer_int64_boundaries)
{
	const kx::Integer max(kMax);
	const kx::Integer min(kMin);
	KX_CHECK_EQ(S(max + 1), std::string("9223372036854775808"));
	KX_CHECK_EQ(S(min - 1), std::string("-9223372036854775809"));
	KX_CHECK_EQ(S(-min), std::string("9223372036854775808"));
	KX_CHECK_EQ(S(min * -1), std::string("9223372036854775808"));
	KX_CHECK_EQ(S(max * max), std::string("85070591730234615847396907784232501249"));
	kx::Integer q;
	kx::Integer r;
	KX_CHECK(kx::Integer::DivMod(min, -1, q, r));
	KX_CHECK_EQ(S(q), std::string("9223372036854775808"));
	KX_CHECK_EQ(S(r), std::string("0"));
	KX_CHECK_EQ(S(kx::Integer(4294967296) * kx::Integer(4294967296)), std::string("18446744073709551616"));
	// Back in range after going beyond it: the small form again.
	const kx::Integer back = (max + 1) - 1;
	KX_CHECK(back.FitsInt64());
	KX_CHECK_EQ(back.ToInt64(), kMax);
	KX_CHECK(back == max);
	const kx::Integer negativeBack = -(-(min));
	KX_CHECK(negativeBack.FitsInt64());
	KX_CHECK_EQ(negativeBack.ToInt64(), kMin);
}

KX_TEST(integer_big_arithmetic)
{
	const kx::Integer p50 = kx::Integer::Pow10(50);
	KX_CHECK_EQ(S(p50), "1" + std::string(50, '0'));
	KX_CHECK_EQ(S((p50 + 1) * (p50 - 1)), std::string(100, '9'));
	const kx::Integer p100 = kx::Integer::Pow10(100);
	kx::Integer q;
	kx::Integer r;
	KX_CHECK(kx::Integer::DivMod(p100, 7, q, r));
	KX_CHECK(q * 7 + r == p100);
	KX_CHECK(r.Sign() >= 0 && r < 7);
	KX_CHECK(kx::Integer::DivMod(-7, 2, q, r));
	KX_CHECK(q == -3 && r == -1);
	KX_CHECK(kx::Integer::DivMod(7, -2, q, r));
	KX_CHECK(q == -3 && r == 1);
	KX_CHECK(kx::Integer::DivMod(-7, -2, q, r));
	KX_CHECK(q == 3 && r == -1);
	KX_CHECK(kx::Integer::DivMod(7, 2, q, r));
	KX_CHECK(q == 3 && r == 1);
	KX_CHECK(!kx::Integer::DivMod(1, 0, q, r));
	KX_CHECK(!kx::Integer::DivMod(p100, 0, q, r));
	KX_CHECK(kx::Integer::DivMod(-p100, p50, q, r));
	KX_CHECK(q == -p50 && r == 0);
	KX_CHECK_EQ(S(kx::Integer(12).MultiplyPow10(30)), "12" + std::string(30, '0'));
	KX_CHECK_EQ(S(kx::Integer(-5).MultiplyPow10(0)), std::string("-5"));
	KX_CHECK_EQ(S(P(Hundred()) - P(Hundred())), std::string("0"));
	KX_CHECK(P(Hundred()) - P(Hundred()) == 0);
}

KX_TEST(integer_division_cross_check)
{
	uint64_t seed = 0x9E3779B97F4A7C15ull;
	const auto next = [&]() {
		seed ^= seed << 13;
		seed ^= seed >> 7;
		seed ^= seed << 17;
		return seed;
	};
	const auto random = [&](uint64_t digits) {
		std::string s(1, static_cast<char>('1' + next() % 9));
		for (uint64_t i = 1; i < digits; ++i)
			s += static_cast<char>('0' + next() % 10);
		if (next() % 2 == 0)
			s = "-" + s;
		return P(s);
	};
	for (int i = 0; i < 200; ++i)
	{
		const kx::Integer a = random(1 + next() % 120);
		const kx::Integer b = random(1 + next() % 60);
		kx::Integer q;
		kx::Integer r;
		KX_CHECK(kx::Integer::DivMod(a, b, q, r));
		KX_CHECK(q * b + r == a);
		const kx::Integer absR = r.Sign() < 0 ? -r : r;
		const kx::Integer absB = b.Sign() < 0 ? -b : b;
		KX_CHECK(absR < absB);
		KX_CHECK(r.Sign() == 0 || r.Sign() == a.Sign());
	}
}

KX_TEST(integer_compare_and_double)
{
	KX_CHECK(Compare(P("-10"), P("9")) < 0);
	KX_CHECK(P("123456789012345678901234567890") > P("123456789012345678901234567889"));
	KX_CHECK(P("-123456789012345678901234567890") < P("-123456789012345678901234567889"));
	KX_CHECK(P("-" + Hundred()) < kx::Integer(kMin));
	KX_CHECK(P(Hundred()) > kx::Integer(kMax));
	KX_CHECK(P(Hundred()) != P(Hundred() + "0"));
	KX_CHECK_EQ(P("9223372036854775808").ToDouble(), 9223372036854775808.0);
	KX_CHECK_EQ(P("9007199254740993").ToDouble(), 9007199254740992.0);	// a tie rounds to even
	KX_CHECK(P("1" + std::string(400, '0')).ToDouble() == std::numeric_limits<double>::infinity());
	KX_CHECK(P("-1" + std::string(400, '0')).ToDouble() == -std::numeric_limits<double>::infinity());
	KX_CHECK_EQ(S(kx::Integer::FromDouble(-2.9)), std::string("-2"));
	KX_CHECK_EQ(S(kx::Integer::FromDouble(0.5)), std::string("0"));
	KX_CHECK_EQ(S(kx::Integer::FromDouble(9007199254740993.0)), std::string("9007199254740992"));
	KX_CHECK_EQ(S(kx::Integer::FromDouble(-9223372036854775808.0)), std::string("-9223372036854775808"));
	KX_CHECK_EQ(S(kx::Integer::FromDouble(1e300)),
				std::string("1000000000000000052504760255204420248704468581108159154915854115511802457988908195786371375080447"
							"8640437044438328838781769425232353604305756447921847867069828483872009265758037378302337947880900"
							"59368953234970799945081119038967640880074652742780142494579258788820056842838115669472196386865459"
							"400540160"));
	KX_CHECK_EQ(P("0").DecimalDigits(), size_t(1));
	KX_CHECK_EQ(P("-12345").DecimalDigits(), size_t(5));
	KX_CHECK_EQ(kx::Integer(kMin).DecimalDigits(), size_t(19));
	KX_CHECK_EQ(kx::Integer::Pow10(100).DecimalDigits(), size_t(101));
}
