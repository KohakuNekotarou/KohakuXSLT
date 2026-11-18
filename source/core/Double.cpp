#include "core/Double.h"

#include <charconv>
#include <cmath>
#include <limits>
#include <string>

namespace kx
{

namespace
{

bool IsDigit(char c)
{
	return c >= '0' && c <= '9';
}

template <typename Real>
std::string FormatReal(Real value)
{
	if (std::isnan(value))
		return "NaN";
	if (std::isinf(value))
		return value < 0 ? "-INF" : "INF";
	if (value == 0)
		return std::signbit(value) ? "-0" : "0";
	// The fewest digits that read back as the value: "-d.ddde+NN".
	char buffer[64];
	const std::to_chars_result r = std::to_chars(buffer, buffer + sizeof(buffer), value, std::chars_format::scientific);
	const std::string_view s(buffer, static_cast<size_t>(r.ptr - buffer));
	size_t p = 0;
	const bool negative = s[0] == '-';
	if (negative)
		++p;
	std::string digits;
	while (p < s.size() && s[p] != 'e')
	{
		if (s[p] != '.')
			digits += s[p];
		++p;
	}
	int exponent = 0;
	std::from_chars(s.data() + p + 1 + (s[p + 1] == '+' ? 1 : 0), s.data() + s.size(), exponent);
	std::string out = negative ? "-" : "";
	if (exponent >= -6 && exponent <= 5)
	{
		// From 10^-6 up to (not including) 10^6: the plain decimal form.
		if (exponent >= 0)
		{
			const size_t whole = static_cast<size_t>(exponent) + 1;
			if (digits.size() <= whole)
				out += digits + std::string(whole - digits.size(), '0');
			else
				out += digits.substr(0, whole) + "." + digits.substr(whole);
		}
		else
		{
			out += "0." + std::string(static_cast<size_t>(-exponent - 1), '0') + digits;
		}
		return out;
	}
	out += digits.substr(0, 1) + "." + (digits.size() > 1 ? digits.substr(1) : std::string("0")) + "E" + std::to_string(exponent);
	return out;
}

template <typename Real>
bool ParseReal(std::string_view s, Real& out)
{
	if (s == "INF" || s == "+INF")
	{
		out = std::numeric_limits<Real>::infinity();
		return true;
	}
	if (s == "-INF")
	{
		out = -std::numeric_limits<Real>::infinity();
		return true;
	}
	if (s == "NaN")
	{
		out = std::numeric_limits<Real>::quiet_NaN();
		return true;
	}
	// The grammar is checked here: from_chars alone would take "inf", "nan" and some others.
	size_t p = 0;
	bool negative = false;
	if (p < s.size() && (s[p] == '+' || s[p] == '-'))
	{
		negative = s[p] == '-';
		++p;
	}
	const size_t start = p;
	size_t integerDigits = 0;
	size_t fractionDigits = 0;
	int64_t magnitude = 0;	// the decimal exponent of the first significant digit, before the exponent part
	bool significant = false;
	while (p < s.size() && IsDigit(s[p]))
	{
		if (s[p] != '0' && !significant)
			significant = true;
		if (significant)
			++magnitude;
		++p;
		++integerDigits;
	}
	if (significant)
		--magnitude;
	if (p < s.size() && s[p] == '.')
	{
		++p;
		while (p < s.size() && IsDigit(s[p]))
		{
			if (!significant)
			{
				--magnitude;
				if (s[p] != '0')
					significant = true;
			}
			++p;
			++fractionDigits;
		}
	}
	if (integerDigits + fractionDigits == 0)
		return false;
	int64_t exponent = 0;
	if (p < s.size() && (s[p] == 'e' || s[p] == 'E'))
	{
		++p;
		bool negativeExponent = false;
		if (p < s.size() && (s[p] == '+' || s[p] == '-'))
		{
			negativeExponent = s[p] == '-';
			++p;
		}
		size_t exponentDigits = 0;
		while (p < s.size() && IsDigit(s[p]))
		{
			if (exponent < 1000000000)
				exponent = exponent * 10 + (s[p] - '0');
			++p;
			++exponentDigits;
		}
		if (exponentDigits == 0)
			return false;
		if (negativeExponent)
			exponent = -exponent;
	}
	if (p != s.size())
		return false;
	Real v = 0;
	const std::from_chars_result r = std::from_chars(s.data() + start, s.data() + s.size(), v, std::chars_format::general);
	if (r.ec == std::errc::result_out_of_range)
		v = magnitude + exponent < 0 ? Real(0) : std::numeric_limits<Real>::infinity();	 // underflow or overflow
	else if (r.ec != std::errc() || r.ptr != s.data() + s.size())
		return false;
	out = negative ? -v : v;
	return true;
}

}	// namespace

std::string FormatDouble(double value)
{
	return FormatReal(value);
}

std::string FormatFloat(float value)
{
	return FormatReal(value);
}

bool ParseDouble(std::string_view lexical, double& out)
{
	return ParseReal(lexical, out);
}

bool ParseFloat(std::string_view lexical, float& out)
{
	return ParseReal(lexical, out);
}

}	// namespace kx
