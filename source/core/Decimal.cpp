#include "core/Decimal.h"

#include <algorithm>
#include <charconv>
#include <cmath>
#include <limits>
#include <utility>

namespace kx
{

namespace
{

Integer Abs(const Integer& v)
{
	return v.Sign() < 0 ? -v : v;
}

// mantissa and scale of a and b, brought to the same scale.
void Align(const Decimal& a, const Decimal& b, Integer& am, Integer& bm, int32_t& scale)
{
	scale = std::max(a.Scale(), b.Scale());
	am = a.Mantissa().MultiplyPow10(scale - a.Scale());
	bm = b.Mantissa().MultiplyPow10(scale - b.Scale());
}

// The result of parsing the digits of a floating-point string the way from_chars reports overflow and underflow.
template <typename Number>
Number FromDecimalString(const std::string& s, bool negative, bool tiny)
{
	Number v = 0;
	const std::from_chars_result r = std::from_chars(s.data(), s.data() + s.size(), v);
	if (r.ec == std::errc::result_out_of_range)
	{
		if (tiny)
			return negative ? -Number(0) : Number(0);
		return negative ? -std::numeric_limits<Number>::infinity() : std::numeric_limits<Number>::infinity();
	}
	return v;
}

}	// namespace

Decimal Decimal::Make(Integer mantissa, int64_t scale)
{
	if (mantissa.Sign() == 0)
		return Decimal();
	if (scale < 0)
	{
		mantissa = mantissa.MultiplyPow10(static_cast<int>(-scale));
		scale = 0;
	}
	// Strip trailing zeros of the fraction.
	const Integer ten(10);
	while (scale > 0)
	{
		Integer q;
		Integer r;
		Integer::DivMod(mantissa, ten, q, r);
		if (r.Sign() != 0)
			break;
		mantissa = std::move(q);
		--scale;
	}
	Decimal d;
	d.mantissa_ = std::move(mantissa);
	d.scale_ = static_cast<int32_t>(scale);
	return d;
}

bool Decimal::Parse(std::string_view lexical, Decimal& out)
{
	size_t p = 0;
	std::string digits;
	if (p < lexical.size() && (lexical[p] == '+' || lexical[p] == '-'))
	{
		if (lexical[p] == '-')
			digits = "-";
		++p;
	}
	size_t integerDigits = 0;
	while (p < lexical.size() && lexical[p] >= '0' && lexical[p] <= '9')
	{
		digits += lexical[p++];
		++integerDigits;
	}
	size_t fractionDigits = 0;
	if (p < lexical.size() && lexical[p] == '.')
	{
		++p;
		while (p < lexical.size() && lexical[p] >= '0' && lexical[p] <= '9')
		{
			digits += lexical[p++];
			++fractionDigits;
		}
	}
	if (p != lexical.size() || integerDigits + fractionDigits == 0)
		return false;
	Integer mantissa;
	if (!Integer::Parse(digits, mantissa))
		return false;
	out = Make(std::move(mantissa), static_cast<int64_t>(fractionDigits));
	return true;
}

bool Decimal::FromDouble(double value, Decimal& out)
{
	if (!std::isfinite(value))
		return false;
	if (value == std::trunc(value))
	{
		out = Decimal(Integer::FromDouble(value));
		return true;
	}
	int exponent = 0;
	const double fraction = std::frexp(std::fabs(value), &exponent);  // |value| = fraction * 2^exponent
	const int64_t mantissa = static_cast<int64_t>(std::ldexp(fraction, 53));
	// |value| = mantissa / 2^k = mantissa * 5^k / 10^k, with k > 0 as the value is not an integer.
	const int k = 53 - exponent;
	Integer m(mantissa);
	Integer five(5);
	Integer power(1);
	for (int bit = k; bit > 0; bit >>= 1)
	{
		if (bit & 1)
			power = power * five;
		five = five * five;
	}
	m = m * power;
	out = Make(value < 0 ? -m : m, k);
	return true;
}

std::string Decimal::ToString() const
{
	if (scale_ == 0)
		return mantissa_.ToString();
	const std::string digits = Abs(mantissa_).ToString();
	std::string s = mantissa_.Sign() < 0 ? "-" : "";
	const size_t scale = static_cast<size_t>(scale_);
	if (digits.size() <= scale)
		s += "0." + std::string(scale - digits.size(), '0') + digits;
	else
		s += digits.substr(0, digits.size() - scale) + "." + digits.substr(digits.size() - scale);
	return s;
}

Integer Decimal::ToInteger() const
{
	if (scale_ == 0)
		return mantissa_;
	Integer q;
	Integer r;
	Integer::DivMod(mantissa_, Integer::Pow10(scale_), q, r);
	return q;
}

double Decimal::ToDouble() const
{
	const bool tiny = static_cast<int64_t>(mantissa_.DecimalDigits()) <= scale_;
	return FromDecimalString<double>(ToString(), mantissa_.Sign() < 0, tiny);
}

float Decimal::ToFloat() const
{
	const bool tiny = static_cast<int64_t>(mantissa_.DecimalDigits()) <= scale_;
	return FromDecimalString<float>(ToString(), mantissa_.Sign() < 0, tiny);
}

Decimal operator+(const Decimal& a, const Decimal& b)
{
	Integer am;
	Integer bm;
	int32_t scale = 0;
	Align(a, b, am, bm, scale);
	return Decimal::Make(am + bm, scale);
}

Decimal operator-(const Decimal& a, const Decimal& b)
{
	return a + (-b);
}

Decimal operator-(const Decimal& a)
{
	Decimal d = a;
	d.mantissa_ = -a.mantissa_;
	return d;
}

Decimal operator*(const Decimal& a, const Decimal& b)
{
	return Decimal::Make(a.mantissa_ * b.mantissa_, static_cast<int64_t>(a.scale_) + b.scale_);
}

bool Decimal::Divide(const Decimal& a, const Decimal& b, Decimal& out)
{
	if (b.Sign() == 0)
		return false;
	if (a.Sign() == 0)
	{
		out = Decimal();
		return true;
	}
	// a / b = (ma / mb) * 10^(sb - sa); ma * 10^k / mb carries at least kDecimalDivisionDigits + 1 digits.
	const int64_t k = std::max<int64_t>(0, kDecimalDivisionDigits + 1 - static_cast<int64_t>(a.mantissa_.DecimalDigits()) +
												static_cast<int64_t>(b.mantissa_.DecimalDigits()));
	Integer q;
	Integer r;
	Integer::DivMod(a.mantissa_.MultiplyPow10(static_cast<int>(k)), b.mantissa_, q, r);
	int64_t scale = k + a.scale_ - b.scale_;
	if (r.Sign() != 0)
	{
		// Not exact: keep kDecimalDivisionDigits significant digits, truncated.
		const int64_t extra = static_cast<int64_t>(q.DecimalDigits()) - kDecimalDivisionDigits;
		if (extra > 0)
		{
			Integer shorter;
			Integer dropped;
			Integer::DivMod(q, Integer::Pow10(static_cast<int>(extra)), shorter, dropped);
			q = std::move(shorter);
			scale -= extra;
		}
	}
	out = Make(std::move(q), scale);
	return true;
}

bool Decimal::IntegerDivide(const Decimal& a, const Decimal& b, Integer& out)
{
	if (b.Sign() == 0)
		return false;
	Integer am;
	Integer bm;
	int32_t scale = 0;
	Align(a, b, am, bm, scale);
	Integer r;
	Integer::DivMod(am, bm, out, r);
	return true;
}

bool Decimal::Mod(const Decimal& a, const Decimal& b, Decimal& out)
{
	if (b.Sign() == 0)
		return false;
	Integer am;
	Integer bm;
	int32_t scale = 0;
	Align(a, b, am, bm, scale);
	Integer q;
	Integer r;
	Integer::DivMod(am, bm, q, r);
	out = Make(std::move(r), scale);
	return true;
}

Decimal Decimal::RoundTo(int64_t precision, bool halfEven) const
{
	if (precision >= scale_ || mantissa_.Sign() == 0)
		return *this;
	// Whole digits of the value: a multiple of 10^-precision with -precision beyond them is 0, nearer than any other.
	const int64_t wholeDigits = static_cast<int64_t>(mantissa_.DecimalDigits()) - scale_;
	if (precision < -wholeDigits)  // (not -precision: it overflows for the smallest int64)
		return Decimal();
	const int64_t drop = scale_ - precision;  // digits to drop, >= 1
	const Integer unit = Integer::Pow10(static_cast<int>(drop));
	Integer q;
	Integer r;
	Integer::DivMod(mantissa_, unit, q, r);	 // truncated toward zero
	if (r.Sign() != 0)
	{
		const int c = Compare(Abs(r) * 2, unit);  // the dropped part against a half
		const bool negative = mantissa_.Sign() < 0;
		bool away = c > 0;	// away from zero
		if (c == 0)
		{
			if (halfEven)
			{
				Integer q2;
				Integer r2;
				Integer::DivMod(q, Integer(2), q2, r2);
				away = r2.Sign() != 0;	// q is odd: move to the even neighbour
			}
			else
			{
				away = !negative;  // toward positive infinity
			}
		}
		if (away)
			q = negative ? q - 1 : q + 1;
	}
	return Make(std::move(q), precision);
}

Decimal Decimal::Round(int64_t precision) const
{
	return RoundTo(precision, false);
}

Decimal Decimal::RoundHalfEven(int64_t precision) const
{
	return RoundTo(precision, true);
}

Decimal Decimal::Floor() const
{
	if (scale_ == 0)
		return *this;
	Integer q;
	Integer r;
	Integer::DivMod(mantissa_, Integer::Pow10(scale_), q, r);
	return Decimal(r.Sign() < 0 ? q - 1 : q);
}

Decimal Decimal::Ceiling() const
{
	if (scale_ == 0)
		return *this;
	Integer q;
	Integer r;
	Integer::DivMod(mantissa_, Integer::Pow10(scale_), q, r);
	return Decimal(r.Sign() > 0 ? q + 1 : q);
}

int Compare(const Decimal& a, const Decimal& b)
{
	const int as = a.Sign();
	const int bs = b.Sign();
	if (as != bs)
		return as < bs ? -1 : 1;
	if (a.scale_ == b.scale_)
		return Compare(a.mantissa_, b.mantissa_);
	Integer am;
	Integer bm;
	int32_t scale = 0;
	Align(a, b, am, bm, scale);
	return Compare(am, bm);
}

}	// namespace kx
