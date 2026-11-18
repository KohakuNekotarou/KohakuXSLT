#include "core/Integer.h"

#include <intrin.h>

#include <charconv>
#include <cmath>
#include <limits>
#include <utility>

namespace kx
{

namespace
{

using Limbs = std::vector<uint32_t>;

constexpr int64_t kMax = std::numeric_limits<int64_t>::max();
constexpr int64_t kMin = std::numeric_limits<int64_t>::min();
constexpr uint32_t kChunk = 1000000000;	 // 10^9: the decimal digits a limb-sized step carries
constexpr int kChunkDigits = 9;

void Trim(Limbs& m)
{
	while (!m.empty() && m.back() == 0)
		m.pop_back();
}

Limbs FromUint64(uint64_t v)
{
	Limbs m;
	while (v != 0)
	{
		m.push_back(static_cast<uint32_t>(v));
		v >>= 32;
	}
	return m;
}

int CompareMagnitudes(const Limbs& a, const Limbs& b)
{
	if (a.size() != b.size())
		return a.size() < b.size() ? -1 : 1;
	for (size_t i = a.size(); i-- > 0;)
	{
		if (a[i] != b[i])
			return a[i] < b[i] ? -1 : 1;
	}
	return 0;
}

Limbs AddMagnitudes(const Limbs& a, const Limbs& b)
{
	const Limbs& longer = a.size() >= b.size() ? a : b;
	const Limbs& shorter = a.size() >= b.size() ? b : a;
	Limbs sum(longer.size() + 1, 0);
	uint64_t carry = 0;
	for (size_t i = 0; i < longer.size(); ++i)
	{
		const uint64_t s = static_cast<uint64_t>(longer[i]) + (i < shorter.size() ? shorter[i] : 0) + carry;
		sum[i] = static_cast<uint32_t>(s);
		carry = s >> 32;
	}
	sum[longer.size()] = static_cast<uint32_t>(carry);
	Trim(sum);
	return sum;
}

// a - b, where a >= b.
Limbs SubtractMagnitudes(const Limbs& a, const Limbs& b)
{
	Limbs difference(a.size(), 0);
	int64_t borrow = 0;
	for (size_t i = 0; i < a.size(); ++i)
	{
		int64_t d = static_cast<int64_t>(a[i]) - borrow - (i < b.size() ? static_cast<int64_t>(b[i]) : 0);
		borrow = d < 0 ? 1 : 0;
		if (d < 0)
			d += int64_t(1) << 32;
		difference[i] = static_cast<uint32_t>(d);
	}
	Trim(difference);
	return difference;
}

Limbs MultiplyMagnitudes(const Limbs& a, const Limbs& b)
{
	if (a.empty() || b.empty())
		return Limbs();
	Limbs product(a.size() + b.size(), 0);
	for (size_t i = 0; i < a.size(); ++i)
	{
		uint64_t carry = 0;
		for (size_t j = 0; j < b.size(); ++j)
		{
			const uint64_t t = static_cast<uint64_t>(a[i]) * b[j] + product[i + j] + carry;
			product[i + j] = static_cast<uint32_t>(t);
			carry = t >> 32;
		}
		size_t k = i + b.size();
		while (carry != 0)
		{
			const uint64_t t = static_cast<uint64_t>(product[k]) + carry;
			product[k] = static_cast<uint32_t>(t);
			carry = t >> 32;
			++k;
		}
	}
	Trim(product);
	return product;
}

// m = m * factor + addend.
void MultiplyAdd(Limbs& m, uint32_t factor, uint32_t addend)
{
	uint64_t carry = addend;
	for (uint32_t& limb : m)
	{
		const uint64_t t = static_cast<uint64_t>(limb) * factor + carry;
		limb = static_cast<uint32_t>(t);
		carry = t >> 32;
	}
	if (carry != 0)
		m.push_back(static_cast<uint32_t>(carry));
}

// m = m / divisor; returns the remainder.
uint32_t DivideSmall(Limbs& m, uint32_t divisor)
{
	uint64_t remainder = 0;
	for (size_t i = m.size(); i-- > 0;)
	{
		const uint64_t current = (remainder << 32) | m[i];
		m[i] = static_cast<uint32_t>(current / divisor);
		remainder = current % divisor;
	}
	Trim(m);
	return static_cast<uint32_t>(remainder);
}

Limbs ShiftLeft(const Limbs& m, unsigned bits)
{
	if (m.empty())
		return m;
	const size_t whole = bits / 32;
	const unsigned part = bits % 32;
	Limbs shifted(m.size() + whole + 1, 0);
	for (size_t i = 0; i < m.size(); ++i)
	{
		const uint64_t v = static_cast<uint64_t>(m[i]) << part;
		shifted[i + whole] |= static_cast<uint32_t>(v);
		shifted[i + whole + 1] |= static_cast<uint32_t>(v >> 32);
	}
	Trim(shifted);
	return shifted;
}

unsigned LeadingZeros(uint32_t v)
{
	unsigned long index = 0;
	if (!_BitScanReverse(&index, v))
		return 32;
	return 31 - static_cast<unsigned>(index);
}

// quotient = u / v, remainder = u % v, magnitudes with u >= v and v of two limbs or more (Knuth's Algorithm D,
// as Hacker's Delight's divmnu writes it).
void DivideMagnitudes(const Limbs& u, const Limbs& v, Limbs& quotient, Limbs& remainder)
{
	const size_t n = v.size();
	const size_t m = u.size();
	const unsigned s = LeadingZeros(v.back());	// normalize: the divisor's top bit set
	Limbs vn(n);
	for (size_t i = n - 1; i > 0; --i)
		vn[i] = (v[i] << s) | (s == 0 ? 0 : static_cast<uint32_t>(static_cast<uint64_t>(v[i - 1]) >> (32 - s)));
	vn[0] = v[0] << s;
	Limbs un(m + 1);
	un[m] = s == 0 ? 0 : static_cast<uint32_t>(static_cast<uint64_t>(u[m - 1]) >> (32 - s));
	for (size_t i = m - 1; i > 0; --i)
		un[i] = (u[i] << s) | (s == 0 ? 0 : static_cast<uint32_t>(static_cast<uint64_t>(u[i - 1]) >> (32 - s)));
	un[0] = u[0] << s;

	constexpr uint64_t b = uint64_t(1) << 32;
	quotient.assign(m - n + 1, 0);
	for (size_t jj = m - n + 1; jj-- > 0;)
	{
		const size_t j = jj;
		const uint64_t numerator = (static_cast<uint64_t>(un[j + n]) << 32) | un[j + n - 1];
		uint64_t qhat = numerator / vn[n - 1];
		uint64_t rhat = numerator - qhat * vn[n - 1];
		while (qhat >= b || qhat * vn[n - 2] > ((rhat << 32) | un[j + n - 2]))
		{
			--qhat;
			rhat += vn[n - 1];
			if (rhat >= b)
				break;
		}
		// Multiply and subtract.
		int64_t k = 0;
		for (size_t i = 0; i < n; ++i)
		{
			const uint64_t p = qhat * vn[i];
			const int64_t t = static_cast<int64_t>(un[i + j]) - k - static_cast<int64_t>(p & 0xFFFFFFFFu);
			un[i + j] = static_cast<uint32_t>(t);
			k = static_cast<int64_t>(p >> 32) - (t >> 32);
		}
		const int64_t t = static_cast<int64_t>(un[j + n]) - k;
		un[j + n] = static_cast<uint32_t>(t);
		quotient[j] = static_cast<uint32_t>(qhat);
		if (t < 0)
		{
			// Subtracted once too often: add the divisor back.
			--quotient[j];
			uint64_t carry = 0;
			for (size_t i = 0; i < n; ++i)
			{
				const uint64_t sum = static_cast<uint64_t>(un[i + j]) + vn[i] + carry;
				un[i + j] = static_cast<uint32_t>(sum);
				carry = sum >> 32;
			}
			un[j + n] += static_cast<uint32_t>(carry);
		}
	}
	remainder.assign(n, 0);
	for (size_t i = 0; i < n; ++i)
		remainder[i] = (un[i] >> s) | (s == 0 ? 0 : static_cast<uint32_t>(static_cast<uint64_t>(un[i + 1]) << (32 - s)));
	Trim(quotient);
	Trim(remainder);
}

// The decimal digits of a magnitude.
std::string MagnitudeToString(Limbs m)
{
	if (m.empty())
		return "0";
	std::vector<uint32_t> chunks;  // base 10^9, least significant first
	while (!m.empty())
		chunks.push_back(DivideSmall(m, kChunk));
	std::string s = std::to_string(chunks.back());
	for (size_t i = chunks.size() - 1; i-- > 0;)
	{
		const std::string part = std::to_string(chunks[i]);
		s.append(kChunkDigits - part.size(), '0');
		s += part;
	}
	return s;
}

}	// namespace

void Integer::ToMagnitude(bool& negative, Limbs& magnitude) const
{
	if (!mag_.empty())
	{
		negative = negative_;
		magnitude = mag_;
		return;
	}
	negative = small_ < 0;
	// The magnitude of INT64_MIN does not fit an int64: go through uint64.
	const uint64_t absolute = negative ? static_cast<uint64_t>(-(small_ + 1)) + 1 : static_cast<uint64_t>(small_);
	magnitude = FromUint64(absolute);
}

Integer Integer::FromMagnitude(bool negative, Limbs magnitude)
{
	Trim(magnitude);
	if (magnitude.size() <= 2)
	{
		const uint64_t v = magnitude.empty() ? 0 : (magnitude.size() == 1 ? magnitude[0] : (static_cast<uint64_t>(magnitude[1]) << 32) | magnitude[0]);
		if (!negative && v <= static_cast<uint64_t>(kMax))
			return Integer(static_cast<int64_t>(v));
		if (negative && v <= static_cast<uint64_t>(kMax) + 1)
			return Integer(v == static_cast<uint64_t>(kMax) + 1 ? kMin : -static_cast<int64_t>(v));
	}
	Integer big;
	big.negative_ = negative;
	big.mag_ = std::move(magnitude);
	return big;
}

bool Integer::Parse(std::string_view lexical, Integer& out)
{
	size_t p = 0;
	bool negative = false;
	if (p < lexical.size() && (lexical[p] == '+' || lexical[p] == '-'))
	{
		negative = lexical[p] == '-';
		++p;
	}
	if (p == lexical.size())
		return false;
	for (size_t i = p; i < lexical.size(); ++i)
	{
		if (lexical[i] < '0' || lexical[i] > '9')
			return false;
	}
	while (p + 1 < lexical.size() && lexical[p] == '0')
		++p;  // leading zeros
	const std::string_view digits = lexical.substr(p);
	if (digits.size() <= 18)
	{
		int64_t v = 0;
		for (const char c : digits)
			v = v * 10 + (c - '0');
		out = Integer(negative ? -v : v);
		return true;
	}
	Limbs m;
	size_t first = digits.size() % kChunkDigits;
	if (first == 0)
		first = kChunkDigits;
	for (size_t start = 0; start < digits.size(); start = (start == 0 ? first : start + kChunkDigits))
	{
		const size_t length = start == 0 ? first : kChunkDigits;
		uint32_t chunk = 0;
		for (size_t i = start; i < start + length; ++i)
			chunk = chunk * 10 + static_cast<uint32_t>(digits[i] - '0');
		uint32_t factor = 1;
		for (size_t i = 0; i < length; ++i)
			factor *= 10;
		MultiplyAdd(m, factor, chunk);
	}
	out = FromMagnitude(negative, std::move(m));
	return true;
}

Integer Integer::FromDouble(double value)
{
	const double t = std::trunc(value);
	if (t > -9223372036854775808.0 && t < 9223372036854775808.0)
		return Integer(static_cast<int64_t>(t));
	if (t == -9223372036854775808.0)
		return Integer(kMin);
	int exponent = 0;
	const double fraction = std::frexp(std::fabs(t), &exponent);  // |t| = fraction * 2^exponent, fraction in [0.5, 1)
	const uint64_t mantissa = static_cast<uint64_t>(std::ldexp(fraction, 53));
	return FromMagnitude(t < 0, ShiftLeft(FromUint64(mantissa), static_cast<unsigned>(exponent - 53)));
}

Integer Integer::Pow10(int n)
{
	Limbs m{1};
	while (n >= kChunkDigits)
	{
		MultiplyAdd(m, kChunk, 0);
		n -= kChunkDigits;
	}
	uint32_t factor = 1;
	for (int i = 0; i < n; ++i)
		factor *= 10;
	MultiplyAdd(m, factor, 0);
	return FromMagnitude(false, std::move(m));
}

std::string Integer::ToString() const
{
	if (mag_.empty())
		return std::to_string(small_);
	return (negative_ ? "-" : "") + MagnitudeToString(mag_);
}

int Integer::Sign() const
{
	if (!mag_.empty())
		return negative_ ? -1 : 1;
	return small_ < 0 ? -1 : (small_ > 0 ? 1 : 0);
}

double Integer::ToDouble() const
{
	if (mag_.empty())
		return static_cast<double>(small_);
	const std::string s = ToString();
	double v = 0;
	const std::from_chars_result r = std::from_chars(s.data(), s.data() + s.size(), v);
	if (r.ec == std::errc::result_out_of_range)
		return negative_ ? -std::numeric_limits<double>::infinity() : std::numeric_limits<double>::infinity();
	return v;
}

size_t Integer::DecimalDigits() const
{
	if (mag_.empty())
	{
		uint64_t v = small_ < 0 ? static_cast<uint64_t>(-(small_ + 1)) + 1 : static_cast<uint64_t>(small_);
		size_t digits = 1;
		while (v >= 10)
		{
			v /= 10;
			++digits;
		}
		return digits;
	}
	return MagnitudeToString(mag_).size();
}

Integer Integer::MultiplyPow10(int n) const
{
	if (n == 0)
		return *this;
	return *this * Pow10(n);
}

bool Integer::DivMod(const Integer& a, const Integer& b, Integer& quotient, Integer& remainder)
{
	if (b.Sign() == 0)
		return false;
	if (a.mag_.empty() && b.mag_.empty() && !(a.small_ == kMin && b.small_ == -1))
	{
		// C++ divides toward zero and gives the remainder the dividend's sign, as XPath does.
		const int64_t q = a.small_ / b.small_;
		const int64_t r = a.small_ % b.small_;
		quotient = Integer(q);
		remainder = Integer(r);
		return true;
	}
	bool an = false;
	bool bn = false;
	Limbs am;
	Limbs bm;
	a.ToMagnitude(an, am);
	b.ToMagnitude(bn, bm);
	if (CompareMagnitudes(am, bm) < 0)
	{
		remainder = a;
		quotient = Integer();
		return true;
	}
	Limbs q;
	Limbs r;
	if (bm.size() == 1)
	{
		q = am;
		r = FromUint64(DivideSmall(q, bm[0]));
	}
	else
	{
		DivideMagnitudes(am, bm, q, r);
	}
	quotient = FromMagnitude(an != bn, std::move(q));
	remainder = FromMagnitude(an, std::move(r));
	return true;
}

Integer operator+(const Integer& a, const Integer& b)
{
	if (a.mag_.empty() && b.mag_.empty())
	{
		const int64_t x = a.small_;
		const int64_t y = b.small_;
		if (!((y > 0 && x > kMax - y) || (y < 0 && x < kMin - y)))
			return Integer(x + y);
	}
	bool an = false;
	bool bn = false;
	Integer::Limbs am;
	Integer::Limbs bm;
	a.ToMagnitude(an, am);
	b.ToMagnitude(bn, bm);
	if (an == bn)
		return Integer::FromMagnitude(an, AddMagnitudes(am, bm));
	const int c = CompareMagnitudes(am, bm);
	if (c == 0)
		return Integer();
	if (c > 0)
		return Integer::FromMagnitude(an, SubtractMagnitudes(am, bm));
	return Integer::FromMagnitude(bn, SubtractMagnitudes(bm, am));
}

Integer operator-(const Integer& a)
{
	if (a.mag_.empty() && a.small_ != kMin)
		return Integer(-a.small_);
	bool negative = false;
	Integer::Limbs m;
	a.ToMagnitude(negative, m);
	return Integer::FromMagnitude(!negative, std::move(m));
}

Integer operator-(const Integer& a, const Integer& b)
{
	return a + (-b);
}

Integer operator*(const Integer& a, const Integer& b)
{
	if (a.mag_.empty() && b.mag_.empty())
	{
		int64_t high = 0;
		const int64_t low = _mul128(a.small_, b.small_, &high);
		if (high == (low >> 63))
			return Integer(low);
	}
	bool an = false;
	bool bn = false;
	Integer::Limbs am;
	Integer::Limbs bm;
	a.ToMagnitude(an, am);
	b.ToMagnitude(bn, bm);
	return Integer::FromMagnitude(an != bn, MultiplyMagnitudes(am, bm));
}

int Compare(const Integer& a, const Integer& b)
{
	if (a.mag_.empty() && b.mag_.empty())
		return a.small_ < b.small_ ? -1 : (a.small_ > b.small_ ? 1 : 0);
	const int as = a.Sign();
	const int bs = b.Sign();
	if (as != bs)
		return as < bs ? -1 : 1;
	bool an = false;
	bool bn = false;
	Integer::Limbs am;
	Integer::Limbs bm;
	a.ToMagnitude(an, am);
	b.ToMagnitude(bn, bm);
	const int c = CompareMagnitudes(am, bm);
	return as < 0 ? -c : c;
}

}	// namespace kx
