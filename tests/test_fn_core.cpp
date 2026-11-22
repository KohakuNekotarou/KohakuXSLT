#include "Test.h"
#include "XPathHelpers.h"

#include <string>
#include <vector>

namespace
{

using kxtest::ErrorAt;
using kxtest::EvalSetup;
using kxtest::Run;
using kxtest::RunOn;
using S = std::string;

}	// namespace

KX_TEST(fn_boolean_family)
{
	KX_CHECK_EQ(Run("true()"), S("boolean true"));
	KX_CHECK_EQ(Run("false()"), S("boolean false"));
	KX_CHECK_EQ(Run("fn:true()"), S("boolean true"));
	KX_CHECK_EQ(Run("not(())"), S("boolean true"));
	KX_CHECK_EQ(Run("not(1)"), S("boolean false"));
	KX_CHECK_EQ(Run("boolean('0')"), S("boolean true"));
	KX_CHECK_EQ(Run("boolean('')"), S("boolean false"));
	KX_CHECK_EQ(Run("boolean((1, 2))"), S("FORG0006"));
	KX_CHECK_EQ(Run("true() => not()"), S("boolean false"));
	KX_CHECK_EQ(Run("(1, 2) => count()"), S("integer 2"));
}

KX_TEST(fn_static_errors)
{
	KX_CHECK_EQ(Run("not('a', 'b')"), S("XPST0017"));
	KX_CHECK_EQ(Run("fn:nosuch()"), S("XPST0017"));
	KX_CHECK_EQ(Run("nosuch:f()"), S("XPST0081"));
	KX_CHECK_EQ(Run("Q{urn:x}f()"), S("XPST0017"));
	KX_CHECK_EQ(Run("fn:matches('a', 'a')"), S("KXNI0001"));
	KX_CHECK_EQ(Run("fn:matches('a')"), S("XPST0017"));	 // not an arity the specification has
	KX_CHECK_EQ(Run("math:pi()"), S("KXNI0001"));
	KX_CHECK_EQ(Run("xs:date('2000-01-01')"), S("KXNI0001"));
	KX_CHECK_EQ(Run("xs:NOTATION('a')"), S("XPST0017"));
	KX_CHECK_EQ(Run("xs:integer(1, 2)"), S("XPST0017"));
	KX_CHECK_EQ(ErrorAt("1 +\n  fn:nosuch()"), S("XPST0017 at 2:3"));
	KX_CHECK_EQ(Run("count((1, 1 div 0))"), S("FOAR0001"));
}

KX_TEST(fn_sequences)
{
	KX_CHECK_EQ(Run("empty(())"), S("boolean true"));
	KX_CHECK_EQ(Run("exists((1, 2))"), S("boolean true"));
	KX_CHECK_EQ(Run("insert-before(('a', 'b', 'c'), 0, 'z')"), S("string \"z\", string \"a\", string \"b\", string \"c\""));
	KX_CHECK_EQ(Run("insert-before(('a', 'b', 'c'), 2, 'z')"), S("string \"a\", string \"z\", string \"b\", string \"c\""));
	KX_CHECK_EQ(Run("insert-before(('a', 'b', 'c'), 4, 'z')"), S("string \"a\", string \"b\", string \"c\", string \"z\""));
	KX_CHECK_EQ(Run("remove(('a', 'b', 'c'), 2)"), S("string \"a\", string \"c\""));
	KX_CHECK_EQ(Run("remove(('a', 'b', 'c'), 0)"), S("string \"a\", string \"b\", string \"c\""));
	KX_CHECK_EQ(Run("remove((), 3)"), S("()"));
	// F&O 3.1 section 14.1.10 (fn:subsequence), the examples.
	KX_CHECK_EQ(Run("subsequence(('item1', 'item2', 'item3', 'item4', 'item5'), 4)"), S("string \"item4\", string \"item5\""));
	KX_CHECK_EQ(Run("subsequence(('item1', 'item2', 'item3', 'item4', 'item5'), 3, 2)"), S("string \"item3\", string \"item4\""));
	KX_CHECK_EQ(Run("subsequence((1 to 5), 1.5, 2)"), S("integer 2, integer 3"));
	KX_CHECK_EQ(Run("subsequence((1 to 5), 0, 3)"), S("integer 1, integer 2"));
	KX_CHECK_EQ(Run("subsequence((1 to 5), -3, 5)"), S("integer 1"));
	KX_CHECK_EQ(Run("subsequence((1 to 5), 0 div 0E0, 3)"), S("()"));
	KX_CHECK_EQ(Run("subsequence((1 to 5), 2, 1 div 0E0)"), S("integer 2, integer 3, integer 4, integer 5"));
	KX_CHECK_EQ(Run("subsequence((1 to 5), -1 div 0E0, 1 div 0E0)"), S("()"));
	KX_CHECK_EQ(Run("reverse((1, 2, 3))"), S("integer 3, integer 2, integer 1"));
	KX_CHECK_EQ(Run("head(())"), S("()"));
	KX_CHECK_EQ(Run("head((1, 2))"), S("integer 1"));
	KX_CHECK_EQ(Run("tail((1, 2, 3))"), S("integer 2, integer 3"));
	KX_CHECK_EQ(Run("unordered((1, 2))"), S("integer 1, integer 2"));
	KX_CHECK_EQ(Run("distinct-values((1, 2.0, 3, 2))"), S("integer 1, decimal 2, integer 3"));
	KX_CHECK_EQ(Run("distinct-values((xs:double('NaN'), xs:float('NaN')))"), S("double NaN"));
	KX_CHECK_EQ(Run("distinct-values(('a', xs:untypedAtomic('a'), 1))"), S("string \"a\", integer 1"));
	// A decimal and a float are compared as floats (qt3 fn-distinct-values-mixed-args-012).
	KX_CHECK_EQ(Run("distinct-values((xs:decimal('1.2'), xs:float('1.2')))"), S("decimal 1.2"));
	KX_CHECK_EQ(Run("distinct-values((xs:decimal('1.2'), xs:double('1.2')))"), S("decimal 1.2"));
	KX_CHECK_EQ(Run("index-of((10, 20, 30, 20), 20)"), S("integer 2, integer 4"));
	KX_CHECK_EQ(Run("index-of(('a', 'sport', 'and', 'a', 'pastime'), 'a')"), S("integer 1, integer 4"));
	KX_CHECK_EQ(Run("index-of((xs:double('NaN')), xs:double('NaN'))"), S("()"));
	KX_CHECK_EQ(Run("index-of((1, 'a'), 'a')"), S("integer 2"));
	KX_CHECK_EQ(Run("zero-or-one((1, 2))"), S("FORG0003"));
	KX_CHECK_EQ(Run("zero-or-one(())"), S("()"));
	KX_CHECK_EQ(Run("one-or-more(())"), S("FORG0004"));
	KX_CHECK_EQ(Run("exactly-one(())"), S("FORG0005"));
	KX_CHECK_EQ(Run("exactly-one(5)"), S("integer 5"));
	KX_CHECK_EQ(Run("count((1, (), 2))"), S("integer 2"));
	KX_CHECK_EQ(Run("deep-equal((1, 2), (1.0, 2e0))"), S("boolean true"));
	KX_CHECK_EQ(Run("deep-equal(1, 1, 'http://www.w3.org/2005/xpath-functions/collation/codepoint')"), S("boolean true"));
	KX_CHECK_EQ(Run("deep-equal(1, 1, 'http://example.com/c')"), S("FOCH0002"));
}

KX_TEST(fn_aggregates)
{
	KX_CHECK_EQ(Run("sum((1, 2, 3))"), S("integer 6"));
	KX_CHECK_EQ(Run("sum(())"), S("integer 0"));
	KX_CHECK_EQ(Run("sum((), ())"), S("()"));
	KX_CHECK_EQ(Run("sum((1, 2.5))"), S("decimal 3.5"));
	KX_CHECK_EQ(Run("sum((1, 1e0))"), S("double 2"));
	KX_CHECK_EQ(Run("sum(xs:untypedAtomic('2'))"), S("double 2"));
	KX_CHECK_EQ(Run("sum('a')"), S("FORG0006"));
	KX_CHECK_EQ(Run("avg((1, 2, 3, 4))"), S("decimal 2.5"));
	KX_CHECK_EQ(Run("avg((3, 4, 5))"), S("decimal 4"));
	KX_CHECK_EQ(Run("avg(())"), S("()"));
	KX_CHECK_EQ(Run("avg((1, xs:double('INF'), xs:double('-INF')))"), S("double NaN"));
	KX_CHECK_EQ(Run("avg(('a', 'b'))"), S("FORG0006"));
	KX_CHECK_EQ(Run("max((1, 2, 3))"), S("integer 3"));
	KX_CHECK_EQ(Run("max((3, 4.0, 5e0))"), S("double 5"));
	KX_CHECK_EQ(Run("max((5, 5.0e0))"), S("double 5"));
	// The item of the converted sequence: integer and decimal share a primitive type, so nothing is cast.
	KX_CHECK_EQ(Run("min((3, 4.0))"), S("integer 3"));
	KX_CHECK_EQ(Run("max((3, 4.0))"), S("decimal 4"));
	KX_CHECK_EQ(Run("min(('b', 'a'))"), S("string \"a\""));
	KX_CHECK_EQ(Run("max(())"), S("()"));
	KX_CHECK_EQ(Run("max((1, 'a'))"), S("FORG0006"));
	KX_CHECK_EQ(Run("max((1, xs:double('NaN')))"), S("double NaN"));
	KX_CHECK_EQ(Run("min((xs:float('NaN'), 1))"), S("float NaN"));
	KX_CHECK_EQ(Run("max((true(), false()))"), S("boolean true"));
	KX_CHECK_EQ(Run("max(xs:untypedAtomic('7'))"), S("double 7"));
	// Mixed string and URI values: only the URIs are converted (qt3 fn-max-18, fn-min-18).
	KX_CHECK_EQ(Run("max((xs:token('zither'), xs:anyURI('http://b.com')))"), S("token \"zither\""));
	KX_CHECK_EQ(Run("min((xs:token('http'), xs:anyURI('http://b.com')))"), S("token \"http\""));
	KX_CHECK_EQ(Run("max((xs:anyURI('http://b.com'), 'a'))"), S("string \"http://b.com\""));
	KX_CHECK_EQ(Run("max((xs:float(1), 2.5))"), S("float 2.5"));
}

KX_TEST(fn_numeric)
{
	KX_CHECK_EQ(Run("abs(-1.5)"), S("decimal 1.5"));
	KX_CHECK_EQ(Run("abs(xs:byte(-3))"), S("integer 3"));
	KX_CHECK_EQ(Run("ceiling(10.5)"), S("decimal 11"));
	KX_CHECK_EQ(Run("ceiling(-10.5)"), S("decimal -10"));
	KX_CHECK_EQ(Run("floor(-10.5)"), S("decimal -11"));
	KX_CHECK_EQ(Run("floor(-0.5e0)"), S("double -1"));
	KX_CHECK_EQ(Run("ceiling(-0.5e0)"), S("double -0"));
	KX_CHECK_EQ(Run("round(2.5)"), S("decimal 3"));
	KX_CHECK_EQ(Run("round(2.4999)"), S("decimal 2"));
	KX_CHECK_EQ(Run("round(-2.5)"), S("decimal -2"));
	KX_CHECK_EQ(Run("round(1.125, 2)"), S("decimal 1.13"));
	KX_CHECK_EQ(Run("round(8452, -2)"), S("integer 8500"));
	KX_CHECK_EQ(Run("round(3.1415e0, 2)"), S("double 3.14"));
	KX_CHECK_EQ(Run("round(35.425e0, 2)"), S("double 35.42"));
	KX_CHECK_EQ(Run("round(-0.4e0)"), S("double -0"));
	KX_CHECK_EQ(Run("round-half-to-even(0.5)"), S("decimal 0"));
	KX_CHECK_EQ(Run("round-half-to-even(1.5)"), S("decimal 2"));
	KX_CHECK_EQ(Run("round-half-to-even(2.5)"), S("decimal 2"));
	KX_CHECK_EQ(Run("round-half-to-even(3.567812e+3, 2)"), S("double 3567.81"));
	KX_CHECK_EQ(Run("round-half-to-even(4.7564e-3, 2)"), S("double 0"));
	KX_CHECK_EQ(Run("round-half-to-even(35612.25, -2)"), S("decimal 35600"));
	KX_CHECK_EQ(Run("number('12')"), S("double 12"));
	KX_CHECK_EQ(Run("number('x')"), S("double NaN"));
	KX_CHECK_EQ(Run("number(())"), S("double NaN"));
	KX_CHECK_EQ(Run("number(true())"), S("double 1"));
	KX_CHECK_EQ(Run("abs(xs:untypedAtomic('-2'))"), S("double 2"));
	KX_CHECK_EQ(Run("abs('-2')"), S("XPTY0004"));
	KX_CHECK_EQ(Run("abs(())"), S("()"));
	KX_CHECK_EQ(RunOn("<a>4</a>", "number()"), S("double 4"));
}

KX_TEST(fn_focus_errors_trace)
{
	KX_CHECK_EQ(Run("(5, 6, 7)[last()]"), S("integer 7"));
	KX_CHECK_EQ(Run("(5, 6, 7)[position() = 2]"), S("integer 6"));
	KX_CHECK_EQ(Run("(5, 6, 7)[position() > 1][1]"), S("integer 6"));
	KX_CHECK_EQ(Run("position()"), S("XPDY0002"));
	KX_CHECK_EQ(Run("last()"), S("XPDY0002"));
	KX_CHECK_EQ(Run("error()"), S("FOER0000"));
	KX_CHECK_EQ(Run("error((), 'm')"), S("FOER0000"));
	KX_CHECK_EQ(Run("error(xs:QName('err:XPTY0004'))"), S("XPTY0004"));
	KX_CHECK_EQ(Run("error(xs:QName('xs:oops'), 'm', 1)"), S("oops"));
	std::vector<std::string> traced;
	EvalSetup setup;
	setup.trace = [&](const std::string& line) { traced.push_back(line); };
	KX_CHECK_EQ(Run("trace(1, 'x')", setup), S("integer 1"));
	KX_CHECK_EQ(traced.size(), size_t(1));
	KX_CHECK_EQ(Run("trace((1, 2))"), S("integer 1, integer 2"));
	KX_CHECK_EQ(Run("string(12)"), S("string \"12\""));
	KX_CHECK_EQ(Run("string(())"), S("string \"\""));
	KX_CHECK_EQ(Run("string()"), S("XPDY0002"));
	KX_CHECK_EQ(Run("(1, 2) ! string()"), S("string \"1\", string \"2\""));
	KX_CHECK_EQ(Run("data((1, 'a'))"), S("integer 1, string \"a\""));
	KX_CHECK_EQ(RunOn("<a>7</a>", "data(.)"), S("untypedAtomic \"7\""));
	KX_CHECK_EQ(RunOn("<a>7</a>", "string()"), S("string \"7\""));
	KX_CHECK_EQ(Run("default-collation()"), S("string \"http://www.w3.org/2005/xpath-functions/collation/codepoint\""));
	KX_CHECK_EQ(Run("default-language()"), S("language \"en\""));
	KX_CHECK_EQ(Run("static-base-uri()"), S("()"));
}

KX_TEST(fn_constructors)
{
	KX_CHECK_EQ(Run("xs:integer('12')"), S("integer 12"));
	KX_CHECK_EQ(Run("xs:integer(' 12 ')"), S("integer 12"));
	KX_CHECK_EQ(Run("xs:untypedAtomic(1)"), S("untypedAtomic \"1\""));
	KX_CHECK_EQ(Run("xs:byte(300)"), S("FORG0001"));
	KX_CHECK_EQ(Run("xs:string(())"), S("()"));
	KX_CHECK_EQ(Run("xs:double('INF')"), S("double INF"));
	KX_CHECK_EQ(Run("xs:boolean('1')"), S("boolean true"));
	KX_CHECK_EQ(Run("xs:anyAtomicType(1)"), S("XPST0017"));
	KX_CHECK_EQ(Run("xs:QName('xs:a')"), S("QName {http://www.w3.org/2001/XMLSchema}xs:a"));
	KX_CHECK_EQ(Run("xs:numeric('1')"), S("double 1"));
	KX_CHECK_EQ(Run("xs:numeric(1)"), S("integer 1"));
	KX_CHECK_EQ(Run("xs:error('x')"), S("FORG0001"));
	KX_CHECK_EQ(Run("xs:error(())"), S("()"));
	KX_CHECK_EQ(RunOn("<a>5</a>", "xs:integer(.) + 1"), S("integer 6"));
}
