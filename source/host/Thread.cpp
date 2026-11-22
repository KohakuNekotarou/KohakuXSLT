#include "host/Thread.h"

#include <windows.h>

#include <process.h>

#include <exception>
#include <stdexcept>

namespace kx::host
{

void RunWithStack(size_t stackBytes, const std::function<void()>& work)
{
	struct Job
	{
		const std::function<void()>* work;
		std::exception_ptr error;
	};
	Job job{&work, nullptr};
	const auto entry = [](void* p) -> unsigned {
		Job& j = *static_cast<Job*>(p);
		try
		{
			(*j.work)();
		}
		catch (...)
		{
			j.error = std::current_exception();
		}
		return 0;
	};
	const uintptr_t thread =
		_beginthreadex(nullptr, static_cast<unsigned>(stackBytes), entry, &job, STACK_SIZE_PARAM_IS_A_RESERVATION, nullptr);
	if (thread == 0)
		throw std::runtime_error("no thread could be started");
	WaitForSingleObject(reinterpret_cast<HANDLE>(thread), INFINITE);
	CloseHandle(reinterpret_cast<HANDLE>(thread));
	if (job.error)
		std::rethrow_exception(job.error);
}

}	// namespace kx::host
