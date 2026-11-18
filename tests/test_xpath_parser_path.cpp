#include "Test.h"

#include "core/Error.h"
#include "xpath/Parser.h"

#include <string>

namespace
{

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

}	// namespace

KX_TEST(parse_steps_and_abbreviations)
{
	KX_CHECK_EQ(Dump("a/b"), std::string("(path (step child::a) (step child::b))"));
	KX_CHECK_EQ(Dump("a//b"), std::string("(path (step child::a) (step descendant-or-self::node()) (step child::b))"));
	KX_CHECK_EQ(Dump("//c"), std::string("(path (root) (step descendant-or-self::node()) (step child::c))"));
	KX_CHECK_EQ(Dump("@x"), std::string("(step attribute::x)"));
	KX_CHECK_EQ(Dump("@*"), std::string("(step attribute::*)"));
	KX_CHECK_EQ(Dump("../y"), std::string("(path (step parent::node()) (step child::y))"));
	KX_CHECK_EQ(Dump("..[1]"), std::string("(step parent::node() (predicate (integer 1)))"));
	KX_CHECK_EQ(Dump(".//z"), std::string("(path (context) (step descendant-or-self::node()) (step child::z))"));
	KX_CHECK_EQ(Dump("$x//a"), std::string("(path (var x) (step descendant-or-self::node()) (step child::a))"));
	KX_CHECK_EQ(Dump("child::a/descendant-or-self::node()/b"),
				std::string("(path (step child::a) (step descendant-or-self::node()) (step child::b))"));
	KX_CHECK_EQ(Dump("ancestor-or-self::*[1]"), std::string("(step ancestor-or-self::* (predicate (integer 1)))"));
	KX_CHECK_EQ(Dump("following-sibling::p:*"), std::string("(step following-sibling::p:*)"));
	KX_CHECK_EQ(Dump("preceding::Q{u}*"), std::string("(step preceding::Q{u}*)"));
	KX_CHECK_EQ(Dump("self::*:l"), std::string("(step self::*:l)"));
	KX_CHECK_EQ(Dump("namespace::*"), std::string("(step namespace::*)"));
	KX_CHECK_EQ(Dump("descendant::a | ancestor::b | following::c | preceding-sibling::d | parent::e | attribute::f"),
				std::string("(union (step descendant::a) (step ancestor::b) (step following::c) (step preceding-sibling::d) "
							"(step parent::e) (step attribute::f))"));
	KX_CHECK_EQ(Dump("a/(b|c)"), std::string("(path (step child::a) (union (step child::b) (step child::c)))"));
	KX_CHECK_EQ(Error("bogus::a"), std::string("XPST0003 1:1"));
	KX_CHECK_EQ(Error("a//"), std::string("XPST0003 1:4"));
}

KX_TEST(parse_node_tests)
{
	KX_CHECK_EQ(Dump("node()"), std::string("(step child::node())"));
	KX_CHECK_EQ(Dump("text()"), std::string("(step child::text())"));
	KX_CHECK_EQ(Dump("comment()"), std::string("(step child::comment())"));
	KX_CHECK_EQ(Dump("processing-instruction()"), std::string("(step child::processing-instruction())"));
	KX_CHECK_EQ(Dump("processing-instruction(t)"), std::string("(step child::processing-instruction(t))"));
	KX_CHECK_EQ(Dump("processing-instruction('t')"), std::string("(step child::processing-instruction(t))"));
	KX_CHECK_EQ(Dump("element()"), std::string("(step child::element())"));
	KX_CHECK_EQ(Dump("element(*)"), std::string("(step child::element(*))"));
	KX_CHECK_EQ(Dump("element(a, xs:string)"), std::string("(step child::element(a, xs:string))"));
	KX_CHECK_EQ(Dump("element(*, xs:string?)"), std::string("(step child::element(*, xs:string?))"));
	KX_CHECK_EQ(Dump("schema-element(a)"), std::string("(step child::schema-element(a))"));
	KX_CHECK_EQ(Dump("document-node()"), std::string("(step child::document-node())"));
	KX_CHECK_EQ(Dump("document-node(element(r))"), std::string("(step child::document-node(element(r)))"));
	KX_CHECK_EQ(Dump("document-node(schema-element(r))"), std::string("(step child::document-node(schema-element(r)))"));
	// An attribute test means the attribute axis, a namespace-node test the namespace axis (XPath 3.1 section 3.3.5).
	KX_CHECK_EQ(Dump("attribute(*)"), std::string("(step attribute::attribute(*))"));
	KX_CHECK_EQ(Dump("attribute(a, xs:int)"), std::string("(step attribute::attribute(a, xs:int))"));
	KX_CHECK_EQ(Dump("schema-attribute(a)"), std::string("(step attribute::schema-attribute(a))"));
	KX_CHECK_EQ(Dump("namespace-node()"), std::string("(step namespace::namespace-node())"));
	KX_CHECK_EQ(Dump("child::attribute(a)"), std::string("(step child::attribute(a))"));
	KX_CHECK_EQ(Dump("p:*"), std::string("(step child::p:*)"));
	KX_CHECK_EQ(Dump("*:l"), std::string("(step child::*:l)"));
	KX_CHECK_EQ(Dump("*"), std::string("(step child::*)"));
	KX_CHECK_EQ(Dump("*/a"), std::string("(path (step child::*) (step child::a))"));
	KX_CHECK_EQ(Error("element(*:a)"), std::string("XPST0003 1:9"));
	KX_CHECK_EQ(Error("processing-instruction(p:t)"), std::string("XPST0003 1:24"));
	KX_CHECK_EQ(Error("document-node(text())"), std::string("XPST0003 1:15"));
}

KX_TEST(parse_leading_slash)
{
	KX_CHECK_EQ(Dump("/"), std::string("(root)"));
	KX_CHECK_EQ(Dump("/a"), std::string("(path (root) (step child::a))"));
	KX_CHECK_EQ(Dump("/@a"), std::string("(path (root) (step attribute::a))"));
	KX_CHECK_EQ(Dump("/node()"), std::string("(path (root) (step child::node()))"));
	// What can start a relative path after '/' belongs to it (XPath 3.1 A.1.2, leading-lone-slash).
	KX_CHECK_EQ(Error("/ * 5"), std::string("XPST0003 1:5"));
	KX_CHECK_EQ(Dump("(/) * 5"), std::string("(multiplicative (root) * (integer 5))"));
	KX_CHECK_EQ(Dump("5 * /"), std::string("(multiplicative (integer 5) * (root))"));
	KX_CHECK_EQ(Dump("/ union /a"), std::string("(path (root) (step child::union) (step child::a))"));
	KX_CHECK_EQ(Dump("/ - 1"), std::string("(additive (root) - (integer 1))"));
	KX_CHECK_EQ(Dump("/ = 1"), std::string("(= (root) (integer 1))"));
	KX_CHECK_EQ(Dump("/ | /"), std::string("(union (root) (root))"));
	KX_CHECK_EQ(Error("//"), std::string("XPST0003 1:3"));
	KX_CHECK_EQ(Error("/ /"), std::string("XPST0003 1:3"));
}

KX_TEST(parse_sequence_types)
{
	KX_CHECK_EQ(Dump("$x instance of element()*"), std::string("(instance-of (var x) element()*)"));
	KX_CHECK_EQ(Dump("$x instance of attribute()?"), std::string("(instance-of (var x) attribute()?)"));
	KX_CHECK_EQ(Dump("$x instance of document-node(element(a))"), std::string("(instance-of (var x) document-node(element(a)))"));
	KX_CHECK_EQ(Dump("$x treat as item()+"), std::string("(treat-as (var x) item()+)"));
	KX_CHECK_EQ(Dump("$x castable as xs:integer?"), std::string("(castable-as (var x) xs:integer?)"));
	KX_CHECK_EQ(Dump("$f instance of function(*)"), std::string("(instance-of (var f) function(*))"));
	KX_CHECK_EQ(Dump("$f instance of function(xs:string, item()) as item()*"),
				std::string("(instance-of (var f) function(xs:string, item()) as item()*)"));
	KX_CHECK_EQ(Dump("$f instance of function() as xs:string*"), std::string("(instance-of (var f) function() as xs:string*)"));
	// The occurrence indicator binds to the last item type: parentheses move it outside.
	KX_CHECK_EQ(Dump("$f instance of (function() as xs:int)?"), std::string("(instance-of (var f) (function() as xs:int)?)"));
	KX_CHECK_EQ(Dump("$m instance of map(*)+"), std::string("(instance-of (var m) map(*)+)"));
	KX_CHECK_EQ(Dump("$m instance of map(xs:string, item())"), std::string("(instance-of (var m) map(xs:string, item()))"));
	KX_CHECK_EQ(Dump("$a instance of array(*)"), std::string("(instance-of (var a) array(*))"));
	KX_CHECK_EQ(Dump("$a instance of array(xs:int+)"), std::string("(instance-of (var a) array(xs:int+))"));
	KX_CHECK_EQ(Dump("function($a as map(*)) as array(*) { $a }"),
				std::string("(function (param a map(*)) (as array(*)) (var a))"));
	// "+" right after the type is its occurrence indicator, so the 5 has no operator before it.
	KX_CHECK_EQ(Error("4 treat as item() + 5"), std::string("XPST0003 1:21"));
	KX_CHECK_EQ(Error("$f instance of function(xs:int)"), std::string("XPST0003 1:32"));
	KX_CHECK_EQ(Error("$m instance of map(xs:string)"), std::string("XPST0003 1:29"));
}

KX_TEST(parse_reserved_function_names)
{
	KX_CHECK_EQ(Error("if(1)"), std::string("XPST0003 1:6"));	// an if expression without then
	KX_CHECK_EQ(Dump("fn:if(1)"), std::string("(call fn:if (integer 1))"));
	KX_CHECK_EQ(Dump("fn:map(1)"), std::string("(call fn:map (integer 1))"));
	KX_CHECK_EQ(Error("item()"), std::string("XPST0003 1:1"));
	KX_CHECK_EQ(Error("map(1)"), std::string("XPST0003 1:1"));
	KX_CHECK_EQ(Error("array(1)"), std::string("XPST0003 1:1"));
	KX_CHECK_EQ(Error("empty-sequence()"), std::string("XPST0003 1:1"));
	KX_CHECK_EQ(Error("switch(1)"), std::string("XPST0003 1:1"));
	KX_CHECK_EQ(Error("typeswitch(1)"), std::string("XPST0003 1:1"));
	KX_CHECK_EQ(Error("if#1"), std::string("XPST0003 1:1"));
	KX_CHECK_EQ(Error("text#0"), std::string("XPST0003 1:1"));
	KX_CHECK_EQ(Error("1 + if (1) then 2 else 3"), std::string("XPST0003 1:5"));
	KX_CHECK_EQ(Dump("fn:text#0"), std::string("(ref fn:text 0)"));
}

KX_TEST(parse_japanese_names)
{
	KX_CHECK_EQ(Dump("/\xE6\x97\xA5\xE6\x9C\xAC/\xE6\x9C\xAC [@\xE5\xB1\x9E\xE6\x80\xA7 = '\xE5\x80\xA4']"),
				std::string("(path (root) (step child::\xE6\x97\xA5\xE6\x9C\xAC) (step child::\xE6\x9C\xAC (predicate (= (step "
							"attribute::\xE5\xB1\x9E\xE6\x80\xA7) (string \"\xE5\x80\xA4\")))))"));
	KX_CHECK_EQ(Error("/\xE6\x97\xA5\xE6\x9C\xAC/"), std::string("XPST0003 1:5"));
}

KX_TEST(parse_path_error_positions)
{
	KX_CHECK_EQ(Error("a/"), std::string("XPST0003 1:3"));
	KX_CHECK_EQ(Error("[1, 2"), std::string("XPST0003 1:6"));
	KX_CHECK_EQ(Error("a/@"), std::string("XPST0003 1:4"));
	KX_CHECK_EQ(Error("child::"), std::string("XPST0003 1:8"));
	KX_CHECK_EQ(Error("a[1"), std::string("XPST0003 1:4"));
}
