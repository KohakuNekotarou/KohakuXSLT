#include "Test.h"

#include "core/Error.h"
#include "tree/Axis.h"
#include "tree/TreeBuilder.h"
#include "xdm/Item.h"
#include "xdm/Type.h"

#include <functional>
#include <limits>
#include <memory>
#include <string>

namespace
{

using kx::xdm::Atomic;
using kx::xdm::Sequence;
using kx::xdm::Type;

std::string ErrorCode(const std::function<void()>& work)
{
	try
	{
		work();
	}
	catch (const kx::XPathError& e)
	{
		return e.code;
	}
	return "none";
}

kx::Decimal Dec(const std::string& lexical)
{
	kx::Decimal d;
	kx::Decimal::Parse(lexical, d);
	return d;
}

std::shared_ptr<kx::Document> Doc(kx::NamePool& pool, const std::string& xml)
{
	return kx::ParseDocument(xml, kx::ParseOptions(), pool);
}

std::vector<kx::NodeRef> Axis(const kx::NodeRef& origin, kx::Axis axis)
{
	std::vector<kx::NodeRef> nodes;
	kx::AxisIterator it = kx::IterateAxis(origin, axis);
	kx::NodeRef n;
	while (it.Next(n))
		nodes.push_back(n);
	return nodes;
}

}	// namespace

KX_TEST(xdm_type_hierarchy)
{
	using namespace kx::xdm;
	KX_CHECK(IsSubtype(Type::Byte, Type::Integer));
	KX_CHECK(IsSubtype(Type::Integer, Type::Decimal));
	KX_CHECK(!IsSubtype(Type::Decimal, Type::Integer));
	KX_CHECK(IsSubtype(Type::UnsignedByte, Type::NonNegativeInteger));
	KX_CHECK(!IsSubtype(Type::UnsignedByte, Type::Long));
	KX_CHECK(IsSubtype(Type::NegativeInteger, Type::NonPositiveInteger));
	KX_CHECK(IsSubtype(Type::Byte, Type::AnyAtomic));
	KX_CHECK(IsSubtype(Type::Integer, Type::Integer));
	KX_CHECK(PrimitiveOf(Type::Short) == Type::Decimal);
	KX_CHECK(PrimitiveOf(Type::NCName) == Type::String);
	KX_CHECK(PrimitiveOf(Type::UntypedAtomic) == Type::UntypedAtomic);
	KX_CHECK(BaseOf(Type::Id) == Type::NCName);
	KX_CHECK(IsSubtype(Type::Id, Type::NCName));
	KX_CHECK(!IsSubtype(Type::String, Type::UntypedAtomic));
	KX_CHECK(!IsSubtype(Type::Float, Type::Double));
	KX_CHECK(IsNumeric(Type::Float));
	KX_CHECK(IsNumeric(Type::UnsignedInt));
	KX_CHECK(!IsNumeric(Type::Boolean));
	KX_CHECK(!IsNumeric(Type::UntypedAtomic));
	Type t = Type::AnyAtomic;
	KX_CHECK(TypeNamed("unsignedShort", t) && t == Type::UnsignedShort);
	KX_CHECK(!TypeNamed("int64", t));
	KX_CHECK(!TypeNamed("", t));
	KX_CHECK(!TypeNamed("String", t));
	for (int i = 0; i <= static_cast<int>(Type::Notation); ++i)
	{
		const Type each = static_cast<Type>(i);
		Type back = Type::AnyAtomic;
		KX_CHECK(TypeNamed(LocalName(each), back) && back == each);
	}
	KX_CHECK_EQ(std::string(LocalName(Type::AnyAtomic)), std::string("anyAtomicType"));
	KX_CHECK_EQ(std::string(kXsNamespace), std::string("http://www.w3.org/2001/XMLSchema"));
}

KX_TEST(xdm_effective_boolean_value)
{
	using kx::xdm::EffectiveBooleanValue;
	KX_CHECK(!EffectiveBooleanValue(Sequence{}));
	KX_CHECK(!EffectiveBooleanValue(Sequence{Atomic::FromString("")}));
	KX_CHECK(EffectiveBooleanValue(Sequence{Atomic::FromString("0")}));
	KX_CHECK(!EffectiveBooleanValue(Sequence{Atomic::FromString("", Type::UntypedAtomic)}));
	KX_CHECK(EffectiveBooleanValue(Sequence{Atomic::FromString("x", Type::AnyUri)}));
	KX_CHECK(!EffectiveBooleanValue(Sequence{Atomic::FromInteger(0)}));
	KX_CHECK(EffectiveBooleanValue(Sequence{Atomic::FromInteger(-1)}));
	KX_CHECK(!EffectiveBooleanValue(Sequence{Atomic::FromDecimal(kx::Decimal())}));
	KX_CHECK(!EffectiveBooleanValue(Sequence{Atomic::FromDouble(std::numeric_limits<double>::quiet_NaN())}));
	KX_CHECK(!EffectiveBooleanValue(Sequence{Atomic::FromDouble(-0.0)}));
	KX_CHECK(EffectiveBooleanValue(Sequence{Atomic::FromFloat(0.5f)}));
	KX_CHECK(EffectiveBooleanValue(Sequence{Atomic::FromBoolean(true)}));
	KX_CHECK(!EffectiveBooleanValue(Sequence{Atomic::FromBoolean(false)}));
	kx::NamePool pool;
	const std::shared_ptr<kx::Document> doc = Doc(pool, "<a/>");
	KX_CHECK(EffectiveBooleanValue(Sequence{doc->Root(), Atomic::FromBoolean(false)}));  // a node first: true
	KX_CHECK_EQ(ErrorCode([] { EffectiveBooleanValue(Sequence{Atomic::FromInteger(1), Atomic::FromInteger(2)}); }), std::string("FORG0006"));
	KX_CHECK_EQ(ErrorCode([] { EffectiveBooleanValue(Sequence{Atomic::FromQName({"", "", "a"})}); }), std::string("FORG0006"));
}

KX_TEST(xdm_atomize_nodes)
{
	using kx::xdm::Atomize;
	kx::NamePool pool;
	const std::shared_ptr<kx::Document> doc = Doc(pool, "<a x='1'>t<!--c--><?p d?><b>u</b></a>");
	const kx::NodeRef a = doc->DocumentElement();
	Sequence out;
	Atomize(a, out);
	KX_CHECK_EQ(out.size(), size_t(1));
	const Atomic& av = std::get<Atomic>(out[0]);
	KX_CHECK(av.GetType() == Type::UntypedAtomic);
	KX_CHECK_EQ(av.AsString(), std::string("tu"));
	const std::vector<kx::NodeRef> children = Axis(a, kx::Axis::Child);
	KX_CHECK_EQ(children.size(), size_t(4));
	out.clear();
	for (const kx::NodeRef& child : children)
		Atomize(child, out);
	KX_CHECK(std::get<Atomic>(out[0]).GetType() == Type::UntypedAtomic);  // text
	KX_CHECK(std::get<Atomic>(out[1]).GetType() == Type::String);		 // comment
	KX_CHECK_EQ(std::get<Atomic>(out[1]).AsString(), std::string("c"));
	KX_CHECK(std::get<Atomic>(out[2]).GetType() == Type::String);  // processing instruction
	KX_CHECK_EQ(std::get<Atomic>(out[2]).AsString(), std::string("d"));
	KX_CHECK(std::get<Atomic>(out[3]).GetType() == Type::UntypedAtomic);  // element
	out.clear();
	Atomize(Axis(a, kx::Axis::Attribute).at(0), out);
	KX_CHECK(std::get<Atomic>(out[0]).GetType() == Type::UntypedAtomic);
	KX_CHECK_EQ(std::get<Atomic>(out[0]).AsString(), std::string("1"));
	out.clear();
	Atomize(doc->Root(), out);
	KX_CHECK_EQ(std::get<Atomic>(out[0]).AsString(), std::string("tu"));
	out.clear();
	Atomize(Atomic::FromInteger(7), out);  // an atomic value is itself
	KX_CHECK(std::get<Atomic>(out[0]).AsInteger() == 7);
}

KX_TEST(xdm_string_value)
{
	using kx::xdm::StringValue;
	KX_CHECK_EQ(StringValue(Atomic::FromInteger(kx::Integer(-0))), std::string("0"));
	KX_CHECK_EQ(StringValue(Atomic::FromInteger(kx::Integer(255), Type::UnsignedByte)), std::string("255"));
	KX_CHECK_EQ(StringValue(Atomic::FromDecimal(Dec("1.50"))), std::string("1.5"));
	KX_CHECK_EQ(StringValue(Atomic::FromDouble(1e6)), std::string("1.0E6"));
	KX_CHECK_EQ(StringValue(Atomic::FromFloat(0.1f)), std::string("0.1"));
	KX_CHECK_EQ(StringValue(Atomic::FromBoolean(true)), std::string("true"));
	KX_CHECK_EQ(StringValue(Atomic::FromQName({"p", "u", "l"})), std::string("p:l"));
	KX_CHECK_EQ(StringValue(Atomic::FromQName({"", "u", "l"})), std::string("l"));
	KX_CHECK_EQ(StringValue(Atomic::FromString("x y", Type::AnyUri)), std::string("x y"));
	kx::NamePool pool;
	const std::shared_ptr<kx::Document> doc = Doc(pool, "<a>t<b>u</b></a>");
	KX_CHECK_EQ(StringValue(doc->DocumentElement()), std::string("tu"));
}
