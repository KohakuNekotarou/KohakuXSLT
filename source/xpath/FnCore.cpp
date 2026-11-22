// The core functions of F&O 3.1: booleans (section 7.1-7.3), sequences (14.1), comparing sequences (14.2),
// cardinality (14.3), aggregates (14.4), numbers (4.4, 4.5), the focus (16.1), errors and tracing (3), the
// accessors fn:string and fn:data (2), and the static context's defaults (16.4).
#include "xpath/Functions.h"

#include "core/Decimal.h"
#include "core/Error.h"
#include "core/Integer.h"
#include "xdm/Cast.h"
#include "xdm/DeepEqual.h"
#include "xdm/Operators.h"
#include "xdm/Type.h"
#include "xpath/Describe.h"
#include "xpath/Expr.h"

#include <algorithm>
#include <cmath>
#include <cstring>
#include <limits>
#include <set>
#include <unordered_map>
#include <variant>

namespace kx::xpath
{

namespace
{

using xdm::Atomic;
using xdm::Sequence;
using xdm::Type;
using Args = std::vector<Sequence>;

const Atomic& AtomicOf(const Sequence& arg)
{
	return std::get<Atomic>(arg.front());
}

// An xs:integer argument as an int64, clamped (positions and precisions far past any sequence or number).
int64_t ClampedInteger(const Sequence& arg)
{
	const kx::Integer& v = AtomicOf(arg).AsInteger();
	if (v.FitsInt64())
		return v.ToInt64();
	return v.Sign() < 0 ? std::numeric_limits<int64_t>::min() / 2 : std::numeric_limits<int64_t>::max() / 2;
}

// --- Sequences ---

Sequence InsertBefore(CallContext&, Args& a)
{
	const Sequence& target = a[0];
	int64_t p = ClampedInteger(a[1]);
	if (p < 1)
		p = 1;
	const size_t at = static_cast<size_t>(std::min<int64_t>(p - 1, static_cast<int64_t>(target.size())));
	Sequence out;
	out.reserve(target.size() + a[2].size());
	out.insert(out.end(), target.begin(), target.begin() + static_cast<std::ptrdiff_t>(at));
	out.insert(out.end(), a[2].begin(), a[2].end());
	out.insert(out.end(), target.begin() + static_cast<std::ptrdiff_t>(at), target.end());
	return out;
}

Sequence Remove(CallContext&, Args& a)
{
	Sequence out = a[0];
	const int64_t p = ClampedInteger(a[1]);
	if (p >= 1 && p <= static_cast<int64_t>(out.size()))
		out.erase(out.begin() + static_cast<std::ptrdiff_t>(p - 1));
	return out;
}

// fn:round on an xs:double: the nearest integer, a tie toward positive infinity.
double RoundHalfUp(double x)
{
	if (std::isnan(x) || std::isinf(x))
		return x;
	const double f = std::floor(x);
	return x - f >= 0.5 ? f + 1 : f;
}

// $sourceSeq[fn:round($startingLoc) le position() and position() lt fn:round($startingLoc) + fn:round($length)]
Sequence Subsequence(CallContext&, Args& a)
{
	const Sequence& seq = a[0];
	const double start = RoundHalfUp(AtomicOf(a[1]).AsDouble());
	const double end = a.size() > 2 ? start + RoundHalfUp(AtomicOf(a[2]).AsDouble()) : std::numeric_limits<double>::infinity();
	Sequence out;
	if (std::isnan(start) || std::isnan(end))
		return out;
	const double first = std::max(start, 1.0);
	for (double p = first; p < end && p <= static_cast<double>(seq.size()); p += 1)
		out.push_back(seq[static_cast<size_t>(p) - 1]);
	return out;
}

// The bucket of distinct-values: values equal under eq (NaN equal to NaN) always share one - numbers by their
// value as an xs:float (eq compares numbers exactly, as floats or as doubles, and both kinds of equality survive
// rounding to a float), strings, URIs and untyped values by their text.
std::string DistinctKey(const Atomic& a)
{
	const Type t = a.GetType();
	const Type p = xdm::PrimitiveOf(t);
	if (p == Type::String || p == Type::UntypedAtomic || p == Type::AnyUri)
		return "s" + a.AsString();
	if (p == Type::Boolean)
		return a.AsBoolean() ? "b1" : "b0";
	if (xdm::IsNumeric(t))
	{
		float f = xdm::Cast(a, Type::Float, nullptr).AsFloat();
		if (std::isnan(f))
			return "nNaN";
		if (f == 0)
			f = 0;	// -0 eq 0
		std::string key = "n";
		key.append(reinterpret_cast<const char*>(&f), sizeof f);
		return key;
	}
	if (p == Type::QName || p == Type::Notation)
		return std::string(p == Type::QName ? "q" : "N") + a.AsQName().uri + '\x01' + a.AsQName().local;
	return std::string("?") + xdm::LocalName(t) + '\x01' + xdm::StringValue(a);
}

Sequence DistinctValues(CallContext&, Args& a)
{
	if (a.size() > 1)
		CheckCollation(a[1]);
	Sequence out;
	std::unordered_map<std::string, std::vector<size_t>> buckets;
	for (const xdm::Item& item : a[0])
	{
		const Atomic& v = std::get<Atomic>(item);
		std::vector<size_t>& bucket = buckets[DistinctKey(v)];
		bool seen = false;
		for (const size_t i : bucket)
		{
			if (xdm::AtomicEqual(std::get<Atomic>(out[i]), v, true))
			{
				seen = true;
				break;
			}
		}
		if (!seen)
		{
			bucket.push_back(out.size());
			out.push_back(item);
		}
	}
	return out;
}

Sequence IndexOf(CallContext&, Args& a)
{
	if (a.size() > 2)
		CheckCollation(a[2]);
	const Atomic& search = AtomicOf(a[1]);
	Sequence out;
	for (size_t i = 0; i < a[0].size(); ++i)
	{
		if (xdm::AtomicEqual(std::get<Atomic>(a[0][i]), search, false))
			out.push_back(Atomic::FromInteger(kx::Integer(static_cast<int64_t>(i + 1))));
	}
	return out;
}

// --- Aggregates ---

[[noreturn]] void Incompatible(const char* function, const Atomic& a)
{
	throw XPathError("FORG0006", std::string(function) + " cannot take a value of type xs:" + xdm::LocalName(a.GetType()) + " here", 0, 0);
}

// The converted sequence of the aggregate functions: untyped values cast to xs:double.
Sequence Converted(const Sequence& arg)
{
	Sequence c = arg;
	for (xdm::Item& item : c)
	{
		Atomic& a = std::get<Atomic>(item);
		if (a.GetType() == Type::UntypedAtomic)
			a = xdm::Cast(a, Type::Double, nullptr);
	}
	return c;
}

bool IsNaN(const Atomic& a)
{
	return (a.GetType() == Type::Double && std::isnan(a.AsDouble())) || (a.GetType() == Type::Float && std::isnan(a.AsFloat()));
}

// Values of several primitive types made one (F&O 3.1 section 14.4.3): string and anyURI as string; decimal and
// float as float; decimal, float and double as double. FORG0006 for any other mixture, and for types without an
// order.
void Unify(Sequence& c, const char* function)
{
	std::set<Type> primitives;
	for (const xdm::Item& item : c)
		primitives.insert(xdm::PrimitiveOf(std::get<Atomic>(item).GetType()));
	const auto only = [&](std::initializer_list<Type> allowed) {
		for (const Type p : primitives)
		{
			if (std::find(allowed.begin(), allowed.end(), p) == allowed.end())
				return false;
		}
		return true;
	};
	Type target = Type::AnyAtomic;
	if (primitives.size() > 1)
	{
		if (only({Type::String, Type::AnyUri}))
			target = Type::String;
		else if (only({Type::Decimal, Type::Float}))
			target = Type::Float;
		else if (only({Type::Decimal, Type::Float, Type::Double}))
			target = Type::Double;
		else
			Incompatible(function, std::get<Atomic>(c.front()));
		// A value already of the target type keeps its own (an xs:token stays one: qt3 fn-max-18).
		for (xdm::Item& item : c)
		{
			const Atomic& a = std::get<Atomic>(item);
			if (!xdm::IsSubtype(a.GetType(), target))
				item = xdm::Cast(a, target, nullptr);
		}
	}
	const Type p = xdm::PrimitiveOf(std::get<Atomic>(c.front()).GetType());
	if (p == Type::QName || p == Type::Notation)
		Incompatible(function, std::get<Atomic>(c.front()));
}

Sequence MinMax(Args& a, bool max)
{
	if (a.size() > 1)
		CheckCollation(a[1]);
	Sequence c = Converted(a[0]);
	if (c.empty())
		return c;
	Unify(c, max ? "fn:max" : "fn:min");
	size_t best = 0;
	for (size_t i = 0; i < c.size(); ++i)
	{
		const Atomic& v = std::get<Atomic>(c[i]);
		if (IsNaN(v))
			return {v};
		if (i > 0 && xdm::ValueCompare(max ? xdm::CompareOp::Gt : xdm::CompareOp::Lt, v, std::get<Atomic>(c[best])))
			best = i;
	}
	return {c[best]};
}

// The converted sequence of fn:sum and fn:avg, which must hold numbers (durations come with M2).
Sequence Numbers(const Sequence& arg, const char* function)
{
	Sequence c = Converted(arg);
	for (const xdm::Item& item : c)
	{
		if (!xdm::IsNumeric(std::get<Atomic>(item).GetType()))
			Incompatible(function, std::get<Atomic>(item));
	}
	return c;
}

Atomic Total(const Sequence& c)
{
	Atomic total = std::get<Atomic>(c.front());
	for (size_t i = 1; i < c.size(); ++i)
		total = xdm::Arithmetic(xdm::ArithOp::Add, total, std::get<Atomic>(c[i]));
	return total;
}

Sequence Sum(CallContext&, Args& a)
{
	const Sequence c = Numbers(a[0], "fn:sum");
	if (c.empty())
		return a.size() > 1 ? a[1] : IntegerValue(0);
	return {Total(c)};
}

Sequence Avg(CallContext&, Args& a)
{
	const Sequence c = Numbers(a[0], "fn:avg");
	if (c.empty())
		return {};
	return {xdm::Arithmetic(xdm::ArithOp::Divide, Total(c), Atomic::FromInteger(kx::Integer(static_cast<int64_t>(c.size()))))};
}

// --- Numbers ---

enum class Rounding
{
	Abs,
	Ceiling,
	Floor,
	Round,
	HalfEven,
};

// A float or double rounded as F&O 3.1 section 4.4 says: NaN, the infinities and zeros as they are; the
// decimal rounding of the exact binary value; a negative value rounded to zero is negative zero.
double RoundBinary(double v, Rounding how, int64_t precision, bool isFloat)
{
	switch (how)
	{
	case Rounding::Abs:
		return std::fabs(v);
	case Rounding::Ceiling:
		return std::ceil(v);
	case Rounding::Floor:
		return std::floor(v);
	default:
		break;
	}
	if (std::isnan(v) || std::isinf(v) || v == 0)
		return v;
	if (precision >= 0 && std::fabs(v) >= 9007199254740992.0)	 // 2^53: already a whole number
		return v;
	kx::Decimal d;
	kx::Decimal::FromDouble(v, d);
	d = how == Rounding::Round ? d.Round(precision) : d.RoundHalfEven(precision);
	const double r = isFloat ? static_cast<double>(d.ToFloat()) : d.ToDouble();
	return r == 0 && v < 0 ? -0.0 : r;
}

Sequence Rounded(const Sequence& arg, Rounding how, int64_t precision)
{
	if (arg.empty())
		return {};
	const Atomic& a = AtomicOf(arg);
	const Type t = a.GetType();
	if (xdm::IsSubtype(t, Type::Integer))
	{
		const kx::Integer& v = a.AsInteger();
		if (how == Rounding::Abs)
			return {Atomic::FromInteger(v.Sign() < 0 ? -v : v)};
		if (how == Rounding::Ceiling || how == Rounding::Floor || precision >= 0)
			return {Atomic::FromInteger(v)};
		const kx::Decimal d(v);
		return {Atomic::FromInteger((how == Rounding::Round ? d.Round(precision) : d.RoundHalfEven(precision)).ToInteger())};
	}
	if (xdm::IsSubtype(t, Type::Decimal))
	{
		const kx::Decimal& v = a.AsDecimal();
		switch (how)
		{
		case Rounding::Abs:
			return {Atomic::FromDecimal(v.Sign() < 0 ? -v : v)};
		case Rounding::Ceiling:
			return {Atomic::FromDecimal(v.Ceiling())};
		case Rounding::Floor:
			return {Atomic::FromDecimal(v.Floor())};
		case Rounding::Round:
			return {Atomic::FromDecimal(v.Round(precision))};
		case Rounding::HalfEven:
			return {Atomic::FromDecimal(v.RoundHalfEven(precision))};
		}
	}
	if (t == Type::Float)
		return {Atomic::FromFloat(static_cast<float>(RoundBinary(a.AsFloat(), how, precision, true)))};
	return {Atomic::FromDouble(RoundBinary(a.AsDouble(), how, precision, false))};
}

Sequence NumberOf(const Sequence& arg)
{
	const Atomic* a = OptionalAtomic(arg);
	if (a != nullptr)
	{
		try
		{
			return {xdm::Cast(*a, Type::Double, nullptr)};
		}
		catch (const XPathError&)
		{
		}
	}
	return {Atomic::FromDouble(std::numeric_limits<double>::quiet_NaN())};
}

// The context item converted as an argument of the given type.
Sequence ContextArgument(CallContext& call, const SeqTypeC& type)
{
	return CoerceArgument({call.dynamic.ContextItem()}, type);
}

const SeqTypeC& OptionalAtomicType()
{
	static const SeqTypeC t = [] {
		SeqTypeC s;
		s.item.kind = ItemTypeC::Kind::Atomic;
		s.occurrence = '?';
		return s;
	}();
	return t;
}

// --- Errors ---

[[noreturn]] void RaiseError(const Args& a)
{
	std::string local = "FOER0000";
	std::string uri;
	if (!a.empty() && !a[0].empty())
	{
		const xdm::QNameValue& q = AtomicOf(a[0]).AsQName();
		local = q.local;
		uri = q.uri == kErrNamespace ? std::string() : q.uri;
	}
	const std::string message = a.size() > 1 ? AtomicOf(a[1]).AsString() : std::string("fn:error was called");
	XPathError e(local, message, 0, 0);
	e.codeNamespace = uri;
	throw e;
}

}	// namespace

void RegisterCoreFunctions(FunctionLibrary& lib)
{
	const char* fn = kFnNamespace;

	// Booleans.
	Define(lib, fn, "true", {}, [](CallContext&, Args&) { return BooleanValue(true); });
	Define(lib, fn, "false", {}, [](CallContext&, Args&) { return BooleanValue(false); });
	Define(lib, fn, "boolean", {"item()*"}, [](CallContext&, Args& a) { return BooleanValue(xdm::EffectiveBooleanValue(a[0])); });
	Define(lib, fn, "not", {"item()*"}, [](CallContext&, Args& a) { return BooleanValue(!xdm::EffectiveBooleanValue(a[0])); });

	// Sequences.
	Define(lib, fn, "empty", {"item()*"}, [](CallContext&, Args& a) { return BooleanValue(a[0].empty()); });
	Define(lib, fn, "exists", {"item()*"}, [](CallContext&, Args& a) { return BooleanValue(!a[0].empty()); });
	Define(lib, fn, "head", {"item()*"}, [](CallContext&, Args& a) { return a[0].empty() ? Sequence() : Sequence{a[0].front()}; });
	Define(lib, fn, "tail", {"item()*"}, [](CallContext&, Args& a) {
		return a[0].empty() ? Sequence() : Sequence(a[0].begin() + 1, a[0].end());
	});
	Define(lib, fn, "insert-before", {"item()*", "xs:integer", "item()*"}, InsertBefore);
	Define(lib, fn, "remove", {"item()*", "xs:integer"}, Remove);
	Define(lib, fn, "reverse", {"item()*"}, [](CallContext&, Args& a) { return Sequence(a[0].rbegin(), a[0].rend()); });
	Define(lib, fn, "subsequence", {"item()*", "xs:double"}, Subsequence);
	Define(lib, fn, "subsequence", {"item()*", "xs:double", "xs:double"}, Subsequence);
	Define(lib, fn, "unordered", {"item()*"}, [](CallContext&, Args& a) { return std::move(a[0]); });
	Define(lib, fn, "distinct-values", {"xs:anyAtomicType*"}, DistinctValues);
	Define(lib, fn, "distinct-values", {"xs:anyAtomicType*", "xs:string"}, DistinctValues);
	Define(lib, fn, "index-of", {"xs:anyAtomicType*", "xs:anyAtomicType"}, IndexOf);
	Define(lib, fn, "index-of", {"xs:anyAtomicType*", "xs:anyAtomicType", "xs:string"}, IndexOf);
	Define(lib, fn, "deep-equal", {"item()*", "item()*"}, [](CallContext&, Args& a) { return BooleanValue(xdm::DeepEqual(a[0], a[1])); });
	Define(lib, fn, "deep-equal", {"item()*", "item()*", "xs:string"}, [](CallContext&, Args& a) {
		CheckCollation(a[2]);
		return BooleanValue(xdm::DeepEqual(a[0], a[1]));
	});
	Define(lib, fn, "zero-or-one", {"item()*"}, [](CallContext&, Args& a) {
		if (a[0].size() > 1)
			throw XPathError("FORG0003", "fn:zero-or-one was given " + std::to_string(a[0].size()) + " items", 0, 0);
		return std::move(a[0]);
	});
	Define(lib, fn, "one-or-more", {"item()*"}, [](CallContext&, Args& a) {
		if (a[0].empty())
			throw XPathError("FORG0004", "fn:one-or-more was given an empty sequence", 0, 0);
		return std::move(a[0]);
	});
	Define(lib, fn, "exactly-one", {"item()*"}, [](CallContext&, Args& a) {
		if (a[0].size() != 1)
			throw XPathError("FORG0005", "fn:exactly-one was given " + std::to_string(a[0].size()) + " items", 0, 0);
		return std::move(a[0]);
	});
	Define(lib, fn, "count", {"item()*"}, [](CallContext&, Args& a) { return IntegerValue(static_cast<int64_t>(a[0].size())); });

	// Aggregates.
	Define(lib, fn, "sum", {"xs:anyAtomicType*"}, Sum);
	Define(lib, fn, "sum", {"xs:anyAtomicType*", "xs:anyAtomicType?"}, Sum);
	Define(lib, fn, "avg", {"xs:anyAtomicType*"}, Avg);
	Define(lib, fn, "max", {"xs:anyAtomicType*"}, [](CallContext&, Args& a) { return MinMax(a, true); });
	Define(lib, fn, "max", {"xs:anyAtomicType*", "xs:string"}, [](CallContext&, Args& a) { return MinMax(a, true); });
	Define(lib, fn, "min", {"xs:anyAtomicType*"}, [](CallContext&, Args& a) { return MinMax(a, false); });
	Define(lib, fn, "min", {"xs:anyAtomicType*", "xs:string"}, [](CallContext&, Args& a) { return MinMax(a, false); });

	// Numbers.
	Define(lib, fn, "abs", {"xs:numeric?"}, [](CallContext&, Args& a) { return Rounded(a[0], Rounding::Abs, 0); });
	Define(lib, fn, "ceiling", {"xs:numeric?"}, [](CallContext&, Args& a) { return Rounded(a[0], Rounding::Ceiling, 0); });
	Define(lib, fn, "floor", {"xs:numeric?"}, [](CallContext&, Args& a) { return Rounded(a[0], Rounding::Floor, 0); });
	Define(lib, fn, "round", {"xs:numeric?"}, [](CallContext&, Args& a) { return Rounded(a[0], Rounding::Round, 0); });
	Define(lib, fn, "round", {"xs:numeric?", "xs:integer"}, [](CallContext&, Args& a) {
		return Rounded(a[0], Rounding::Round, ClampedInteger(a[1]));
	});
	Define(lib, fn, "round-half-to-even", {"xs:numeric?"}, [](CallContext&, Args& a) { return Rounded(a[0], Rounding::HalfEven, 0); });
	Define(lib, fn, "round-half-to-even", {"xs:numeric?", "xs:integer"}, [](CallContext&, Args& a) {
		return Rounded(a[0], Rounding::HalfEven, ClampedInteger(a[1]));
	});
	Define(lib, fn, "number", {}, [](CallContext& call, Args&) { return NumberOf(ContextArgument(call, OptionalAtomicType())); });
	Define(lib, fn, "number", {"xs:anyAtomicType?"}, [](CallContext&, Args& a) { return NumberOf(a[0]); });

	// The focus.
	Define(lib, fn, "position", {}, [](CallContext& call, Args&) { return IntegerValue(static_cast<int64_t>(call.dynamic.Position())); });
	Define(lib, fn, "last", {}, [](CallContext& call, Args&) { return IntegerValue(static_cast<int64_t>(call.dynamic.Size())); });

	// Errors and tracing.
	Define(lib, fn, "error", {}, [](CallContext&, Args& a) -> Sequence { RaiseError(a); });
	Define(lib, fn, "error", {"xs:QName?"}, [](CallContext&, Args& a) -> Sequence { RaiseError(a); });
	Define(lib, fn, "error", {"xs:QName?", "xs:string"}, [](CallContext&, Args& a) -> Sequence { RaiseError(a); });
	Define(lib, fn, "error", {"xs:QName?", "xs:string", "item()*"}, [](CallContext&, Args& a) -> Sequence { RaiseError(a); });
	const auto trace = [](CallContext& call, Args& a) {
		if (call.dynamic.trace)
			call.dynamic.trace((a.size() > 1 ? AtomicOf(a[1]).AsString() : std::string("trace")) + ": " + DescribeSequence(a[0]));
		return std::move(a[0]);
	};
	Define(lib, fn, "trace", {"item()*"}, trace);
	Define(lib, fn, "trace", {"item()*", "xs:string"}, trace);

	// Accessors.
	const auto stringValue = [](const Sequence& v) { return StringOf(v.empty() ? std::string() : xdm::StringValue(v.front())); };
	Define(lib, fn, "string", {}, [stringValue](CallContext& call, Args&) { return stringValue({call.dynamic.ContextItem()}); });
	Define(lib, fn, "string", {"item()?"}, [stringValue](CallContext&, Args& a) { return stringValue(a[0]); });
	const auto data = [](const Sequence& v) {
		Sequence out;
		AtomizeInto(v, out);
		return out;
	};
	Define(lib, fn, "data", {}, [data](CallContext& call, Args&) { return data({call.dynamic.ContextItem()}); });
	Define(lib, fn, "data", {"item()*"}, [data](CallContext&, Args& a) { return data(a[0]); });

	// The static context.
	Define(lib, fn, "static-base-uri", {}, [](CallContext& call, Args&) {
		return call.site.baseUri.empty() ? Sequence() : StringOf(call.site.baseUri, Type::AnyUri);
	});
	Define(lib, fn, "default-collation", {}, [](CallContext&, Args&) { return StringOf(kCodepointCollation); });
	Define(lib, fn, "default-language", {}, [](CallContext&, Args&) { return StringOf("en", Type::Language); });
}

}	// namespace kx::xpath
