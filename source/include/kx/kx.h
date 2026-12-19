// Kohaku XSLT - the C++ entry points a plug-in calls, inline over the C entry points of kohaku_xslt.lib
// (kx_c.h). Paths and strings are UTF-8. What is marked noexcept throws nothing; the rest throw only when a
// std::string cannot be made (std::bad_alloc).
#pragma once

#include "kx/kx_c.h"

#include <string>
#include <string_view>

namespace kx
{

namespace detail
{

// A string the library returned, given back to it when this goes - also when a copy of it cannot be made.
struct Returned
{
	explicit Returned(char* s) noexcept : fText(s) {}
	~Returned() { kx_free_string(fText); }
	Returned(const Returned&) = delete;
	Returned& operator=(const Returned&) = delete;
	std::string Text() const { return fText != nullptr ? std::string(fText) : std::string(); }
	char* fText;
};

// The string the library returned, given back to it.
inline std::string Take(char* s)
{
	return Returned(s).Text();
}

}	// namespace detail

// The library's name and version: "Kohaku XSLT <major>.<minor>.<patch>".
inline const char* Version()
{
	return kx_version();
}

// Reads an XML file (any encoding the parser knows) and writes it back out as UTF-8 XML. On failure returns
// false with error set: "<path>:<line>:<column>: <message>" when the input is not well-formed, else what went wrong.
inline bool CopyXmlFile(const std::string& inUtf8Path, const std::string& outUtf8Path, std::string& error)
{
	char* e = nullptr;
	const bool ok = kx_copy_xml_file(inUtf8Path.c_str(), outUtf8Path.c_str(), &e) != 0;
	error = detail::Take(e);
	return ok;
}

// Parses an XML file; false with error set as CopyXmlFile says when it cannot be read or is not well-formed.
inline bool CheckXmlFile(const std::string& utf8Path, std::string& error)
{
	char* e = nullptr;
	const bool ok = kx_check_xml_file(utf8Path.c_str(), &e) != 0;
	error = detail::Take(e);
	return ok;
}

// CopyXmlFile in memory: inBytes written back out as UTF-8 XML into outUtf8. baseUri names the document in error
// messages and is the base for relative external identifiers (with none, relative ones are not read).
inline bool CopyXml(const std::string& inBytes, const std::string& baseUri, std::string& outUtf8, std::string& error)
{
	char* o = nullptr;
	char* e = nullptr;
	const bool ok = kx_copy_xml(inBytes.data(), inBytes.size(), baseUri.c_str(), &o, &e) != 0;
	std::string result = detail::Take(o);
	if (ok)
		outUtf8 = std::move(result);
	error = detail::Take(e);
	return ok;
}

// The requests of kx_c.h with their size set and every other field zero.
struct TransformRequest : kx_transform_request
{
	TransformRequest() noexcept : kx_transform_request{}
	{
		size = sizeof(kx_transform_request);
	}
};

struct XPathRequest : kx_xpath_request
{
	XPathRequest() noexcept : kx_xpath_request{}
	{
		size = sizeof(kx_xpath_request);
	}
};

struct XQueryRequest : kx_xquery_request
{
	XQueryRequest() noexcept : kx_xquery_request{}
	{
		size = sizeof(kx_xquery_request);
	}
};

// The entries of kx_job_result_events, all NULL to begin with.
struct ResultEvents : kx_result_events
{
	ResultEvents() noexcept : kx_result_events{}
	{
		size = sizeof(kx_result_events);
	}
};

// A transformation, an XPath expression or an XQuery query on a thread of the library's own (kx_c.h says what each entry does). It
// is started, looked at now and then with Wait until that is true, and read. Destroying one that still runs stops
// it and waits for its thread. The views last as long as the Job does: they are what a plug-in reads with, since
// they make no string.
class Job
{
public:
	// No job: Wait says at once that it has ended, and it reads as a failure with no error, no result and nothing
	// counted - as kx_c.h has a NULL job.
	Job() noexcept = default;

	static Job Transform(const kx_transform_request& request) noexcept
	{
		return Job(kx_transform_start(&request));
	}

	static Job XPath(const kx_xpath_request& request) noexcept
	{
		return Job(kx_xpath_start(&request));
	}

	static Job XQuery(const kx_xquery_request& request) noexcept
	{
		return Job(kx_xquery_start(&request));
	}

	Job(Job&& other) noexcept : fJob(other.fJob)
	{
		other.fJob = nullptr;
	}

	Job& operator=(Job&& other) noexcept
	{
		if (this != &other)
		{
			kx_job_free(fJob);
			fJob = other.fJob;
			other.fJob = nullptr;
		}
		return *this;
	}

	Job(const Job&) = delete;
	Job& operator=(const Job&) = delete;

	~Job()
	{
		kx_job_free(fJob);
	}

	// Whether the job has ended, waiting at most ms milliseconds for that (0: only a look).
	bool Wait(unsigned int ms) noexcept
	{
		return kx_job_wait(fJob, ms) != 0;
	}

	void Cancel() noexcept
	{
		kx_job_cancel(fJob);
	}

	bool Succeeded() const noexcept
	{
		return kx_job_succeeded(fJob) != 0;
	}

	std::string_view ErrorView() const noexcept
	{
		return View(kx_job_error(fJob));
	}

	std::string_view ErrorCodeView() const noexcept
	{
		return View(kx_job_error_code(fJob));
	}

	std::string_view ErrorFileView() const noexcept
	{
		return View(kx_job_error_file(fJob));
	}

	unsigned int ErrorLine() const noexcept
	{
		return kx_job_error_line(fJob);
	}

	// The principal result's bytes, in the encoding ResultEncodingView names.
	std::string_view ResultView() const noexcept
	{
		size_t length = 0;
		const char* bytes = kx_job_result(fJob, &length);
		return bytes != nullptr ? std::string_view(bytes, length) : std::string_view();
	}

	std::string_view ResultEncodingView() const noexcept
	{
		return View(kx_job_result_encoding(fJob));
	}

	// Whether the transformation read its source as a stream (TransformRequest's stream_source).
	bool Streamed() const noexcept
	{
		return kx_job_streamed(fJob) != 0;
	}

	// 1 one element; 0 nothing; 2 text at the top; 3 two elements or more; 4 no tree; -1 no result.
	int Shape() const noexcept
	{
		return kx_job_result_shape(fJob);
	}

	// The principal result's nodes to events, in document order; false when there is no tree to give.
	bool Events(const kx_result_events& events, void* context) const noexcept
	{
		return kx_job_result_events(fJob, &events, context) != 0;
	}

	size_t SecondaryCount() const noexcept
	{
		return kx_job_secondary_count(fJob);
	}

	std::string_view SecondaryUriView(size_t index) const noexcept
	{
		return View(kx_job_secondary_uri(fJob, index));
	}

	std::string_view SecondaryView(size_t index) const noexcept
	{
		size_t length = 0;
		const char* bytes = kx_job_secondary(fJob, index, &length);
		return bytes != nullptr ? std::string_view(bytes, length) : std::string_view();
	}

	std::string_view SecondaryEncodingView(size_t index) const noexcept
	{
		return View(kx_job_secondary_encoding(fJob, index));
	}

	size_t MessageCount() const noexcept
	{
		return kx_job_message_count(fJob);
	}

	// Message index; *terminated (when given) says whether it ended the transformation.
	std::string_view MessageView(size_t index, bool* terminated = nullptr) const noexcept
	{
		int ended = 0;
		const char* text = kx_job_message(fJob, index, &ended);
		if (terminated != nullptr)
			*terminated = ended != 0;
		return View(text);
	}

	size_t WarningCount() const noexcept
	{
		return kx_job_warning_count(fJob);
	}

	std::string_view WarningView(size_t index) const noexcept
	{
		return View(kx_job_warning(fJob, index));
	}

	// Copies of the views.
	std::string Error() const
	{
		return std::string(ErrorView());
	}

	std::string ErrorCode() const
	{
		return std::string(ErrorCodeView());
	}

	std::string Result() const
	{
		return std::string(ResultView());
	}

private:
	explicit Job(kx_job* job) noexcept : fJob(job)
	{
	}

	static std::string_view View(const char* text) noexcept
	{
		return text != nullptr ? std::string_view(text) : std::string_view();
	}

	kx_job* fJob = nullptr;
};

// The version the stylesheet in the file says it is written for ("1.0", "3.0" ...) into version; false with error
// set for a file that cannot be read or is no stylesheet. Reads the start of the file on the calling thread: as far
// as the start tag of its outermost element, whatever the size of the file.
inline bool StylesheetVersion(const std::string& utf8Path, std::string& version, std::string& error)
{
	char* e = nullptr;
	const detail::Returned v(kx_stylesheet_version(utf8Path.c_str(), &e));
	const detail::Returned failed(e);
	version = v.Text();
	error = failed.Text();
	return v.fText != nullptr;
}

// The path to write the secondary result whose URI is uri to, when the principal result goes to the file
// principalUtf8Path, into path; false with error set for a URI not to be written there (out of the principal
// result's folder, on another drive or machine, a device, a name with ':', not file:). Two URIs can name one file:
// compare the paths without case before writing any.
inline bool SecondaryPath(const std::string& principalUtf8Path, const std::string& uri, std::string& path, std::string& error)
{
	char* e = nullptr;
	const detail::Returned p(kx_secondary_path(principalUtf8Path.c_str(), uri.c_str(), &e));
	const detail::Returned failed(e);
	path = p.Text();
	error = failed.Text();
	return p.fText != nullptr;
}

}	// namespace kx
