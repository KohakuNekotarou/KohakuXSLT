// Casting goes in two steps, as F&O 3.1 section 19 describes: to the target's primitive type (from a string:
// by the target's lexical rules after its white-space normalization), then, for a derived target, a check of
// the derived type's facets (the integer ranges, the string patterns).
#include "xdm/Cast.h"

#include "core/Double.h"
#include "core/Error.h"
#include "core/Utf8.h"
#include "core/XmlChars.h"

#include <cmath>
#include <limits>

namespace kx::xdm
{

namespace
{

[[noreturn]] void Fail(const char* code, const std::string& message)
{
	throw XPathError(code, message, 0, 0);
}

std::string TypeName(Type type)
{
	return std::string("xs:") + LocalName(type);
}

std::string Shown(const std::string& s)
{
	constexpr size_t kLimit = 60;
	return "\"" + (s.size() > kLimit ? s.substr(0, kLimit) + "..." : s) + "\"";
}

[[noreturn]] void Invalid(const std::string& text, Type target)
{
	Fail("FORG0001", Shown(text) + " is not a valid " + TypeName(target));
}

bool IsXmlSpace(char c)
{
	return c == ' ' || c == '\t' || c == '\n' || c == '\r';
}

// XSD's whiteSpace="collapse": runs of white space become one space, none at either end.
std::string Collapse(std::string_view s)
{
	std::string out;
	bool pending = false;
	for (const char c : s)
	{
		if (IsXmlSpace(c))
		{
			pending = !out.empty();
			continue;
		}
		if (pending)
		{
			out += ' ';
			pending = false;
		}
		out += c;
	}
	return out;
}

// XSD's whiteSpace="replace": each tab, line feed and carriage return becomes a space.
std::string Replace(std::string_view s)
{
	std::string out(s);
	for (char& c : out)
	{
		if (c == '\t' || c == '\n' || c == '\r')
			c = ' ';
	}
	return out;
}

bool IsAsciiLetter(char c)
{
	return (c >= 'a' && c <= 'z') || (c >= 'A' && c <= 'Z');
}

bool IsAsciiDigit(char c)
{
	return c >= '0' && c <= '9';
}

// xs:language: [a-zA-Z]{1,8}(-[a-zA-Z0-9]{1,8})*
bool IsLanguage(const std::string& s)
{
	size_t p = 0;
	bool first = true;
	for (;;)
	{
		size_t n = 0;
		while (p < s.size() && n < 9 && (IsAsciiLetter(s[p]) || (!first && IsAsciiDigit(s[p]))))
		{
			++p;
			++n;
		}
		if (n == 0 || n > 8)
			return false;
		if (p == s.size())
			return true;
		if (s[p] != '-')
			return false;
		++p;
		first = false;
	}
}

// xs:NMTOKEN: one or more name characters.
bool IsNmtoken(const std::string& s)
{
	if (s.empty())
		return false;
	size_t p = 0;
	while (p < s.size())
	{
		char32_t c = 0;
		if (!utf8::Decode(s, p, c) || !xmlchars::IsNameChar(c))
			return false;
	}
	return true;
}

// The facets of the string types derived from xs:string.
bool IsValidString(const std::string& s, Type target)
{
	switch (target)
	{
	case Type::Language:
		return IsLanguage(s);
	case Type::NMToken:
		return IsNmtoken(s);
	case Type::Name:
		return xmlchars::IsName(s);
	case Type::NCName:
	case Type::Id:
	case Type::IdRef:
	case Type::Entity:
		return xmlchars::IsNCName(s);
	default:
		return true;  // string, normalizedString, token: their white space is all
	}
}

kx::Integer Bound(const char* lexical)
{
	kx::Integer v;
	kx::Integer::Parse(lexical, v);
	return v;
}

// The value space of the integer types derived from xs:integer.
bool InRange(const kx::Integer& v, Type target)
{
	static const kx::Integer kLongMin = Bound("-9223372036854775808");
	static const kx::Integer kLongMax = Bound("9223372036854775807");
	static const kx::Integer kULongMax = Bound("18446744073709551615");
	switch (target)
	{
	case Type::NonPositiveInteger:
		return v.Sign() <= 0;
	case Type::NegativeInteger:
		return v.Sign() < 0;
	case Type::Long:
		return v >= kLongMin && v <= kLongMax;
	case Type::Int:
		return v >= -2147483648LL && v <= 2147483647;
	case Type::Short:
		return v >= -32768 && v <= 32767;
	case Type::Byte:
		return v >= -128 && v <= 127;
	case Type::NonNegativeInteger:
		return v.Sign() >= 0;
	case Type::UnsignedLong:
		return v.Sign() >= 0 && v <= kULongMax;
	case Type::UnsignedInt:
		return v.Sign() >= 0 && v <= 4294967295LL;
	case Type::UnsignedShort:
		return v.Sign() >= 0 && v <= 65535;
	case Type::UnsignedByte:
		return v.Sign() >= 0 && v <= 255;
	case Type::PositiveInteger:
		return v.Sign() > 0;
	default:
		return true;
	}
}

Atomic IntegerOf(const kx::Integer& v, Type target, const std::string& shown)
{
	if (!InRange(v, target))
		Fail("FORG0001", shown + " is out of the range of " + TypeName(target));
	return Atomic::FromInteger(v, target);
}

// A double converted to float: an infinity at and beyond the midpoint above FLT_MAX (where rounding goes to
// 2^128), which the plain conversion leaves undefined.
float ToFloat(double d)
{
	static const double kOverflow = std::ldexp(2.0 - std::ldexp(1.0, -24), 127);
	if (std::isnan(d) || std::isinf(d))
		return static_cast<float>(d);
	if (std::fabs(d) >= kOverflow)
		return d < 0 ? -std::numeric_limits<float>::infinity() : std::numeric_limits<float>::infinity();
	return static_cast<float>(d);
}

// A lexical QName resolved through resolver: [prefix:]local, both NCNames.
Atomic QNameFromLexical(const std::string& text, const PrefixResolver* resolver)
{
	const size_t colon = text.find(':');
	const std::string prefix = colon == std::string::npos ? std::string() : text.substr(0, colon);
	const std::string local = colon == std::string::npos ? text : text.substr(colon + 1);
	if (!xmlchars::IsNCName(local) || (colon != std::string::npos && !xmlchars::IsNCName(prefix)))
		Invalid(text, Type::QName);
	std::string uri;
	if (resolver == nullptr || !(*resolver)(prefix, uri))
	{
		if (!prefix.empty())
			Fail("FONS0004", "the prefix " + prefix + " is not bound to a namespace");
		uri.clear();
	}
	return Atomic::FromQName({prefix, uri, local});
}

// text (the value of an xs:string or xs:untypedAtomic) cast as target.
Atomic FromLexical(const std::string& text, Type target, const PrefixResolver* resolver)
{
	if (target == Type::String || target == Type::UntypedAtomic)
		return Atomic::FromString(text, target);
	if (IsSubtype(target, Type::String))
	{
		const std::string value = target == Type::NormalizedString ? Replace(text) : Collapse(text);
		if (!IsValidString(value, target))
			Invalid(value, target);
		return Atomic::FromString(value, target);
	}
	const std::string value = Collapse(text);
	switch (PrimitiveOf(target))
	{
	case Type::AnyUri:
		return Atomic::FromString(value, Type::AnyUri);
	case Type::Boolean:
		if (value == "true" || value == "1")
			return Atomic::FromBoolean(true);
		if (value == "false" || value == "0")
			return Atomic::FromBoolean(false);
		Invalid(value, target);
	case Type::Decimal:
	{
		if (IsSubtype(target, Type::Integer))
		{
			kx::Integer v;
			if (!kx::Integer::Parse(value, v))
				Invalid(value, target);
			return IntegerOf(v, target, Shown(value));
		}
		kx::Decimal v;
		if (!kx::Decimal::Parse(value, v))
			Invalid(value, target);
		return Atomic::FromDecimal(v);
	}
	case Type::Double:
	{
		double v = 0;
		if (!ParseDouble(value, v))
			Invalid(value, target);
		return Atomic::FromDouble(v);
	}
	case Type::Float:
	{
		float v = 0;
		if (!ParseFloat(value, v))
			Invalid(value, target);
		return Atomic::FromFloat(v);
	}
	case Type::QName:
		return QNameFromLexical(value, resolver);
	default:
		Fail("XPTY0004", "an xs:string cannot be cast as " + TypeName(target));
	}
}

bool IsIntegerValue(const Atomic& a)
{
	return IsSubtype(a.GetType(), Type::Integer);
}

// A numeric or boolean value as the numeric target type (primitive decimal, double or float, or an integer type).
Atomic ToNumeric(const Atomic& value, Type target)
{
	const Type source = PrimitiveOf(value.GetType());
	const std::string shown = Shown(StringValue(value));
	if (target == Type::Double)
	{
		switch (source)
		{
		case Type::Boolean:
			return Atomic::FromDouble(value.AsBoolean() ? 1 : 0);
		case Type::Double:
			return Atomic::FromDouble(value.AsDouble());
		case Type::Float:
			return Atomic::FromDouble(value.AsFloat());
		default:
			return Atomic::FromDouble(IsIntegerValue(value) ? value.AsInteger().ToDouble() : value.AsDecimal().ToDouble());
		}
	}
	if (target == Type::Float)
	{
		switch (source)
		{
		case Type::Boolean:
			return Atomic::FromFloat(value.AsBoolean() ? 1.0f : 0.0f);
		case Type::Double:
			return Atomic::FromFloat(ToFloat(value.AsDouble()));
		case Type::Float:
			return Atomic::FromFloat(value.AsFloat());
		default:
			return Atomic::FromFloat(IsIntegerValue(value) ? kx::Decimal(value.AsInteger()).ToFloat() : value.AsDecimal().ToFloat());
		}
	}
	// xs:decimal or an integer type: from a double or float exactly, NaN and the infinities refused.
	kx::Decimal d;
	switch (source)
	{
	case Type::Boolean:
		d = kx::Decimal(value.AsBoolean() ? 1 : 0);
		break;
	case Type::Double:
	case Type::Float:
	{
		const double v = source == Type::Double ? value.AsDouble() : static_cast<double>(value.AsFloat());
		if (!kx::Decimal::FromDouble(v, d))
			Fail("FOCA0002", shown + " cannot be cast as " + TypeName(target));
		break;
	}
	default:
		d = IsIntegerValue(value) ? kx::Decimal(value.AsInteger()) : value.AsDecimal();
		break;
	}
	if (target == Type::Decimal)
		return Atomic::FromDecimal(d);
	return IntegerOf(d.ToInteger(), target, shown);
}

bool IsNumericOrBoolean(Type type)
{
	return IsNumeric(type) || type == Type::Boolean;
}

}	// namespace

Atomic Cast(const Atomic& value, Type target, const PrefixResolver* resolver)
{
	if (target == Type::AnyAtomic || target == Type::Notation)
		Fail("XPST0080", "nothing can be cast as " + TypeName(target));
	const Type source = value.GetType();
	const Type sourcePrimitive = PrimitiveOf(source);
	if (target == Type::String || target == Type::UntypedAtomic)
		return Atomic::FromString(StringValue(value), target);
	if (sourcePrimitive == Type::String || sourcePrimitive == Type::UntypedAtomic)
		return FromLexical(value.AsString(), target, resolver);
	if (IsSubtype(target, Type::String))
		return FromLexical(StringValue(value), target, resolver);  // through xs:string
	const Type targetPrimitive = PrimitiveOf(target);
	if (targetPrimitive == Type::Boolean && IsNumericOrBoolean(sourcePrimitive))
	{
		switch (sourcePrimitive)
		{
		case Type::Boolean:
			return Atomic::FromBoolean(value.AsBoolean());
		case Type::Double:
			return Atomic::FromBoolean(value.AsDouble() != 0 && !std::isnan(value.AsDouble()));
		case Type::Float:
			return Atomic::FromBoolean(value.AsFloat() != 0 && !std::isnan(value.AsFloat()));
		default:
			return Atomic::FromBoolean(IsIntegerValue(value) ? value.AsInteger().Sign() != 0 : value.AsDecimal().Sign() != 0);
		}
	}
	if (IsNumeric(target) && IsNumericOrBoolean(sourcePrimitive))
		return ToNumeric(value, target);
	if (targetPrimitive == Type::AnyUri && sourcePrimitive == Type::AnyUri)
		return Atomic::FromString(value.AsString(), Type::AnyUri);
	if (targetPrimitive == Type::QName && (sourcePrimitive == Type::QName || sourcePrimitive == Type::Notation))
		return Atomic::FromQName(value.AsQName());
	Fail("XPTY0004", "an " + TypeName(source) + " cannot be cast as " + TypeName(target));
}

bool Castable(const Atomic& value, Type target, const PrefixResolver* resolver)
{
	if (target == Type::AnyAtomic || target == Type::Notation)
		Fail("XPST0080", "nothing can be cast as " + TypeName(target));
	try
	{
		Cast(value, target, resolver);
		return true;
	}
	catch (const XPathError&)
	{
		return false;
	}
}

bool IsCastAllowed(Type from, Type to)
{
	if (to == Type::AnyAtomic || to == Type::Notation)
		return false;
	const Type fromPrimitive = PrimitiveOf(from);
	const Type toPrimitive = PrimitiveOf(to);
	if (toPrimitive == Type::String || toPrimitive == Type::UntypedAtomic)
		return true;
	if (fromPrimitive == Type::String || fromPrimitive == Type::UntypedAtomic)
		return true;
	if (IsNumericOrBoolean(fromPrimitive) && IsNumericOrBoolean(toPrimitive))
		return true;
	if (fromPrimitive == toPrimitive)
		return true;
	return fromPrimitive == Type::Notation && toPrimitive == Type::QName;
}

}	// namespace kx::xdm
