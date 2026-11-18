// XDM 3.1 values: atomic values, items and sequences (functions, maps and arrays come later, M1d).
#pragma once

#include "core/Decimal.h"
#include "core/Integer.h"
#include "tree/Document.h"
#include "xdm/Type.h"

#include <string>
#include <variant>
#include <vector>

namespace kx::xdm
{

struct QNameValue
{
	std::string prefix;
	std::string uri;
	std::string local;
};

// An atomic value: its type and its value in the primitive type's value space.
class Atomic
{
public:
	// string and its subtypes, untypedAtomic, anyURI
	static Atomic FromString(std::string value, Type type = Type::String);
	static Atomic FromBoolean(bool value);
	// integer and its subtypes
	static Atomic FromInteger(kx::Integer value, Type type = Type::Integer);
	static Atomic FromDecimal(kx::Decimal value);
	static Atomic FromDouble(double value);
	static Atomic FromFloat(float value);
	// QName or NOTATION
	static Atomic FromQName(QNameValue value, Type type = Type::QName);

	Type GetType() const { return type_; }

	const std::string& AsString() const { return std::get<std::string>(value_); }
	bool AsBoolean() const { return std::get<bool>(value_); }
	const kx::Integer& AsInteger() const { return std::get<kx::Integer>(value_); }
	const kx::Decimal& AsDecimal() const { return std::get<kx::Decimal>(value_); }
	double AsDouble() const { return std::get<double>(value_); }
	float AsFloat() const { return std::get<float>(value_); }
	const QNameValue& AsQName() const { return std::get<QNameValue>(value_); }

private:
	using Value = std::variant<std::string, bool, kx::Integer, kx::Decimal, double, float, QNameValue>;

	Atomic(Type type, Value value) : type_(type), value_(std::move(value)) {}

	Type type_;
	Value value_;
};

using Item = std::variant<NodeRef, Atomic>;
using Sequence = std::vector<Item>;

// XPath 3.1 section 2.4.3. Throws XPathError FORG0006 for a sequence that has none.
bool EffectiveBooleanValue(const Sequence& sequence);

// The typed value of item, appended to out: a node's (untyped: xs:untypedAtomic for documents, elements,
// attributes and text, xs:string for comments, processing instructions and namespace nodes), an atomic
// value itself.
void Atomize(const Item& item, Sequence& out);

// fn:string's value: a node's string value, an atomic value's canonical form.
std::string StringValue(const Item& item);

}	// namespace kx::xdm
