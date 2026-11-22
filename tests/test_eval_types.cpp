#include "Test.h"
#include "XPathHelpers.h"

#include "core/Error.h"
#include "tree/TreeBuilder.h"
#include "xml/NamePool.h"
#include "xpath/Describe.h"
#include "xpath/SequenceTypes.h"

#include <limits>
#include <string>

namespace
{

using kxtest::Run;
using kxtest::RunOn;
using S = std::string;
using namespace kx::xdm;

// The value coerced to the type written as text, described, or the error's code.
std::string Coerce(Sequence value, const std::string& type)
{
	try
	{
		kx::NamePool pool;
		const kx::xpath::StaticContext sc;
		const kx::xpath::SeqTypeC expected = kx::xpath::ParseResolvedSequenceType(type, sc, pool);
		return kx::xpath::DescribeSequence(kx::xpath::CoerceArgument(std::move(value), expected));
	}
	catch (const kx::XPathError& e)
	{
		return e.code;
	}
}

Atomic Untyped(const char* s)
{
	return Atomic::FromString(s, Type::UntypedAtomic);
}

}	// namespace

KX_TEST(types_instance_of)
{
	for (const char* yes : {"1 instance of xs:integer", "1 instance of xs:decimal", "(1, 2) instance of xs:integer+",
							"() instance of xs:integer?", "() instance of xs:integer*", "() instance of empty-sequence()",
							"1 instance of item()*", "'a' instance of xs:anyAtomicType", "1 instance of xs:numeric",
							"1e0 instance of xs:numeric", "'a' instance of item()"})
		KX_CHECK_EQ(Run(yes), S("boolean true"));
	for (const char* no : {"1.0 instance of xs:integer", "'1' instance of xs:numeric", "1 instance of xs:error",
						   "1 instance of function(*)", "1 instance of map(*)", "1 instance of array(*)", "() instance of xs:integer",
						   "(1, 2) instance of xs:integer?", "1 instance of empty-sequence()", "1 instance of node()"})
		KX_CHECK_EQ(Run(no), S("boolean false"));
	KX_CHECK_EQ(Run("1 instance of xs:foo"), S("XPST0051"));
	KX_CHECK_EQ(Run("1 instance of xs:anyType"), S("XPST0051"));
	KX_CHECK_EQ(Run("1 instance of xs:NMTOKENS"), S("XPST0051"));
	KX_CHECK_EQ(Run("1 instance of xs:date"), S("KXNI0001"));
	KX_CHECK_EQ(Run("1 instance of p:t"), S("XPST0081"));
	KX_CHECK_EQ(RunOn("<r/>", ". instance of document-node(element(r))"), S("boolean true"));
	KX_CHECK_EQ(RunOn("<r/>", ". instance of document-node(element(x))"), S("boolean false"));
	KX_CHECK_EQ(RunOn("<r/>", ". instance of document-node()"), S("boolean true"));
	KX_CHECK_EQ(RunOn("<r/>", ". instance of node()"), S("boolean true"));
	KX_CHECK_EQ(RunOn("<r/>", ". instance of element()"), S("boolean false"));
	KX_CHECK_EQ(RunOn("<r/>", ". instance of xs:anyAtomicType"), S("boolean false"));
}

KX_TEST(types_treat_as)
{
	KX_CHECK_EQ(Run("1 treat as xs:integer"), S("integer 1"));
	KX_CHECK_EQ(Run("1 treat as xs:string"), S("XPDY0050"));
	KX_CHECK_EQ(Run("(1, 2) treat as xs:integer"), S("XPDY0050"));
	KX_CHECK_EQ(Run("() treat as xs:integer?"), S("()"));
	KX_CHECK_EQ(Run("(1, 2) treat as xs:decimal+"), S("integer 1, integer 2"));
}

KX_TEST(types_cast)
{
	KX_CHECK_EQ(Run("'12' cast as xs:integer"), S("integer 12"));
	KX_CHECK_EQ(Run("() cast as xs:integer?"), S("()"));
	KX_CHECK_EQ(Run("() cast as xs:integer"), S("XPTY0004"));
	KX_CHECK_EQ(Run("(1, 2) cast as xs:string"), S("XPTY0004"));
	KX_CHECK_EQ(Run("1 cast as xs:NOTATION"), S("XPST0080"));
	KX_CHECK_EQ(Run("1 cast as xs:anyAtomicType"), S("XPST0080"));
	KX_CHECK_EQ(Run("1 cast as xs:anySimpleType"), S("XPST0080"));
	KX_CHECK_EQ(Run("1 cast as xs:anyType"), S("XQST0052"));
	KX_CHECK_EQ(Run("1 cast as xs:foo"), S("XPST0051"));
	KX_CHECK_EQ(Run("1 cast as xs:date"), S("KXNI0001"));
	KX_CHECK_EQ(Run("'1' cast as xs:numeric"), S("double 1"));
	KX_CHECK_EQ(Run("1 cast as xs:numeric"), S("integer 1"));
	KX_CHECK_EQ(Run("'x' cast as xs:numeric"), S("FORG0001"));
	KX_CHECK_EQ(Run("'x' cast as xs:error"), S("FORG0001"));
	KX_CHECK_EQ(Run("() cast as xs:error?"), S("()"));
	KX_CHECK_EQ(Run("'xs:l' cast as xs:QName"), S("QName {http://www.w3.org/2001/XMLSchema}xs:l"));
	KX_CHECK_EQ(Run("'zz:l' cast as xs:QName"), S("FONS0004"));
	KX_CHECK_EQ(Run("'1.50' cast as xs:decimal"), S("decimal 1.5"));
	KX_CHECK_EQ(RunOn("<a>7</a>", ". cast as xs:integer"), S("integer 7"));
}

KX_TEST(types_castable)
{
	KX_CHECK_EQ(Run("'12' castable as xs:integer"), S("boolean true"));
	KX_CHECK_EQ(Run("'1.5' castable as xs:integer"), S("boolean false"));
	KX_CHECK_EQ(Run("() castable as xs:integer"), S("boolean false"));
	KX_CHECK_EQ(Run("() castable as xs:integer?"), S("boolean true"));
	KX_CHECK_EQ(Run("(1, 2) castable as xs:integer"), S("boolean false"));
	KX_CHECK_EQ(Run("'x' castable as xs:error"), S("boolean false"));
	KX_CHECK_EQ(Run("'1' castable as xs:numeric"), S("boolean true"));
	KX_CHECK_EQ(Run("1 castable as xs:NOTATION"), S("XPST0080"));
	KX_CHECK_EQ(Run("'zz:l' castable as xs:QName"), S("boolean false"));
}

KX_TEST(types_coerce_argument)
{
	KX_CHECK_EQ(Coerce({Untyped("12")}, "xs:integer"), S("integer 12"));
	KX_CHECK_EQ(Coerce({Untyped("1")}, "xs:numeric"), S("double 1"));
	KX_CHECK_EQ(Coerce({Untyped("x")}, "xs:integer"), S("FORG0001"));
	KX_CHECK_EQ(Coerce({Atomic::FromInteger(kx::Integer(1))}, "xs:double"), S("double 1"));
	KX_CHECK_EQ(Coerce({Atomic::FromDecimal(kx::Decimal())}, "xs:float"), S("float 0"));
	KX_CHECK_EQ(Coerce({Atomic::FromFloat(1.5f)}, "xs:double"), S("double 1.5"));
	KX_CHECK_EQ(Coerce({Atomic::FromDouble(1.5)}, "xs:float"), S("XPTY0004"));
	KX_CHECK_EQ(Coerce({Atomic::FromString("u", Type::AnyUri)}, "xs:string"), S("string \"u\""));
	KX_CHECK_EQ(Coerce({Atomic::FromString("1")}, "xs:integer"), S("XPTY0004"));
	KX_CHECK_EQ(Coerce({Atomic::FromInteger(kx::Integer(1)), Atomic::FromInteger(kx::Integer(2))}, "xs:integer?"), S("XPTY0004"));
	KX_CHECK_EQ(Coerce({}, "xs:integer"), S("XPTY0004"));
	KX_CHECK_EQ(Coerce({}, "xs:integer?"), S("()"));
	KX_CHECK_EQ(Coerce({Untyped("p:l")}, "xs:QName"), S("XPTY0117"));
	KX_CHECK_EQ(Coerce({Untyped("a")}, "xs:anyAtomicType"), S("untypedAtomic \"a\""));
	KX_CHECK_EQ(Coerce({Atomic::FromInteger(kx::Integer(1))}, "xs:anyAtomicType*"), S("integer 1"));
	KX_CHECK_EQ(Coerce({Atomic::FromInteger(kx::Integer(1), Type::Byte)}, "xs:integer"), S("byte 1"));
	KX_CHECK_EQ(Coerce({Atomic::FromInteger(kx::Integer(1))}, "item()"), S("integer 1"));
	kx::NamePool pool;
	const std::shared_ptr<kx::Document> doc = kx::ParseDocument("<a>7</a>", kx::ParseOptions(), pool);
	KX_CHECK_EQ(Coerce({doc->DocumentElement()}, "xs:string"), S("string \"7\""));
	KX_CHECK_EQ(Coerce({doc->DocumentElement()}, "xs:double"), S("double 7"));
	KX_CHECK_EQ(Coerce({doc->DocumentElement()}, "element()"), S("element a"));
	KX_CHECK_EQ(Coerce({doc->DocumentElement()}, "attribute()"), S("XPTY0004"));
	// The operands of "to" are converted to xs:integer? the same way.
	KX_CHECK_EQ(Run("1.5 to 3"), S("XPTY0004"));
	KX_CHECK_EQ(RunOn("<a>2</a>", "1 to ."), S("integer 1, integer 2"));
	KX_CHECK_EQ(RunOn("<a>x</a>", "1 to ."), S("FORG0001"));
}
