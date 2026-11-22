// The static context an XPath expression is compiled in and the dynamic context it is evaluated in
// (XPath 3.1 section 2.1).
#pragma once

#include "xdm/Item.h"

#include <atomic>
#include <chrono>
#include <cstddef>
#include <cstdint>
#include <functional>
#include <map>
#include <optional>
#include <string>
#include <string_view>
#include <vector>

namespace kx::xpath
{

constexpr const char* kFnNamespace = "http://www.w3.org/2005/xpath-functions";
constexpr const char* kMathNamespace = "http://www.w3.org/2005/xpath-functions/math";
constexpr const char* kMapNamespace = "http://www.w3.org/2005/xpath-functions/map";
constexpr const char* kArrayNamespace = "http://www.w3.org/2005/xpath-functions/array";
constexpr const char* kErrNamespace = "http://www.w3.org/2005/xqt-errors";
constexpr const char* kXsiNamespace = "http://www.w3.org/2001/XMLSchema-instance";
constexpr const char* kCodepointCollation = "http://www.w3.org/2005/xpath-functions/collation/codepoint";

class FunctionLibrary;

// Where an expression is in its text (1-based; the column counts code points). 0 when there is no place.
struct Place
{
	uint32_t line = 0;
	uint32_t column = 0;
};

struct StaticContext
{
	// xml, xs, xsi, fn, math, map, array and err bound; fn the default function namespace; no default
	// element namespace.
	StaticContext();

	std::map<std::string, std::string> namespaces;	// prefix -> namespace URI
	std::string defaultElementNamespace;			// "" is none
	std::string defaultFunctionNamespace;
	std::string baseUri;
	// The variables the host supplies, in the order DynamicContext::variables holds their values.
	std::vector<xdm::QNameValue> variables;
	// nullptr: the core functions.
	const FunctionLibrary* functions = nullptr;

	// The URI bound to prefix ("" gives the default element namespace, which may be ""); false when the prefix
	// is not bound.
	bool ResolvePrefix(std::string_view prefix, std::string& uri) const;
};

struct Limits
{
	// The most items one sequence may hold (KXLM0001 beyond it).
	size_t maxSequenceLength = 2'000'000;
	// How long one evaluation may run; 0 is no limit (KXLM0002 once it has passed).
	uint32_t timeLimitMs = 0;
	// When it is or becomes true, the evaluation stops (KXLM0002).
	const std::atomic<bool>* cancel = nullptr;
};

class DynamicContext
{
public:
	// The initial focus: item, at position 1 of 1. Without it the context item is absent.
	void SetContextItem(xdm::Item item);

	// The values of StaticContext::variables, in the same order.
	std::vector<xdm::Sequence> variables;
	Limits limits;
	// Where fn:trace writes; nothing is written when empty.
	std::function<void(const std::string& line)> trace;

	// --- What the evaluator uses. ---

	struct Focus
	{
		const xdm::Item* item = nullptr;  // nullptr: absent
		size_t position = 0;
		size_t size = 0;
	};

	// The context item, position and size; XPDY0002 when the context item is absent.
	const xdm::Item& ContextItem() const;
	size_t Position() const;
	size_t Size() const;
	bool HasContextItem() const { return focus_.item != nullptr; }

	// Sets the focus for its lifetime and puts the one before it back afterwards.
	class FocusScope
	{
	public:
		FocusScope(DynamicContext& dc, const xdm::Item& item, size_t position, size_t size);
		~FocusScope();
		FocusScope(const FocusScope&) = delete;
		FocusScope& operator=(const FocusScope&) = delete;

	private:
		DynamicContext& dc_;
		Focus saved_;
	};

	// The local variable in slot (for, let, some and every bind them).
	xdm::Sequence& Slot(uint32_t slot) { return (*slots_)[slot]; }

	// Counts a step of work: every so often looks at the clock and the cancel flag (KXLM0002).
	void Tick()
	{
		if (++ticks_ >= kTicksPerCheck)
			CheckTime();
	}
	// KXLM0001 when a sequence of length items would be too long.
	void CheckLength(size_t length) const
	{
		if (length > limits.maxSequenceLength)
			TooLong(length);
	}
	// Looks at the clock and the cancel flag now.
	void CheckTime();

	// For Evaluate: begins an evaluation with slotCount local slots, and ends it.
	class EvaluationScope
	{
	public:
		EvaluationScope(DynamicContext& dc, uint32_t slotCount);
		~EvaluationScope();
		EvaluationScope(const EvaluationScope&) = delete;
		EvaluationScope& operator=(const EvaluationScope&) = delete;

	private:
		DynamicContext& dc_;
		std::vector<xdm::Sequence> slots_;
		std::vector<xdm::Sequence>* savedSlots_;
		Focus savedFocus_;
	};

private:
	static constexpr uint32_t kTicksPerCheck = 1024;

	[[noreturn]] void TooLong(size_t length) const;

	std::optional<xdm::Item> initial_;
	Focus focus_;
	std::vector<xdm::Sequence>* slots_ = nullptr;
	uint32_t ticks_ = 0;
	std::optional<std::chrono::steady_clock::time_point> deadline_;
	int evaluations_ = 0;  // nested Evaluate calls
};

}	// namespace kx::xpath
