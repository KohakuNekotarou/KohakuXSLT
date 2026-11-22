#include "xpath/Context.h"

#include "core/Error.h"
#include "xdm/Type.h"
#include "xml/NamePool.h"

namespace kx::xpath
{

StaticContext::StaticContext() : defaultFunctionNamespace(kFnNamespace)
{
	namespaces = {
		{"xml", kXmlNamespace},		{"xs", xdm::kXsNamespace},	{"xsi", kXsiNamespace},		{"fn", kFnNamespace},
		{"math", kMathNamespace}, {"map", kMapNamespace}, {"array", kArrayNamespace}, {"err", kErrNamespace},
	};
}

bool StaticContext::ResolvePrefix(std::string_view prefix, std::string& uri) const
{
	if (prefix.empty())
	{
		uri = defaultElementNamespace;
		return true;
	}
	if (prefix == "xml")
	{
		uri = kXmlNamespace;
		return true;
	}
	const auto it = namespaces.find(std::string(prefix));
	if (it == namespaces.end() || it->second.empty())
		return false;
	uri = it->second;
	return true;
}

void DynamicContext::SetContextItem(xdm::Item item)
{
	initial_ = std::move(item);
}

const xdm::Item& DynamicContext::ContextItem() const
{
	if (focus_.item == nullptr)
		throw XPathError("XPDY0002", "the context item is absent", 0, 0);
	return *focus_.item;
}

size_t DynamicContext::Position() const
{
	if (focus_.item == nullptr)
		throw XPathError("XPDY0002", "the context position is absent", 0, 0);
	return focus_.position;
}

size_t DynamicContext::Size() const
{
	if (focus_.item == nullptr)
		throw XPathError("XPDY0002", "the context size is absent", 0, 0);
	return focus_.size;
}

DynamicContext::FocusScope::FocusScope(DynamicContext& dc, const xdm::Item& item, size_t position, size_t size)
	: dc_(dc), saved_(dc.focus_)
{
	dc.focus_ = Focus{&item, position, size};
}

DynamicContext::FocusScope::~FocusScope()
{
	dc_.focus_ = saved_;
}

void DynamicContext::CheckTime()
{
	ticks_ = 0;
	if (limits.cancel != nullptr && limits.cancel->load())
		throw XPathError("KXLM0002", "the evaluation was cancelled", 0, 0);
	if (deadline_ && std::chrono::steady_clock::now() > *deadline_)
		throw XPathError("KXLM0002", "the evaluation ran past its time limit of " + std::to_string(limits.timeLimitMs) + " ms", 0, 0);
}

void DynamicContext::TooLong(size_t length) const
{
	throw XPathError("KXLM0001",
					 "a sequence of " + std::to_string(length) + " items is longer than the limit of " +
						 std::to_string(limits.maxSequenceLength),
					 0, 0);
}

DynamicContext::EvaluationScope::EvaluationScope(DynamicContext& dc, uint32_t slotCount)
	: dc_(dc), slots_(slotCount), savedSlots_(dc.slots_), savedFocus_(dc.focus_)
{
	if (dc.limits.cancel != nullptr && dc.limits.cancel->load())
		throw XPathError("KXLM0002", "the evaluation was cancelled", 0, 0);
	if (dc.evaluations_ == 0)
	{
		dc.ticks_ = 0;
		dc.deadline_.reset();
		if (dc.limits.timeLimitMs > 0)
			dc.deadline_ = std::chrono::steady_clock::now() + std::chrono::milliseconds(dc.limits.timeLimitMs);
	}
	++dc.evaluations_;
	dc.slots_ = &slots_;
	dc.focus_ = dc.initial_ ? Focus{&*dc.initial_, 1, 1} : Focus{};
}

DynamicContext::EvaluationScope::~EvaluationScope()
{
	dc_.slots_ = savedSlots_;
	dc_.focus_ = savedFocus_;
	--dc_.evaluations_;
}

}	// namespace kx::xpath
