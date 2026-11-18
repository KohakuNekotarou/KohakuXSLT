// Reading and writing whole files by UTF-8 path (the wide Windows API underneath, so any path works).
#pragma once

#include <string>
#include <string_view>

namespace kx::host
{

bool ReadFile(const std::string& utf8Path, std::string& bytes, std::string& error);
bool WriteFile(const std::string& utf8Path, std::string_view bytes, std::string& error);

}	// namespace kx::host
