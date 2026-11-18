// Arbitrary-precision decimals (xs:decimal's value space): an Integer mantissa times 10 to the power
// -scale. Normalized: scale >= 0, and a mantissa with scale > 0 does not end in a zero digit.
#pragma once

#include "core/Integer.h"

#include <cstdint>
#include <string>
#include <string_view>

namespace kx
{

// Division and modulus keep this many significant digits, truncated (XPath leaves the precision to the
// implementation, at least 16 digits for XSD 1.1; a W3C test needs the 19th).
constexpr int kDecimalDivisionDigits = 40;

class Decimal
{
public:
	Decimal() = default;
	Decimal(const Integer& value) : mantissa_(value) {}	 // implicit: an integer is a decimal
	Decimal(int64_t value) : mantissa_(value) {}

	// [+-]?([0-9]+(\.[0-9]*)?|\.[0-9]+) (XSD 1.1, no white space). False for anything else.
	static bool Parse(std::string_view lexical, Decimal& out);

	// The double's exact binary value. False for NaN and the infinities.
	static bool FromDouble(double value, Decimal& out);

	// XPath's form: an integer value without a decimal point ("1"), any other with the fewest digits
	// ("-0.25"), never "-0".
	std::string ToString() const;

	const Integer& Mantissa() const { return mantissa_; }
	int32_t Scale() const { return scale_; }
	int Sign() const { return mantissa_.Sign(); }
	bool IsInteger() const { return scale_ == 0; }

	// Truncated toward zero.
	Integer ToInteger() const;

	// The nearest double / float (beyond the range an infinity, below it a signed zero).
	double ToDouble() const;
	float ToFloat() const;

	friend Decimal operator+(const Decimal& a, const Decimal& b);
	friend Decimal operator-(const Decimal& a, const Decimal& b);
	friend Decimal operator*(const Decimal& a, const Decimal& b);
	friend Decimal operator-(const Decimal& a);

	// a / b to kDecimalDivisionDigits significant digits, truncated (exact when it ends sooner). False when b is 0.
	static bool Divide(const Decimal& a, const Decimal& b, Decimal& out);

	// a / b truncated toward zero, exactly. False when b is 0.
	static bool IntegerDivide(const Decimal& a, const Decimal& b, Integer& out);

	// a - b * trunc(a / b), exactly (the sign of a). False when b is 0.
	static bool Mod(const Decimal& a, const Decimal& b, Decimal& out);

	// The nearest multiple of 10 to the power -precision; Round sends a tie toward positive infinity
	// (fn:round), RoundHalfEven to the even neighbour (fn:round-half-to-even).
	Decimal Round(int64_t precision) const;
	Decimal RoundHalfEven(int64_t precision) const;
	Decimal Floor() const;
	Decimal Ceiling() const;

	friend int Compare(const Decimal& a, const Decimal& b);
	friend bool operator==(const Decimal& a, const Decimal& b) { return Compare(a, b) == 0; }
	friend bool operator!=(const Decimal& a, const Decimal& b) { return Compare(a, b) != 0; }
	friend bool operator<(const Decimal& a, const Decimal& b) { return Compare(a, b) < 0; }
	friend bool operator<=(const Decimal& a, const Decimal& b) { return Compare(a, b) <= 0; }
	friend bool operator>(const Decimal& a, const Decimal& b) { return Compare(a, b) > 0; }
	friend bool operator>=(const Decimal& a, const Decimal& b) { return Compare(a, b) >= 0; }

private:
	Integer mantissa_;
	int32_t scale_ = 0;

	// mantissa * 10^-scale, normalized (a negative scale multiplies the mantissa out).
	static Decimal Make(Integer mantissa, int64_t scale);

	// Rounding to a multiple of 10^-precision; halfEven picks how a tie goes.
	Decimal RoundTo(int64_t precision, bool halfEven) const;
};

}	// namespace kx
