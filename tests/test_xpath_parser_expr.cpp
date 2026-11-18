#include "Test.h"

#include "core/Error.h"
#include "xpath/Parser.h"

#include <process.h>
#include <windows.h>

#include <string>

namespace
{

// Runs work on a thread whose stack is only stackBytes; work must not throw. (Running out of that stack
// ends the whole test run, which is the failure such a test reports.)
template <typename Work>
bool OnSmallStack(size_t stackBytes, Work work)
{
	struct Box
	{
		Work* work;
	};
	Box box{&work};
	const auto entry = [](void* p) -> unsigned {
		(*static_cast<Box*>(p)->work)();
		return 0;
	};
	const uintptr_t thread =
		_beginthreadex(nullptr, static_cast<unsigned>(stackBytes), entry, &box, STACK_SIZE_PARAM_IS_A_RESERVATION, nullptr);
	if (thread == 0)
		return false;
	WaitForSingleObject(reinterpret_cast<HANDLE>(thread), INFINITE);
	CloseHandle(reinterpret_cast<HANDLE>(thread));
	return true;
}

std::string Dump(const std::string& expression)
{
	return kx::xpath::DumpAst(*kx::xpath::ParseXPath(expression));
}

// "<code> <line>:<column>" of the error, or "ok".
std::string Error(const std::string& expression)
{
	try
	{
		kx::xpath::ParseXPath(expression);
	}
	catch (const kx::XPathError& e)
	{
		return e.code + " " + std::to_string(e.line) + ":" + std::to_string(e.column);
	}
	return "ok";
}

std::string Repeat(const std::string& s, size_t n)
{
	std::string out;
	out.reserve(s.size() * n);
	for (size_t i = 0; i < n; ++i)
		out += s;
	return out;
}

}	// namespace

KX_TEST(parse_literals_and_primaries)
{
	KX_CHECK_EQ(Dump("1"), std::string("(integer 1)"));
	KX_CHECK_EQ(Dump("1.5"), std::string("(decimal 1.5)"));
	KX_CHECK_EQ(Dump("1e3"), std::string("(double 1e3)"));
	KX_CHECK_EQ(Dump("'a\"b'"), std::string("(string \"a\\\"b\")"));
	KX_CHECK_EQ(Dump("$x"), std::string("(var x)"));
	KX_CHECK_EQ(Dump("$ p:x"), std::string("(var p:x)"));
	KX_CHECK_EQ(Dump("."), std::string("(context)"));
	KX_CHECK_EQ(Dump("()"), std::string("(empty)"));
	KX_CHECK_EQ(Dump("(1)"), std::string("(integer 1)"));
}

KX_TEST(parse_precedence)
{
	KX_CHECK_EQ(Dump("1+2*3"), std::string("(additive (integer 1) + (multiplicative (integer 2) * (integer 3)))"));
	KX_CHECK_EQ(Dump("1-2+3"), std::string("(additive (integer 1) - (integer 2) + (integer 3))"));
	KX_CHECK_EQ(Dump("1 - (2 + 3)"), std::string("(additive (integer 1) - (additive (integer 2) + (integer 3)))"));
	KX_CHECK_EQ(Dump("(1 - 2) + 3"), std::string("(additive (additive (integer 1) - (integer 2)) + (integer 3))"));
	KX_CHECK_EQ(Dump("(1 + 2) * 3"), std::string("(multiplicative (additive (integer 1) + (integer 2)) * (integer 3))"));
	KX_CHECK_EQ(Dump("2 * 3 div 4 idiv 5 mod 6"),
				std::string("(multiplicative (integer 2) * (integer 3) div (integer 4) idiv (integer 5) mod (integer 6))"));
	KX_CHECK_EQ(Dump("-1 to 3"), std::string("(range (minus (integer 1)) (integer 3))"));
	KX_CHECK_EQ(Dump("- - 1"), std::string("(plus (integer 1))"));
	KX_CHECK_EQ(Dump("- - -1"), std::string("(minus (integer 1))"));
	KX_CHECK_EQ(Dump("-$a!b"), std::string("(minus (simple-map (var a) (step child::b)))"));
	KX_CHECK_EQ(Dump("a or b and c"), std::string("(or (step child::a) (and (step child::b) (step child::c)))"));
	KX_CHECK_EQ(Dump("a or b or c"), std::string("(or (step child::a) (step child::b) (step child::c))"));
	KX_CHECK_EQ(Dump("1 || 2 || 3"), std::string("(concat (integer 1) (integer 2) (integer 3))"));
	KX_CHECK_EQ(Dump("1 = 2 and 3 eq 4"), std::string("(and (= (integer 1) (integer 2)) (eq (integer 3) (integer 4)))"));
	KX_CHECK_EQ(Dump("1 + 2 != 3"), std::string("(!= (additive (integer 1) + (integer 2)) (integer 3))"));
	KX_CHECK_EQ(Dump("$a is $b"), std::string("(is (var a) (var b))"));
	KX_CHECK_EQ(Dump("$a << $b"), std::string("(<< (var a) (var b))"));
	KX_CHECK_EQ(Dump("a | b union c"), std::string("(union (step child::a) (step child::b) (step child::c))"));
	KX_CHECK_EQ(Dump("a intersect b except c"),
				std::string("(intersect-except (step child::a) intersect (step child::b) except (step child::c))"));
	KX_CHECK_EQ(Dump("1, 2"), std::string("(sequence (integer 1) (integer 2))"));
	KX_CHECK_EQ(Dump("(1, 2), 3"), std::string("(sequence (sequence (integer 1) (integer 2)) (integer 3))"));
	KX_CHECK_EQ(Dump("$x instance of xs:integer"), std::string("(instance-of (var x) xs:integer)"));
	KX_CHECK_EQ(Dump("$x instance of xs:integer?"), std::string("(instance-of (var x) xs:integer?)"));
	KX_CHECK_EQ(Dump("$x treat as item()*"), std::string("(treat-as (var x) item()*)"));
	KX_CHECK_EQ(Dump("() instance of empty-sequence()"), std::string("(instance-of (empty) empty-sequence())"));
	KX_CHECK_EQ(Dump("$x cast as xs:int castable as xs:string"), std::string("(castable-as (cast-as (var x) xs:int) xs:string)"));
	KX_CHECK_EQ(Dump("$x cast as xs:int? + 1"), std::string("(additive (cast-as (var x) xs:int?) + (integer 1))"));
	KX_CHECK_EQ(Dump("1 + $x cast as xs:int"), std::string("(additive (integer 1) + (cast-as (var x) xs:int))"));
	// An occurrence indicator binds to the sequence type (XPath 3.1 A.1.2, occurrence-indicators).
	KX_CHECK_EQ(Dump("4 treat as item() + - 5"), std::string("(additive (treat-as (integer 4) item()+) - (integer 5))"));
}

KX_TEST(parse_comparisons_do_not_chain)
{
	KX_CHECK_EQ(Error("1 = 2 = 3"), std::string("XPST0003 1:7"));
	KX_CHECK_EQ(Error("1 eq 2 lt 3"), std::string("XPST0003 1:8"));
	KX_CHECK_EQ(Error("1 to 2 to 3"), std::string("XPST0003 1:8"));
	KX_CHECK_EQ(Error("$x cast as xs:int cast as xs:int"), std::string("XPST0003 1:19"));
	KX_CHECK_EQ(Error("$x instance of xs:int treat as xs:int"), std::string("XPST0003 1:23"));
	KX_CHECK_EQ(Error("1 + $x castable as xs:int cast as xs:string"), std::string("XPST0003 1:27"));
}

KX_TEST(parse_flwor_like)
{
	KX_CHECK_EQ(Dump("for $a in 1 to 3, $b in 4 return $a+$b"),
				std::string("(for a (range (integer 1) (integer 3)) (for b (integer 4) (additive (var a) + (var b))))"));
	KX_CHECK_EQ(Dump("for $a in 1 return $a, 2"), std::string("(sequence (for a (integer 1) (var a)) (integer 2))"));
	KX_CHECK_EQ(Dump("let $x := 1 return $x"), std::string("(let x (integer 1) (var x))"));
	KX_CHECK_EQ(Dump("let $x := 1, $y := 2 return $x"), std::string("(let x (integer 1) (let y (integer 2) (var x)))"));
	KX_CHECK_EQ(Dump("some $x in (1,2) satisfies $x gt 1"),
				std::string("(some x (sequence (integer 1) (integer 2)) (gt (var x) (integer 1)))"));
	KX_CHECK_EQ(Dump("every $x in 1, $y in 2 satisfies $x"), std::string("(every x (integer 1) (every y (integer 2) (var x)))"));
	KX_CHECK_EQ(Dump("if (1) then 2 else 3"), std::string("(if (integer 1) (integer 2) (integer 3))"));
	KX_CHECK_EQ(Dump("if (1, 2) then 3 else if (4) then 5 else 6"),
				std::string("(if (sequence (integer 1) (integer 2)) (integer 3) (if (integer 4) (integer 5) (integer 6)))"));
	KX_CHECK_EQ(Error("if (1) then 2"), std::string("XPST0003 1:14"));
	KX_CHECK_EQ(Error("for $a in 1, 2 return 3"), std::string("XPST0003 1:14"));
	KX_CHECK_EQ(Error("let $x = 1 return $x"), std::string("XPST0003 1:8"));
}

KX_TEST(parse_names_as_names)
{
	KX_CHECK_EQ(Dump("div div div"), std::string("(multiplicative (step child::div) div (step child::div))"));
	KX_CHECK_EQ(Dump("and and and"), std::string("(and (step child::and) (step child::and))"));
	KX_CHECK_EQ(Dump("to to to"), std::string("(range (step child::to) (step child::to))"));
	KX_CHECK_EQ(Dump("if/x"), std::string("(path (step child::if) (step child::x))"));
	KX_CHECK_EQ(Dump("for"), std::string("(step child::for)"));
	KX_CHECK_EQ(Dump("for[1]"), std::string("(step child::for (predicate (integer 1)))"));
	KX_CHECK_EQ(Dump("return"), std::string("(step child::return)"));
	KX_CHECK_EQ(Dump("map"), std::string("(step child::map)"));
	KX_CHECK_EQ(Dump("function"), std::string("(step child::function)"));
	KX_CHECK_EQ(Dump("a/b/c"), std::string("(path (step child::a) (step child::b) (step child::c))"));
	KX_CHECK_EQ(Dump("$x/a[1][2]"), std::string("(path (var x) (step child::a (predicate (integer 1)) (predicate (integer 2))))"));
	KX_CHECK_EQ(Dump("Q{urn:x}a"), std::string("(step child::Q{urn:x}a)"));
}

KX_TEST(parse_functions)
{
	KX_CHECK_EQ(Dump("f()"), std::string("(call f)"));
	KX_CHECK_EQ(Dump("f(1, ?)"), std::string("(call f (integer 1) (placeholder))"));
	KX_CHECK_EQ(Dump("f(?a)"), std::string("(call f (unary-lookup a))"));
	KX_CHECK_EQ(Dump("fn:concat#3"), std::string("(ref fn:concat 3)"));
	KX_CHECK_EQ(Dump("Q{http://www.w3.org/2005/xpath-functions}concat('a')"),
				std::string("(call Q{http://www.w3.org/2005/xpath-functions}concat (string \"a\"))"));
	KX_CHECK_EQ(Dump("function($a as xs:integer) as xs:integer { $a + 1 }"),
				std::string("(function (param a xs:integer) (as xs:integer) (additive (var a) + (integer 1)))"));
	KX_CHECK_EQ(Dump("function() {}"), std::string("(function (empty))"));
	KX_CHECK_EQ(Dump("function($a, $b) { $a }"), std::string("(function (param a) (param b) (var a))"));
	KX_CHECK_EQ(Dump("$f(2)"), std::string("(postfix (var f) (arguments (integer 2)))"));
	KX_CHECK_EQ(Dump("$f(2)(3)[1]"), std::string("(postfix (var f) (arguments (integer 2)) (arguments (integer 3)) (predicate (integer 1)))"));
	KX_CHECK_EQ(Dump("1 => f(2)"), std::string("(arrow (integer 1) (call f (integer 2)))"));
	KX_CHECK_EQ(Dump("1 => f() => $g() => (h#1)()"),
				std::string("(arrow (integer 1) (call f) (dynamic-call (var g)) (dynamic-call (ref h 1)))"));
	KX_CHECK_EQ(Dump("-1 => abs()"), std::string("(arrow (minus (integer 1)) (call abs))"));
	KX_CHECK_EQ(Error("f(1,"), std::string("XPST0003 1:5"));
	KX_CHECK_EQ(Error("f#x"), std::string("XPST0003 1:3"));
}

KX_TEST(parse_maps_arrays_lookup)
{
	KX_CHECK_EQ(Dump("map { 'a': 1, 'b': (2, 3) }"),
				std::string("(map (entry (string \"a\") (integer 1)) (entry (string \"b\") (sequence (integer 2) (integer 3))))"));
	KX_CHECK_EQ(Dump("map {}"), std::string("(map)"));
	KX_CHECK_EQ(Dump("[1, (2, 3)]"), std::string("(square-array (integer 1) (sequence (integer 2) (integer 3)))"));
	KX_CHECK_EQ(Dump("[]"), std::string("(square-array)"));
	KX_CHECK_EQ(Dump("array { 1 to 3 }"), std::string("(curly-array (range (integer 1) (integer 3)))"));
	KX_CHECK_EQ(Dump("array {}"), std::string("(curly-array)"));
	KX_CHECK_EQ(Dump("$m?a"), std::string("(postfix (var m) (lookup a))"));
	KX_CHECK_EQ(Dump("$a?2"), std::string("(postfix (var a) (lookup 2))"));
	KX_CHECK_EQ(Dump("$a?*"), std::string("(postfix (var a) (lookup *))"));
	KX_CHECK_EQ(Dump("$a?(1+1)"), std::string("(postfix (var a) (lookup (additive (integer 1) + (integer 1))))"));
	KX_CHECK_EQ(Dump("x[?name = 1]"), std::string("(step child::x (predicate (= (unary-lookup name) (integer 1))))"));
	KX_CHECK_EQ(Dump("map{1:2}?1"), std::string("(postfix (map (entry (integer 1) (integer 2))) (lookup 1))"));
	// The longest match makes a:b one name, so the key has no ':' after it (XPath 3.1 section 3.11.1.1).
	KX_CHECK_EQ(Error("map{a:b}"), std::string("XPST0003 1:8"));
	KX_CHECK_EQ(Dump("map{a :b}"), std::string("(map (entry (step child::a) (step child::b)))"));
}

KX_TEST(parse_errors_with_positions)
{
	KX_CHECK_EQ(Error("1 +"), std::string("XPST0003 1:4"));
	KX_CHECK_EQ(Error("(1"), std::string("XPST0003 1:3"));
	KX_CHECK_EQ(Error("1 2"), std::string("XPST0003 1:3"));
	KX_CHECK_EQ(Error("1 +\n  )"), std::string("XPST0003 2:3"));
	KX_CHECK_EQ(Error(""), std::string("XPST0003 1:1"));
}

KX_TEST(parse_deep_nesting_is_refused_not_crashed)
{
	KX_CHECK_EQ(Error(Repeat("(", 5000) + "1" + Repeat(")", 5000)).substr(0, 8), std::string("XPST0003"));
	KX_CHECK_EQ(Error(Repeat("f(", 5000) + "1" + Repeat(")", 5000)).substr(0, 8), std::string("XPST0003"));
	KX_CHECK_EQ(Error(Repeat("[", 5000) + "1" + Repeat("]", 5000)).substr(0, 8), std::string("XPST0003"));
	KX_CHECK_EQ(Error(Repeat("if (1) then 1 else ", 5000) + "1").substr(0, 8), std::string("XPST0003"));
	KX_CHECK_EQ(Error(Repeat("for $a in 1 return ", 5000) + "1").substr(0, 8), std::string("XPST0003"));
	KX_CHECK_EQ(Error(Repeat("(", kx::xpath::kMaxNesting) + "1" + Repeat(")", kx::xpath::kMaxNesting)).substr(0, 8), std::string("XPST0003"));
}

KX_TEST(parse_nesting_at_the_limit_fits_in_half_a_megabyte)
{
	// Up to the limit it is read, in every form, on a thread with half of the usual 1MB stack.
	const size_t n = kx::xpath::kMaxNesting - 1;
	const std::string forms[] = {
		Repeat("(", n) + "1" + Repeat(")", n),
		Repeat("f(", n) + "1" + Repeat(")", n),
		Repeat("[", n) + "1" + Repeat("]", n),
		"a" + Repeat("[a", n - 1) + Repeat("]", n - 1),
		Repeat("map{1:", n) + "1" + Repeat("}", n),
		Repeat("$f(", n) + "1" + Repeat(")", n),
		Repeat("function(){", n) + "1" + Repeat("}", n),
		Repeat("if (1) then 1 else ", n - 1) + "1",
		Repeat("let $a := 1 return ", n - 1) + "1",
	};
	for (const std::string& form : forms)
	{
		std::string result;
		KX_CHECK(OnSmallStack(512 * 1024, [&]() { result = Error(form); }));
		KX_CHECK_EQ(result, std::string("ok"));
	}
}

KX_TEST(parse_long_chains_iterate)
{
	const size_t n = 100000;
	const std::unique_ptr<kx::xpath::Ast> sum = kx::xpath::ParseXPath("1" + Repeat("+1", n - 1));
	KX_CHECK_EQ(sum->children.size(), n);
	const std::unique_ptr<kx::xpath::Ast> mixed = kx::xpath::ParseXPath("1" + Repeat("+1-1", n / 2));
	KX_CHECK_EQ(mixed->children.size(), n + 1);
	const std::unique_ptr<kx::xpath::Ast> uni = kx::xpath::ParseXPath("a" + Repeat("|a", n - 1));
	KX_CHECK_EQ(uni->children.size(), n);
	const std::unique_ptr<kx::xpath::Ast> seq = kx::xpath::ParseXPath("1" + Repeat(",1", n - 1));
	KX_CHECK_EQ(seq->children.size(), n);
	const std::unique_ptr<kx::xpath::Ast> path = kx::xpath::ParseXPath("a" + Repeat("/a", n - 1));
	KX_CHECK_EQ(path->children.size(), n);
	const std::unique_ptr<kx::xpath::Ast> signs = kx::xpath::ParseXPath(Repeat("-", n) + "1");
	KX_CHECK_EQ(kx::xpath::DumpAst(*signs), std::string("(plus (integer 1))"));
	// "(additive (integer 1)" then " + (integer 1)" for each further term, then ")".
	KX_CHECK_EQ(kx::xpath::DumpAst(*sum).size(), size_t(14 * n + 8));
}
