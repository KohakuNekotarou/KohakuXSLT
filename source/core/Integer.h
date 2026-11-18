// Arbitrary-precision integers (xs:integer's value space): an int64 while the value fits, sign and
// magnitude beyond. Values that fit an int64 are always held in that small form.
#pragma once

#include <cstddef>
#include <cstdint>
#include <string>
#include <string_view>
#include <vector>

namespace kx
{

class Integer
{
public:
	Integer() = default;
	Integer(int64_t value) : small_(value) {}  // implicit: a literal is an Integer

	// [+-]?[0-9]+ (XSD's lexical form, no white space). False for anything else.
	static bool Parse(std::string_view lexical, Integer& out);

	// The value of a finite double, truncated toward zero, exactly as its binary value is.
	static Integer FromDouble(double value);

	// 10 to the power n (n >= 0).
	static Integer Pow10(int n);

	// The canonical form: -?[1-9][0-9]* or 0.
	std::string ToString() const;

	int Sign() const;
	bool FitsInt64() const { return mag_.empty(); }
	int64_t ToInt64() const { return small_; }	// only when FitsInt64()

	// The nearest double (a tie goes to even; beyond the range, an infinity).
	double ToDouble() const;

	// The number of decimal digits of the absolute value (0 has one).
	size_t DecimalDigits() const;

	// This times 10 to the power n (n >= 0).
	Integer MultiplyPow10(int n) const;

	// Division truncated toward zero; the remainder has the dividend's sign. False when b is zero.
	static bool DivMod(const Integer& a, const Integer& b, Integer& quotient, Integer& remainder);

	friend Integer operator+(const Integer& a, const Integer& b);
	friend Integer operator-(const Integer& a, const Integer& b);
	friend Integer operator*(const Integer& a, const Integer& b);
	friend Integer operator-(const Integer& a);

	// -1, 0 or 1.
	friend int Compare(const Integer& a, const Integer& b);
	friend bool operator==(const Integer& a, const Integer& b) { return Compare(a, b) == 0; }
	friend bool operator!=(const Integer& a, const Integer& b) { return Compare(a, b) != 0; }
	friend bool operator<(const Integer& a, const Integer& b) { return Compare(a, b) < 0; }
	friend bool operator<=(const Integer& a, const Integer& b) { return Compare(a, b) <= 0; }
	friend bool operator>(const Integer& a, const Integer& b) { return Compare(a, b) > 0; }
	friend bool operator>=(const Integer& a, const Integer& b) { return Compare(a, b) >= 0; }

private:
	using Limbs = std::vector<uint32_t>;  // base 2^32, least significant first, no high zero limbs

	int64_t small_ = 0;		 // the value, when mag_ is empty
	bool negative_ = false;	 // the sign, when mag_ is not empty
	Limbs mag_;				 // the magnitude, when the value does not fit an int64

	// Any value as a sign and a magnitude.
	void ToMagnitude(bool& negative, Limbs& magnitude) const;

	// The Integer of a sign and a magnitude, in the small form when it fits.
	static Integer FromMagnitude(bool negative, Limbs magnitude);
};

}	// namespace kx
