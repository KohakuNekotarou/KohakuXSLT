// A small test framework for kxtest: tests register themselves at static-initialization time and
// a failed check is recorded without stopping the test, so one run reports every broken check.
#pragma once

#include <sstream>
#include <string>
#include <type_traits>
#include <utility>
#include <vector>

namespace kxtest
{

struct TestCase
{
	const char* name;
	void (*fn)();
	const char* file;
	int line;
};

std::vector<TestCase>& Registry();

struct Registrar
{
	Registrar(const char* name, void (*fn)(), const char* file, int line);
};

// Records a failed check against the test that is running.
void ReportFailure(const char* file, int line, const std::string& message);

template <typename T, typename = void>
struct IsPrintable : std::false_type
{
};

template <typename T>
struct IsPrintable<T, std::void_t<decltype(std::declval<std::ostream&>() << std::declval<const T&>())>> : std::true_type
{
};

template <typename T>
std::string Show(const T& value)
{
	if constexpr (std::is_same_v<T, char32_t>)
	{
		std::ostringstream o;
		o << "U+" << std::hex << std::uppercase << static_cast<unsigned long>(value);
		return o.str();
	}
	else if constexpr (std::is_same_v<T, bool>)
	{
		return value ? "true" : "false";
	}
	else if constexpr (std::is_enum_v<T>)
	{
		return std::to_string(static_cast<long long>(value));
	}
	else if constexpr (IsPrintable<T>::value)
	{
		std::ostringstream o;
		o << value;
		return o.str();
	}
	else
	{
		return "(not printable)";
	}
}

template <typename A, typename B>
std::string DescribeEq(const char* text, const A& a, const B& b)
{
	return std::string("CHECK_EQ(") + text + "): left " + Show(a) + ", right " + Show(b);
}

}	// namespace kxtest

#define KX_TEST(name)                                                                \
	static void name();                                                              \
	static ::kxtest::Registrar name##_registrar(#name, &name, __FILE__, __LINE__); \
	static void name()

#define KX_CHECK(cond)                                                          \
	do                                                                          \
	{                                                                           \
		if (!(cond))                                                            \
			::kxtest::ReportFailure(__FILE__, __LINE__, "CHECK(" #cond ")"); \
	} while (0)

#define KX_CHECK_EQ(a, b)                                                                              \
	do                                                                                                 \
	{                                                                                                  \
		const auto& kx_left_ = (a);                                                                    \
		const auto& kx_right_ = (b);                                                                   \
		if (!(kx_left_ == kx_right_))                                                                  \
			::kxtest::ReportFailure(__FILE__, __LINE__, ::kxtest::DescribeEq(#a ", " #b, kx_left_, kx_right_)); \
	} while (0)

#define KX_CHECK_THROWS(expr, Type)                                                                \
	do                                                                                             \
	{                                                                                              \
		bool kx_thrown_ = false;                                                                   \
		try                                                                                        \
		{                                                                                          \
			(void)(expr);                                                                          \
		}                                                                                          \
		catch (const Type&)                                                                        \
		{                                                                                          \
			kx_thrown_ = true;                                                                     \
		}                                                                                          \
		catch (...)                                                                                \
		{                                                                                          \
		}                                                                                          \
		if (!kx_thrown_)                                                                           \
			::kxtest::ReportFailure(__FILE__, __LINE__, "CHECK_THROWS(" #expr ", " #Type ")"); \
	} while (0)
