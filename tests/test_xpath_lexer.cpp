#include "Test.h"

#include "core/Error.h"
#include "xpath/Lexer.h"

#include <string>

namespace
{

// The tokens as "K:text" separated by spaces (End left out). K: N name, B braced name ({uri}local), W wildcard,
// I integer, D decimal, F double, T string (its value), S symbol.
std::string Dump(const std::string& expression)
{
	using kx::xpath::TokenKind;
	std::string out;
	for (const kx::xpath::Token& t : kx::xpath::Tokenize(expression))
	{
		std::string s;
		switch (t.kind)
		{
		case TokenKind::End:
			continue;
		case TokenKind::Name:
			s = "N:" + t.text;
			break;
		case TokenKind::BracedName:
			s = "B:{" + t.uri + "}" + t.local;
			break;
		case TokenKind::Wildcard:
			s = "W:" + t.text;
			break;
		case TokenKind::Integer:
			s = "I:" + t.text;
			break;
		case TokenKind::Decimal:
			s = "D:" + t.text;
			break;
		case TokenKind::Double:
			s = "F:" + t.text;
			break;
		case TokenKind::String:
			s = "T:" + t.text;
			break;
		case TokenKind::Symbol:
			s = "S:" + t.text;
			break;
		}
		out += (out.empty() ? "" : " ") + s;
	}
	return out;
}

// "<code> <line>:<column>" of the error, or "ok".
std::string Error(const std::string& expression)
{
	try
	{
		kx::xpath::Tokenize(expression);
	}
	catch (const kx::XPathError& e)
	{
		return e.code + " " + std::to_string(e.line) + ":" + std::to_string(e.column);
	}
	return "ok";
}

}	// namespace

KX_TEST(lexer_symbols_longest_match)
{
	KX_CHECK_EQ(Dump("a!=b"), std::string("N:a S:!= N:b"));
	KX_CHECK_EQ(Dump("a!b"), std::string("N:a S:! N:b"));
	KX_CHECK_EQ(Dump("//x"), std::string("S:// N:x"));
	KX_CHECK_EQ(Dump("$a:=1"), std::string("S:$ N:a S::= I:1"));
	KX_CHECK_EQ(Dump("f#2"), std::string("N:f S:# I:2"));
	KX_CHECK_EQ(Dump("x=>y()"), std::string("N:x S:=> N:y S:( S:)"));
	KX_CHECK_EQ(Dump("a<<b>>c<=d>=e||f|g"), std::string("N:a S:<< N:b S:>> N:c S:<= N:d S:>= N:e S:|| N:f S:| N:g"));
	KX_CHECK_EQ(Dump("child::a/..[@b]"), std::string("N:child S::: N:a S:/ S:.. S:[ S:@ N:b S:]"));
	KX_CHECK_EQ(Dump("map{1:2}?*"), std::string("N:map S:{ I:1 S:: I:2 S:} S:? S:*"));
}

KX_TEST(lexer_names_and_wildcards)
{
	KX_CHECK_EQ(Dump("a-b"), std::string("N:a-b"));
	KX_CHECK_EQ(Dump("a - b"), std::string("N:a S:- N:b"));
	KX_CHECK_EQ(Dump("a -1"), std::string("N:a S:- I:1"));
	KX_CHECK_EQ(Dump("fn:concat"), std::string("N:fn:concat"));
	KX_CHECK_EQ(Dump("p:*"), std::string("W:p:*"));
	KX_CHECK_EQ(Dump("*:l"), std::string("W:*:l"));
	KX_CHECK_EQ(Dump("2 * 3"), std::string("I:2 S:* I:3"));
	KX_CHECK_EQ(Dump("Q{urn:x}l"), std::string("B:{urn:x}l"));
	KX_CHECK_EQ(Dump("Q{}l"), std::string("B:{}l"));
	KX_CHECK_EQ(Dump("Q{ urn:x  y }*"), std::string("W:Q{urn:x y}*"));
	KX_CHECK_EQ(Dump("Q {x}"), std::string("N:Q S:{ N:x S:}"));
	KX_CHECK_EQ(Dump("map{a:b}"), std::string("N:map S:{ N:a:b S:}"));	// the longest match makes a:b one name
	const std::vector<kx::xpath::Token> t = kx::xpath::Tokenize("p:l");
	KX_CHECK_EQ(t[0].prefix, std::string("p"));
	KX_CHECK_EQ(t[0].local, std::string("l"));
}

KX_TEST(lexer_numbers)
{
	KX_CHECK_EQ(Dump("1"), std::string("I:1"));
	KX_CHECK_EQ(Dump("1.5"), std::string("D:1.5"));
	KX_CHECK_EQ(Dump(".5"), std::string("D:.5"));
	KX_CHECK_EQ(Dump("1."), std::string("D:1."));
	KX_CHECK_EQ(Dump("1e3"), std::string("F:1e3"));
	KX_CHECK_EQ(Dump("1.5E-2"), std::string("F:1.5E-2"));
	KX_CHECK_EQ(Dump(".5e+1"), std::string("F:.5e+1"));
	KX_CHECK_EQ(Dump("1.e3"), std::string("F:1.e3"));
	KX_CHECK_EQ(Dump("5-3"), std::string("I:5 S:- I:3"));
	KX_CHECK_EQ(Dump("."), std::string("S:."));
}

KX_TEST(lexer_number_needs_a_separator)
{
	KX_CHECK_EQ(Error("10div 3"), std::string("XPST0003 1:1"));
	KX_CHECK_EQ(Error("1e"), std::string("XPST0003 1:1"));
	KX_CHECK_EQ(Error("1.2.3"), std::string("XPST0003 1:1"));
	KX_CHECK_EQ(Error("1.."), std::string("XPST0003 1:1"));
	KX_CHECK_EQ(Error("10 div 3"), std::string("ok"));
}

KX_TEST(lexer_strings)
{
	KX_CHECK_EQ(Dump("'it''s'"), std::string("T:it's"));
	KX_CHECK_EQ(Dump("\"a\"\"b\""), std::string("T:a\"b"));
	KX_CHECK_EQ(Dump("'a\"b'"), std::string("T:a\"b"));
	KX_CHECK_EQ(Dump("''"), std::string("T:"));
	KX_CHECK_EQ(Dump("'\xE6\x97\xA5\xE6\x9C\xAC (: not a comment :)'"), std::string("T:\xE6\x97\xA5\xE6\x9C\xAC (: not a comment :)"));
}

KX_TEST(lexer_comments_nest)
{
	KX_CHECK_EQ(Dump("1 (: a (: b :) c :) + 2"), std::string("I:1 S:+ I:2"));
	KX_CHECK_EQ(Dump("(::)1"), std::string("I:1"));
	KX_CHECK_EQ(Dump("( 1 )"), std::string("S:( I:1 S:)"));
}

KX_TEST(lexer_errors_with_positions)
{
	KX_CHECK_EQ(Error("'abc"), std::string("XPST0003 1:1"));
	KX_CHECK_EQ(Error("1 (: x (: y :)"), std::string("XPST0003 1:3"));
	KX_CHECK_EQ(Error("Q{abc"), std::string("XPST0003 1:1"));
	KX_CHECK_EQ(Error("Q{a{b}c"), std::string("XPST0003 1:4"));
	KX_CHECK_EQ(Error("Q{a}"), std::string("XPST0003 1:5"));
	KX_CHECK_EQ(Error("1 +\n  'x"), std::string("XPST0003 2:3"));
	KX_CHECK_EQ(Error("1 +\r\n'x"), std::string("XPST0003 2:1"));
	KX_CHECK_EQ(Error("1 + ^"), std::string("XPST0003 1:5"));
}

KX_TEST(lexer_japanese_names_columns)
{
	const std::vector<kx::xpath::Token> t = kx::xpath::Tokenize("\xE6\x97\xA5\xE6\x9C\xAC + x");
	KX_CHECK_EQ(t.size(), size_t(4));	// with End
	KX_CHECK_EQ(t[0].text, std::string("\xE6\x97\xA5\xE6\x9C\xAC"));
	KX_CHECK_EQ(t[1].column, uint32_t(4));
	KX_CHECK_EQ(t[2].column, uint32_t(6));
	KX_CHECK_EQ(t[2].offset, size_t(9));
	KX_CHECK(t[3].kind == kx::xpath::TokenKind::End);
	KX_CHECK_EQ(t[3].column, uint32_t(7));
}

KX_TEST(lexer_xpath_error_describe)
{
	const kx::XPathError e("XPST0003", "unexpected ')'", 2, 5);
	KX_CHECK_EQ(e.Describe(), std::string("2:5: XPST0003: unexpected ')'"));
	const kx::XPathError d("FOAR0001", "division by zero", 0, 0);
	KX_CHECK_EQ(d.Describe(), std::string("FOAR0001: division by zero"));
}
