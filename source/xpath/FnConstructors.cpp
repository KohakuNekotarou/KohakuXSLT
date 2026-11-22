// The constructor functions of the atomic types (F&O 3.1 section 18): xs:T($arg as xs:anyAtomicType?) as xs:T?,
// which casts its argument (a QName's prefix taken from the static context of the call), and those of the
// union types xs:numeric and xs:error.
#include "xpath/Functions.h"

#include "core/Error.h"
#include "xdm/Cast.h"
#include "xdm/Type.h"
#include "xpath/Expr.h"

namespace kx::xpath
{

void RegisterConstructorFunctions(FunctionLibrary& lib)
{
	using xdm::Type;
	for (int i = 0; i <= static_cast<int>(Type::Notation); ++i)
	{
		const Type type = static_cast<Type>(i);
		if (type == Type::AnyAtomic || type == Type::Notation)
			continue;  // abstract: no constructor functions (XPST0017)
		Define(lib, xdm::kXsNamespace, xdm::LocalName(type), {"xs:anyAtomicType?"}, [type](CallContext& call, std::vector<xdm::Sequence>& a) {
			const xdm::Atomic* value = OptionalAtomic(a[0]);
			if (value == nullptr)
				return xdm::Sequence();
			const xdm::PrefixResolver resolver = call.site.namespaces->Resolver();
			return xdm::Sequence{xdm::Cast(*value, type, &resolver)};
		});
	}
	Define(lib, xdm::kXsNamespace, "numeric", {"xs:anyAtomicType?"}, [](CallContext&, std::vector<xdm::Sequence>& a) {
		const xdm::Atomic* value = OptionalAtomic(a[0]);
		if (value == nullptr)
			return xdm::Sequence();
		return xdm::Sequence{xdm::IsNumeric(value->GetType()) ? *value : xdm::Cast(*value, Type::Double, nullptr)};
	});
	Define(lib, xdm::kXsNamespace, "error", {"xs:anyAtomicType?"}, [](CallContext&, std::vector<xdm::Sequence>& a) {
		if (a[0].empty())
			return xdm::Sequence();
		throw XPathError("FORG0001", "no value can be cast to xs:error", 0, 0);
	});
}

}	// namespace kx::xpath
