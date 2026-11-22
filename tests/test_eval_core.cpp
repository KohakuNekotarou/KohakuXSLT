#include "Test.h"
#include "XPathHelpers.h"

#include "host/Thread.h"
#include "xpath/Parser.h"

#include <string>
#include <utility>

namespace
{

using kxtest::ErrorAt;
using kxtest::EvalSetup;
using kxtest::Repeat;
using kxtest::Run;
using kxtest::RunOn;
using S = std::string;

}	// namespace

KX_TEST(eval_literals)
{
	KX_CHECK_EQ(Run("42"), S("integer 42"));
	KX_CHECK_EQ(Run("4.20"), S("decimal 4.2"));
	KX_CHECK_EQ(Run("1e3"), S("double 1000"));
	KX_CHECK_EQ(Run("'it''s'"), S("string \"it's\""));
	KX_CHECK_EQ(Run("\"a\"\"b\""), S("string \"a\"b\""));
	KX_CHECK_EQ(Run("()"), S("()"));
	KX_CHECK_EQ(Run("(1, (), (2, 3))"), S("integer 1, integer 2, integer 3"));
}

KX_TEST(eval_arithmetic)
{
	KX_CHECK_EQ(Run("1 + 2 * 3"), S("integer 7"));
	KX_CHECK_EQ(Run("7 div 2"), S("decimal 3.5"));
	KX_CHECK_EQ(Run("-(3)"), S("integer -3"));
	KX_CHECK_EQ(Run("1 - - 1"), S("integer 2"));
	KX_CHECK_EQ(Run("() + 1"), S("()"));
	KX_CHECK_EQ(Run("1 * ()"), S("()"));
	KX_CHECK_EQ(Run("-()"), S("()"));
	KX_CHECK_EQ(Run("(1, 2) + 1"), S("XPTY0004"));
	KX_CHECK_EQ(Run("'a' + 1"), S("XPTY0004"));
	KX_CHECK_EQ(Run("1 div 0"), S("FOAR0001"));
	KX_CHECK_EQ(Run("10 idiv 3 mod 2"), S("integer 1"));
	KX_CHECK_EQ(Run("1.5 + 1e0"), S("double 2.5"));
}

KX_TEST(eval_comparisons)
{
	KX_CHECK_EQ(Run("1 = (2, 1)"), S("boolean true"));
	KX_CHECK_EQ(Run("(1, 2) != (1, 2)"), S("boolean true"));
	KX_CHECK_EQ(Run("() = ()"), S("boolean false"));
	KX_CHECK_EQ(Run("1 eq 1.0"), S("boolean true"));
	KX_CHECK_EQ(Run("() eq 1"), S("()"));
	KX_CHECK_EQ(Run("(1, 2) eq 1"), S("XPTY0004"));
	KX_CHECK_EQ(Run("'a' < 'b'"), S("boolean true"));
	KX_CHECK_EQ(Run("1 = 'a'"), S("XPTY0004"));
	KX_CHECK_EQ(Run("2 >= 1 and 1 le 1"), S("boolean true"));
}

KX_TEST(eval_logic_and_conditionals)
{
	KX_CHECK_EQ(Run("1 and 0"), S("boolean false"));
	KX_CHECK_EQ(Run("() or 'x'"), S("boolean true"));
	KX_CHECK_EQ(Run("if (()) then 1 else 2"), S("integer 2"));
	KX_CHECK_EQ(Run("if ('a') then 1 else 2"), S("integer 1"));
	KX_CHECK_EQ(Run("(1, 2) or 1"), S("FORG0006"));
	// Left to right, and no further than the answer needs.
	KX_CHECK_EQ(Run("1 = 1 or 1 div 0"), S("boolean true"));
	KX_CHECK_EQ(Run("1 = 2 and 1 div 0"), S("boolean false"));
}

KX_TEST(eval_bindings)
{
	KX_CHECK_EQ(Run("for $x in (1, 2, 3) return $x * $x"), S("integer 1, integer 4, integer 9"));
	KX_CHECK_EQ(Run("for $x in (1, 2), $y in (10, 20) return $x + $y"), S("integer 11, integer 21, integer 12, integer 22"));
	KX_CHECK_EQ(Run("let $a := 2, $b := $a + 1 return $b"), S("integer 3"));
	KX_CHECK_EQ(Run("let $x := 1 return let $x := $x + 1 return $x"), S("integer 2"));
	KX_CHECK_EQ(Run("some $x in (1, 2) satisfies $x = 2"), S("boolean true"));
	KX_CHECK_EQ(Run("every $x in (1, 2) satisfies $x = 2"), S("boolean false"));
	KX_CHECK_EQ(Run("every $x in () satisfies $x = 1"), S("boolean true"));
	KX_CHECK_EQ(Run("some $x in (1, 2), $y in (2, 3) satisfies $x = $y"), S("boolean true"));
	KX_CHECK_EQ(Run("for $x in () return $x"), S("()"));
}

KX_TEST(eval_range_concat_map_filter)
{
	KX_CHECK_EQ(Run("1 to 3"), S("integer 1, integer 2, integer 3"));
	KX_CHECK_EQ(Run("3 to 1"), S("()"));
	KX_CHECK_EQ(Run("() to 3"), S("()"));
	KX_CHECK_EQ(Run("2 to 2"), S("integer 2"));
	KX_CHECK_EQ(Run("1.5 to 3"), S("XPTY0004"));
	KX_CHECK_EQ(Run("'a' || 1 || ()"), S("string \"a1\""));
	KX_CHECK_EQ(Run("(1, 2) || 'a'"), S("XPTY0004"));
	KX_CHECK_EQ(Run("(1, 2, 3) ! (. * 2)"), S("integer 2, integer 4, integer 6"));
	KX_CHECK_EQ(Run("(5, 6, 7)[2]"), S("integer 6"));
	KX_CHECK_EQ(Run("(5, 6, 7)[. > 5]"), S("integer 6, integer 7"));
	KX_CHECK_EQ(Run("(1 to 10)[. mod 2 = 0][2]"), S("integer 4"));
	KX_CHECK_EQ(Run("(1, 2)[1.5]"), S("()"));
	KX_CHECK_EQ(Run("(1, 2)[2.0]"), S("integer 2"));
	KX_CHECK_EQ(Run("(1, 2, 3)[(1, 2)]"), S("FORG0006"));
}

KX_TEST(eval_static_errors)
{
	KX_CHECK_EQ(Run("$undeclared"), S("XPST0008"));
	KX_CHECK_EQ(Run("for $x in 1 return $y"), S("XPST0008"));
	KX_CHECK_EQ(Run("$p:v"), S("XPST0081"));
	KX_CHECK_EQ(Run("$Q{http://www.w3.org/2000/xmlns/}a"), S("XQST0070"));
	KX_CHECK_EQ(Run("map { 1: 2 }"), S("KXNI0001"));
	KX_CHECK_EQ(Run("function($x) { $x }"), S("KXNI0001"));
	KX_CHECK_EQ(Run("[1, 2]"), S("KXNI0001"));
	// An operator's error is placed at the operator.
	KX_CHECK_EQ(ErrorAt("1 +\n (2 div 0)"), S("FOAR0001 at 2:5"));
	KX_CHECK_EQ(ErrorAt("1 + $nope"), S("XPST0008 at 1:5"));
}

KX_TEST(eval_no_focus)
{
	KX_CHECK_EQ(Run("."), S("XPDY0002"));
	KX_CHECK_EQ(RunOn("<r/>", "."), S("document"));
	KX_CHECK_EQ(Run("(1, 2) ! ."), S("integer 1, integer 2"));
}

KX_TEST(eval_limits)
{
	EvalSetup length;
	length.limits.maxSequenceLength = 1000;
	KX_CHECK_EQ(Run("1 to 2000", length), S("KXLM0001"));
	KX_CHECK_EQ(Run("for $i in 1 to 100 return 1 to 100", length), S("KXLM0001"));
	EvalSetup time;
	time.limits.timeLimitMs = 50;
	KX_CHECK_EQ(Run("for $a in 1 to 3000, $b in 1 to 3000 return ()", time), S("KXLM0002"));
	EvalSetup cancelled;
	cancelled.cancelled = true;
	KX_CHECK_EQ(Run("1 to 10", cancelled), S("KXLM0002"));
}

KX_TEST(eval_deep_nesting)
{
	// At the parser's nesting limit, evaluated on half of the usual 1MB stack.
	const size_t n = kx::xpath::kMaxNesting - 1;
	const std::pair<std::string, std::string> forms[] = {
		{Repeat("if (0) then 0 else ", n - 1) + "1", "integer 1"},
		{Repeat("let $a := 1 return ", n - 1) + "$a", "integer 1"},
		{Repeat("1 + (", n - 1) + "1" + Repeat(")", n - 1), "integer " + std::to_string(n)},
		{Repeat("(1, ", n - 1) + "1" + Repeat(")", n - 1) + "[1]", "integer 1"},
	};
	for (const auto& form : forms)
	{
		std::string result;
		kx::host::RunWithStack(512 * 1024, [&]() { result = Run(form.first); });
		KX_CHECK_EQ(result, form.second);
	}
}
