#include "Test.h"

#include "core/Error.h"
#include "xdm/Cast.h"
#include "xdm/Item.h"

#include <limits>
#include <string>
#include <utility>
#include <vector>

namespace
{

using namespace kx::xdm;

const double kNaN = std::numeric_limits<double>::quiet_NaN();
const double kInf = std::numeric_limits<double>::infinity();

// "<type> <canonical value>" of the cast's result, or the error's code.
std::string C(const Atomic& value, Type target, const PrefixResolver* resolver = nullptr)
{
	try
	{
		const Atomic a = Cast(value, target, resolver);
		return std::string(LocalName(a.GetType())) + " " + StringValue(a);
	}
	catch (const kx::XPathError& e)
	{
		return e.code;
	}
}

Atomic S(const std::string& s)
{
	return Atomic::FromString(s);
}

Atomic U(const std::string& s)
{
	return Atomic::FromString(s, Type::UntypedAtomic);
}

Atomic I(const std::string& lexical, Type type = Type::Integer)
{
	kx::Integer v;
	kx::Integer::Parse(lexical, v);
	return Atomic::FromInteger(v, type);
}

Atomic Dec(const std::string& lexical)
{
	kx::Decimal v;
	kx::Decimal::Parse(lexical, v);
	return Atomic::FromDecimal(v);
}

Atomic D(double v)
{
	return Atomic::FromDouble(v);
}

Atomic F(float v)
{
	return Atomic::FromFloat(v);
}

Atomic B(bool v)
{
	return Atomic::FromBoolean(v);
}

const PrefixResolver kResolver = [](std::string_view prefix, std::string& uri) {
	if (prefix == "p")
	{
		uri = "urn:p";
		return true;
	}
	if (prefix.empty())
	{
		uri.clear();
		return true;
	}
	return false;
};

}	// namespace

KX_TEST(cast_from_string)
{
	KX_CHECK_EQ(C(S(" 12 "), Type::Integer), std::string("integer 12"));
	KX_CHECK_EQ(C(S("\xEF\xBC\x91\xEF\xBC\x92"), Type::Integer), std::string("FORG0001"));	// full-width digits
	KX_CHECK_EQ(C(S(""), Type::Integer), std::string("FORG0001"));
	KX_CHECK_EQ(C(S("1.0"), Type::Integer), std::string("FORG0001"));
	KX_CHECK_EQ(C(S("1.50"), Type::Decimal), std::string("decimal 1.5"));
	KX_CHECK_EQ(C(S("+INF"), Type::Double), std::string("double INF"));
	KX_CHECK_EQ(C(S("inf"), Type::Double), std::string("FORG0001"));
	KX_CHECK_EQ(C(S(" 1e1 "), Type::Float), std::string("float 10"));
	KX_CHECK_EQ(C(S(" true "), Type::Boolean), std::string("boolean true"));
	KX_CHECK_EQ(C(S("1"), Type::Boolean), std::string("boolean true"));
	KX_CHECK_EQ(C(S("0"), Type::Boolean), std::string("boolean false"));
	KX_CHECK_EQ(C(S("yes"), Type::Boolean), std::string("FORG0001"));
	KX_CHECK_EQ(C(S("TRUE"), Type::Boolean), std::string("FORG0001"));
	KX_CHECK_EQ(C(S("a\tb\nc"), Type::NormalizedString), std::string("normalizedString a b c"));
	KX_CHECK_EQ(C(S("  a   b "), Type::Token), std::string("token a b"));
	KX_CHECK_EQ(C(S("en-US"), Type::Language), std::string("language en-US"));
	KX_CHECK_EQ(C(S("en_US"), Type::Language), std::string("FORG0001"));
	KX_CHECK_EQ(C(S("toolonglang"), Type::Language), std::string("FORG0001"));
	KX_CHECK_EQ(C(S("1a"), Type::NCName), std::string("FORG0001"));
	KX_CHECK_EQ(C(S("a:b"), Type::NCName), std::string("FORG0001"));
	KX_CHECK_EQ(C(S("a:b"), Type::Name), std::string("Name a:b"));
	KX_CHECK_EQ(C(S("-1"), Type::NMToken), std::string("NMTOKEN -1"));
	KX_CHECK_EQ(C(S(""), Type::NMToken), std::string("FORG0001"));
	KX_CHECK_EQ(C(S(" x "), Type::Id), std::string("ID x"));
	KX_CHECK_EQ(C(S("\xE6\x97\xA5\xE6\x9C\xAC"), Type::NCName), std::string("NCName \xE6\x97\xA5\xE6\x9C\xAC"));
	KX_CHECK_EQ(C(U(" 7 "), Type::Short), std::string("short 7"));
	KX_CHECK_EQ(C(S(""), Type::String), std::string("string "));
	KX_CHECK_EQ(C(S(" x "), Type::UntypedAtomic), std::string("untypedAtomic  x "));
	KX_CHECK_EQ(C(S(" http://a   b "), Type::AnyUri), std::string("anyURI http://a b"));
	// QName: the prefix through the resolver; none bound is FONS0004.
	const Atomic q = Cast(S(" p:l "), Type::QName, &kResolver);
	KX_CHECK_EQ(q.AsQName().prefix, std::string("p"));
	KX_CHECK_EQ(q.AsQName().uri, std::string("urn:p"));
	KX_CHECK_EQ(q.AsQName().local, std::string("l"));
	KX_CHECK_EQ(C(S("q:l"), Type::QName, &kResolver), std::string("FONS0004"));
	KX_CHECK_EQ(C(S("p:l"), Type::QName), std::string("FONS0004"));  // no resolver at all
	KX_CHECK_EQ(C(S("l"), Type::QName, &kResolver), std::string("QName l"));
	KX_CHECK_EQ(C(S("1l"), Type::QName, &kResolver), std::string("FORG0001"));
	KX_CHECK_EQ(C(S("p:"), Type::QName, &kResolver), std::string("FORG0001"));
	KX_CHECK_EQ(C(S("p:a:b"), Type::QName, &kResolver), std::string("FORG0001"));
}

KX_TEST(cast_to_string)
{
	KX_CHECK_EQ(C(I("-5"), Type::String), std::string("string -5"));
	KX_CHECK_EQ(C(Dec("2.50"), Type::String), std::string("string 2.5"));
	KX_CHECK_EQ(C(D(1e6), Type::String), std::string("string 1.0E6"));
	KX_CHECK_EQ(C(F(0.1f), Type::UntypedAtomic), std::string("untypedAtomic 0.1"));
	KX_CHECK_EQ(C(B(false), Type::String), std::string("string false"));
	KX_CHECK_EQ(C(Atomic::FromString("u", Type::AnyUri), Type::String), std::string("string u"));
	KX_CHECK_EQ(C(Atomic::FromQName({"p", "urn:p", "l"}), Type::String), std::string("string p:l"));
	KX_CHECK_EQ(C(Atomic::FromString("tok", Type::Token), Type::String), std::string("string tok"));
	KX_CHECK_EQ(C(I("5"), Type::Token), std::string("token 5"));	 // integer -> string -> token
	KX_CHECK_EQ(C(D(1.5), Type::NCName), std::string("FORG0001"));
}

KX_TEST(cast_numeric)
{
	KX_CHECK_EQ(C(D(3.9), Type::Integer), std::string("integer 3"));
	KX_CHECK_EQ(C(D(-3.9), Type::Integer), std::string("integer -3"));
	KX_CHECK_EQ(C(D(kNaN), Type::Integer), std::string("FOCA0002"));
	KX_CHECK_EQ(C(D(kInf), Type::Decimal), std::string("FOCA0002"));
	KX_CHECK_EQ(C(F(std::numeric_limits<float>::quiet_NaN()), Type::Integer), std::string("FOCA0002"));
	KX_CHECK_EQ(C(D(1e300), Type::Integer), "integer " + kx::Integer::FromDouble(1e300).ToString());
	KX_CHECK_EQ(C(Dec("0.1"), Type::Double), std::string("double 0.1"));
	KX_CHECK_EQ(C(I("18446744073709551616"), Type::Float), std::string("float 1.8446744E19"));
	KX_CHECK_EQ(C(D(1e40), Type::Float), std::string("float INF"));
	KX_CHECK_EQ(C(D(-1e40), Type::Float), std::string("float -INF"));
	KX_CHECK_EQ(C(D(3.4028235e38), Type::Float), std::string("float 3.4028235E38"));
	KX_CHECK_EQ(C(I("300"), Type::Byte), std::string("FORG0001"));
	KX_CHECK_EQ(C(I("-1"), Type::UnsignedInt), std::string("FORG0001"));
	KX_CHECK_EQ(C(I("255"), Type::UnsignedByte), std::string("unsignedByte 255"));
	KX_CHECK_EQ(C(I("0"), Type::PositiveInteger), std::string("FORG0001"));
	KX_CHECK_EQ(C(I("0"), Type::NonPositiveInteger), std::string("nonPositiveInteger 0"));
	KX_CHECK_EQ(C(I("0"), Type::NegativeInteger), std::string("FORG0001"));
	KX_CHECK_EQ(C(I("18446744073709551615"), Type::UnsignedLong), std::string("unsignedLong 18446744073709551615"));
	KX_CHECK_EQ(C(I("18446744073709551616"), Type::UnsignedLong), std::string("FORG0001"));
	KX_CHECK_EQ(C(I("-9223372036854775808"), Type::Long), std::string("long -9223372036854775808"));
	KX_CHECK_EQ(C(I("-9223372036854775809"), Type::Long), std::string("FORG0001"));
	KX_CHECK_EQ(C(I("2147483648"), Type::Int), std::string("FORG0001"));
	KX_CHECK_EQ(C(D(127.9), Type::Byte), std::string("byte 127"));
	KX_CHECK_EQ(C(D(128.0), Type::Byte), std::string("FORG0001"));
	KX_CHECK_EQ(C(Dec("-128.99"), Type::Byte), std::string("byte -128"));
	KX_CHECK_EQ(C(I("5", Type::Byte), Type::Integer), std::string("integer 5"));
	KX_CHECK_EQ(C(I("5", Type::Byte), Type::UnsignedByte), std::string("unsignedByte 5"));
	KX_CHECK_EQ(C(I("1"), Type::Decimal), std::string("decimal 1"));
	KX_CHECK_EQ(C(Dec("2.5"), Type::Integer), std::string("integer 2"));
	KX_CHECK_EQ(C(D(0.5), Type::Decimal), std::string("decimal 0.5"));
	KX_CHECK_EQ(C(F(0.1f), Type::Decimal), std::string("decimal 0.100000001490116119384765625"));
	KX_CHECK_EQ(C(F(0.1f), Type::Double), std::string("double 0.10000000149011612"));
}

KX_TEST(cast_boolean_and_numbers)
{
	KX_CHECK_EQ(C(B(true), Type::Double), std::string("double 1"));
	KX_CHECK_EQ(C(B(false), Type::Integer), std::string("integer 0"));
	KX_CHECK_EQ(C(B(true), Type::Decimal), std::string("decimal 1"));
	KX_CHECK_EQ(C(B(true), Type::Float), std::string("float 1"));
	KX_CHECK_EQ(C(B(true), Type::Byte), std::string("byte 1"));
	KX_CHECK_EQ(C(Dec("0.0"), Type::Boolean), std::string("boolean false"));
	KX_CHECK_EQ(C(D(kNaN), Type::Boolean), std::string("boolean false"));
	KX_CHECK_EQ(C(D(-0.0), Type::Boolean), std::string("boolean false"));
	KX_CHECK_EQ(C(I("-3"), Type::Boolean), std::string("boolean true"));
	KX_CHECK_EQ(C(F(0.5f), Type::Boolean), std::string("boolean true"));
	KX_CHECK_EQ(C(B(true), Type::Boolean), std::string("boolean true"));
}

KX_TEST(cast_not_allowed)
{
	KX_CHECK_EQ(C(B(true), Type::AnyUri), std::string("XPTY0004"));
	KX_CHECK_EQ(C(D(1), Type::QName), std::string("XPTY0004"));
	KX_CHECK_EQ(C(Atomic::FromString("x", Type::AnyUri), Type::Integer), std::string("XPTY0004"));
	KX_CHECK_EQ(C(Atomic::FromQName({"", "", "a"}), Type::Boolean), std::string("XPTY0004"));
	KX_CHECK_EQ(C(Atomic::FromQName({"", "", "a"}), Type::AnyUri), std::string("XPTY0004"));
	KX_CHECK_EQ(C(I("1"), Type::AnyAtomic), std::string("XPST0080"));
	KX_CHECK_EQ(C(S("x"), Type::Notation), std::string("XPST0080"));
	KX_CHECK(!IsCastAllowed(Type::Boolean, Type::AnyUri));
	KX_CHECK(!IsCastAllowed(Type::AnyUri, Type::Boolean));
	KX_CHECK(IsCastAllowed(Type::Integer, Type::String));
	KX_CHECK(IsCastAllowed(Type::String, Type::Integer));
	KX_CHECK(IsCastAllowed(Type::Double, Type::Boolean));
	KX_CHECK(IsCastAllowed(Type::Byte, Type::Token));
	KX_CHECK(IsCastAllowed(Type::QName, Type::QName));
	KX_CHECK(IsCastAllowed(Type::Notation, Type::QName));
	KX_CHECK(IsCastAllowed(Type::UntypedAtomic, Type::QName));
	KX_CHECK(!IsCastAllowed(Type::Integer, Type::QName));
	KX_CHECK(!IsCastAllowed(Type::Integer, Type::AnyAtomic));
	KX_CHECK(!IsCastAllowed(Type::String, Type::Notation));
}

KX_TEST(castable_matches_cast)
{
	const std::vector<std::pair<Atomic, Type>> pairs = {
		{S(" 12 "), Type::Integer},	   {S("x"), Type::Integer},		   {S("en_US"), Type::Language},
		{D(kNaN), Type::Integer},	   {I("300"), Type::Byte},		   {I("255"), Type::UnsignedByte},
		{B(true), Type::AnyUri},	   {S("q:l"), Type::QName},		   {S("p:l"), Type::QName},
		{D(1e40), Type::Float},		   {Dec("2.5"), Type::Integer},	   {D(1.5), Type::NCName},
		{U("true"), Type::Boolean},	   {U("maybe"), Type::Boolean},	   {S("1e"), Type::Double},
	};
	for (const auto& [value, target] : pairs)
	{
		bool succeeded = true;
		try
		{
			Cast(value, target, &kResolver);
		}
		catch (const kx::XPathError&)
		{
			succeeded = false;
		}
		KX_CHECK_EQ(Castable(value, target, &kResolver), succeeded);
	}
	// A target no value can be cast to is a static error, not "false".
	bool threw = false;
	try
	{
		Castable(S("x"), Type::Notation, &kResolver);
	}
	catch (const kx::XPathError& e)
	{
		threw = e.code == "XPST0080";
	}
	KX_CHECK(threw);
}
