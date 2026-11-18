#include "core/Error.h"

#include <utility>

namespace kx
{

XmlError::XmlError(std::string code_, std::string message, std::string uri_, uint32_t line_, uint32_t column_)
	: std::runtime_error(std::move(message)), code(std::move(code_)), uri(std::move(uri_)), line(line_), column(column_)
{
}

std::string XmlError::Describe() const
{
	std::string s;
	if (!uri.empty())
		s += uri + ":";
	s += std::to_string(line) + ":" + std::to_string(column) + ": " + what();
	return s;
}

XPathError::XPathError(std::string code_, std::string message, uint32_t line_, uint32_t column_)
	: std::runtime_error(std::move(message)), code(std::move(code_)), line(line_), column(column_)
{
}

std::string XPathError::Describe() const
{
	std::string s;
	if (line != 0)
		s += std::to_string(line) + ":" + std::to_string(column) + ": ";
	s += code + ": " + what();
	return s;
}

}	// namespace kx
