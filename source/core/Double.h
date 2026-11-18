// xs:double and xs:float as XPath writes and reads them.
#pragma once

#include <string>
#include <string_view>

namespace kx
{

// F&O 3.1 section 19.1.2.2: NaN, INF, -INF, 0, -0; between 10^-6 (inclusive) and 10^6 (exclusive) the plain
// decimal form, elsewhere d.dddE[-]n. The digits are the fewest that read back as the same value, and they
// also decide which side of 10^-6 and 10^6 the value is on.
std::string FormatDouble(double value);
std::string FormatFloat(float value);

// XSD 1.1's lexical forms: [+-]?([0-9]+(\.[0-9]*)?|\.[0-9]+)([Ee][+-]?[0-9]+)?|[+-]?INF|NaN, no white space.
// A value beyond the range is an infinity, one below it a signed zero. False for anything else.
bool ParseDouble(std::string_view lexical, double& out);
bool ParseFloat(std::string_view lexical, float& out);

}	// namespace kx
