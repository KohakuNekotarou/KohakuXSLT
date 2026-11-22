// Running work on a thread of its own, for the stack it needs.
#pragma once

#include <cstddef>
#include <functional>

namespace kx::host
{

// Runs work on a new thread whose stack reserves stackBytes, and waits for it to end. What work throws is
// thrown again here. Throws std::runtime_error when no thread can be made.
void RunWithStack(size_t stackBytes, const std::function<void()>& work);

}	// namespace kx::host
