// Calls the C entry points of kohaku_xslt.lib the way an InDesign plug-in does: compiled by MSVC 14.42 with the
// plug-ins' switches (/MD /EHsc /vmg /std:c++17), through kx.h as KohakuTest calls it. Exit code 1 when a check
// failed. build/build.ps1 builds and runs it.
#include "kx/kx.h"

#include <chrono>
#include <cstddef>
#include <cstdio>
#include <cstring>
#include <filesystem>
#include <fstream>
#include <initializer_list>
#include <iterator>
#include <string>
#include <string_view>

namespace
{

int failed = 0;

void Check(bool ok, const char* what)
{
	if (!ok)
	{
		std::printf("FAIL %s\n", what);
		++failed;
	}
}

// Check that got is want, saying what it is when it is not.
void Same(std::string_view got, std::string_view want, const char* what)
{
	if (got != want)
	{
		std::printf("FAIL %s: \"%.*s\"\n", what, static_cast<int>(got.size()), got.data());
		++failed;
	}
}

bool Contains(const std::string& s, const char* part)
{
	return s.find(part) != std::string::npos;
}

std::filesystem::path Utf8Path(const std::string& utf8)
{
	return std::filesystem::u8path(utf8);
}

void WriteBytes(const std::string& utf8Path, const std::string& bytes)
{
	std::ofstream file(Utf8Path(utf8Path), std::ios::binary);
	file << bytes;
}

std::string ReadBytes(const std::string& utf8Path)
{
	std::ifstream file(Utf8Path(utf8Path), std::ios::binary);
	return std::string(std::istreambuf_iterator<char>(file), std::istreambuf_iterator<char>());
}

const char* const kAid = "http://ns.adobe.com/AdobeInDesign/4.0/";
const char* const kXsl = "xmlns:xsl=\"http://www.w3.org/1999/XSL/Transform\"";
const char* const kSpin = "<r><xsl:value-of select=\"count(for $i in 1 to 1000000, $j in 1 to 1000000 return 1[$i = -1])\"/></r>";

// A stylesheet whose initial template (also the rule for the document node) holds body.
std::string Sheet(const std::string& declarations, const std::string& body)
{
	return std::string("<xsl:stylesheet version=\"3.0\" ") + kXsl + "><xsl:output omit-xml-declaration=\"yes\"/>" + declarations +
		"<xsl:template match=\"/\" name=\"xsl:initial-template\">" + body + "</xsl:template></xsl:stylesheet>";
}

double SecondsSince(std::chrono::steady_clock::time_point start)
{
	return std::chrono::duration<double>(std::chrono::steady_clock::now() - start).count();
}

// Whether the job ends within the seconds given.
bool Ended(kx::Job& job, unsigned int seconds = 60)
{
	for (unsigned int i = 0; i < seconds * 20; ++i)
	{
		if (job.Wait(50))
			return true;
	}
	return false;
}

// The job of the stylesheet written to name in folder, ended.
kx::Job Ran(const std::string& folder, const char* name, const std::string& sheet, kx::TransformRequest request = kx::TransformRequest())
{
	const std::string path = folder + "\\" + name;
	WriteBytes(path, sheet);
	request.stylesheet_path = path.c_str();
	kx::Job job = kx::Job::Transform(request);
	Check(Ended(job), name);
	return job;
}

bool EndsWith(std::string_view s, std::string_view tail)
{
	return s.size() >= tail.size() && s.substr(s.size() - tail.size()) == tail;
}

// The events of a result written one after another.
struct Recorder
{
	std::string log;
	int starts = 0;
};

std::string QName(const char* uri, const char* prefix, const char* local)
{
	std::string name = *prefix != 0 ? std::string(prefix) + ":" + local : std::string(local);
	if (*uri != 0)
		name += std::string("{") + uri + "}";
	return name;
}

void OnStart(void* context, const char* uri, const char* prefix, const char* local)
{
	Recorder* recorder = static_cast<Recorder*>(context);
	recorder->log += "<" + QName(uri, prefix, local) + " ";
	++recorder->starts;
}

void OnNamespace(void* context, const char* prefix, const char* uri)
{
	static_cast<Recorder*>(context)->log += std::string("xmlns:") + prefix + "=" + uri + " ";
}

void OnAttribute(void* context, const char* uri, const char* prefix, const char* local, const char* value, size_t length)
{
	static_cast<Recorder*>(context)->log += "@" + QName(uri, prefix, local) + "=" + std::string(value, length) + " ";
}

void OnCharacters(void* context, const char* text, size_t length)
{
	static_cast<Recorder*>(context)->log += "'" + std::string(text, length) + "' ";
}

void OnComment(void* context, const char* text, size_t length)
{
	static_cast<Recorder*>(context)->log += "<!--" + std::string(text, length) + "--> ";
}

void OnInstruction(void* context, const char* target, const char* data, size_t length)
{
	static_cast<Recorder*>(context)->log += std::string("<?") + target + " " + std::string(data, length) + "?> ";
}

void OnEnd(void* context)
{
	static_cast<Recorder*>(context)->log += "/ ";
}

kx::ResultEvents AllEvents()
{
	kx::ResultEvents events;
	events.start_element = OnStart;
	events.namespace_declaration = OnNamespace;
	events.attribute = OnAttribute;
	events.characters = OnCharacters;
	events.comment = OnComment;
	events.processing_instruction = OnInstruction;
	events.end_element = OnEnd;
	return events;
}

// A transformation: its result, its parameters, its sources, its encodings.
void Transformations(const std::string& folder)
{
	const std::string source = "<d><e/><e/></d>";
	{
		kx::TransformRequest request;
		request.source_bytes = source.data();
		request.source_length = source.size();
		request.source_base_uri = "mem:source.xml";
		const kx_param params[] = { { "p", "v" }, { "Q{urn:x}q", "w" } };
		request.params = params;
		request.param_count = 2;
		kx::Job job = Ran(folder, "ok.xsl", Sheet("<xsl:param name=\"p\"/><xsl:param name=\"Q{urn:x}q\"/>", "<r n=\"{count(//e)}\" p=\"{$p}\"><xsl:value-of select=\"$Q{urn:x}q\"/></r>"), request);
		Check(job.Succeeded(), "a transformation succeeds");
		Check(job.ResultView() == "<r n=\"2\" p=\"v\">w</r>", "its result, with its parameters");
		Check(job.Result() == "<r n=\"2\" p=\"v\">w</r>" && job.Error().empty() && job.ErrorCode().empty(), "and the copies of the views");
		Same(job.ResultEncodingView(), "UTF-8", "in UTF-8");
		Check(job.Shape() == 1, "one element");
		Check(job.ErrorView().empty() && job.ErrorCodeView().empty() && job.ErrorFileView().empty() && job.ErrorLine() == 0, "with no error");
		Check(job.Wait(0), "an ended job stays ended");
	}
	{
		// The source in a file with a Japanese name; the result in UTF-16.
		const std::string in = folder + "\\\xE6\x97\xA5\xE6\x9C\xAC job.xml";
		WriteBytes(in, "<?xml version=\"1.0\" encoding=\"Shift_JIS\"?><a>\x93\xFA</a>");
		kx::TransformRequest request;
		request.source_path = in.c_str();
		kx::Job job = Ran(folder, "\xE6\x97\xA5\xE6\x9C\xAC job.xsl", Sheet("", "<r><xsl:value-of select=\".\"/></r>"), request);
		Check(job.ResultView() == "<r>\xE6\x97\xA5</r>", "a Shift_JIS source at a Japanese path");
		kx::Job wide = Ran(folder, "utf16.xsl", Sheet("<xsl:output encoding=\"UTF-16\"/>", "<r/>"));
		Check(wide.ResultEncodingView() == "UTF-16" && wide.ResultView().find(std::string_view("\0<\0r", 4)) != std::string_view::npos, "a result in UTF-16");
	}
	{
		// The ways in.
		kx::TransformRequest named;
		named.initial_template = "go";
		Check(Ran(folder, "named.xsl", Sheet("<xsl:template name=\"go\"><t/></xsl:template>", "<r/>"), named).ResultView() == "<t/>", "an initial template");
		kx::TransformRequest mode;
		mode.source_bytes = source.data();
		mode.source_length = source.size();
		mode.initial_mode = "m";
		Check(Ran(folder, "mode.xsl", Sheet("<xsl:template match=\"/\" mode=\"m\"><m/></xsl:template>", "<r/>"), mode).ResultView() == "<m/>", "an initial mode");
		// What may be forbidden.
		kx::TransformRequest forbidding;
		forbidding.forbid_evaluate = 1;
		forbidding.forbid_transform = 1;
		Check(Ran(folder, "evaluate.xsl", Sheet("", "<r><xsl:evaluate xpath=\"'1'\"/></r>")).ResultView() == "<r>1</r>", "xsl:evaluate is there");
		Check(Ran(folder, "evaluate.xsl", Sheet("", "<r><xsl:evaluate xpath=\"'1'\"/></r>"), forbidding).ErrorCodeView() == "XTDE3175", "unless it is forbidden");
		Check(Ran(folder, "transform.xsl", Sheet("", "<r><xsl:sequence select=\"transform(map{})\"/></r>")).ErrorCodeView() != "FOXT0004", "fn:transform is there");
		Check(Ran(folder, "transform.xsl", Sheet("", "<r><xsl:sequence select=\"transform(map{})\"/></r>"), forbidding).ErrorCodeView() == "FOXT0004", "unless it is forbidden");
	}
	{
		// Secondary results come back; none is written.
		kx::TransformRequest request;
		request.base_output_uri = "file:///C:/kx-no-such-folder/a.xml";
		kx::Job job = Ran(folder, "secondary.xsl", Sheet("", "<r/><xsl:result-document href=\"b.xml\"><s/></xsl:result-document>"), request);
		Check(job.Succeeded() && job.ResultView() == "<r/>" && job.SecondaryCount() == 1, "a secondary result");
		Same(job.SecondaryUriView(0), "file:///C:/kx-no-such-folder/b.xml", "its URI");
		Same(job.SecondaryView(0), "<s/>", "its bytes");
		Same(job.SecondaryEncodingView(0), "UTF-8", "its encoding");
		Check(job.SecondaryUriView(1).empty() && job.SecondaryView(1).empty() && job.SecondaryEncodingView(1).empty(), "none past the last");
		Check(job.WarningCount() == 0 && job.WarningView(0).empty(), "and no warning");
	}
}

// Errors: where they are, the messages before them, the limits, stopping.
void Failures(const std::string& folder)
{
	{
		const std::string typo = std::string("<xsl:stylesheet version=\"3.0\" ") + kXsl + ">\n<xsl:template name=\"xsl:initial-template\">\n<xsl:valu-of select=\"1\"/>\n</xsl:template>\n</xsl:stylesheet>";
		kx::Job job = Ran(folder, "typo.xsl", typo);
		Check(!job.Succeeded() && job.ErrorCodeView() == "XTSE0010", "a misspelt instruction is XTSE0010");
		Check(Contains(job.Error(), "typo.xsl:3: XTSE0010: "), "the error names its file and line");
		Check(job.ErrorLine() == 3 && job.ErrorFileView().substr(0, 8) == "file:///" && EndsWith(job.ErrorFileView(), "/typo.xsl"), "and gives them apart");
		Check(job.ResultView().empty() && job.Shape() == -1 && job.MessageCount() == 0, "a failed job has no result");
		Recorder recorder;
		Check(!job.Events(AllEvents(), &recorder) && recorder.log.empty(), "and no events");
	}
	{
		const std::string broken = "<a>\n<b></a>";
		kx::TransformRequest request;
		request.source_bytes = broken.data();
		request.source_length = broken.size();
		request.source_base_uri = "mem:broken.xml";
		kx::Job job = Ran(folder, "ok.xsl", Sheet("", "<r/>"), request);
		Check(job.ErrorCodeView() == "XML-WF" && Contains(job.Error(), "mem:broken.xml:2:4: "), "a source that is not well-formed names its line and column");
		Check(job.ErrorFileView() == "mem:broken.xml" && job.ErrorLine() == 2, "and gives its place apart");
		kx::TransformRequest missing;
		const std::string nowhere = folder + "\\no such source.xml";
		missing.source_path = nowhere.c_str();
		Check(Ran(folder, "ok.xsl", Sheet("", "<r/>"), missing).ErrorCodeView() == "KXIO0001", "a missing source is KXIO0001");
	}
	{
		// Messages, also of a transformation that failed.
		kx::Job said = Ran(folder, "message.xsl", Sheet("", "<xsl:message>one</xsl:message><r/>"));
		bool terminated = true;
		Check(said.Succeeded() && said.MessageCount() == 1 && said.MessageView(0, &terminated) == "one" && !terminated, "a message");
		kx::Job ended = Ran(folder, "terminate.xsl", Sheet("", "<xsl:message>one</xsl:message><xsl:message terminate=\"yes\">two</xsl:message><r/>"));
		Check(!ended.Succeeded() && ended.ErrorCodeView() == "XTMM9000" && ended.MessageCount() == 2, "a terminating message fails the job, which keeps its messages");
		Check(ended.MessageView(0, &terminated) == "one" && !terminated, "the first of them");
		Check(ended.MessageView(1, &terminated) == "two" && terminated, "and the terminating one");
		Check(ended.MessageView(2, &terminated).empty() && !terminated && ended.MessageView(1) == "two", "none past the last");
	}
	{
		// The limits.
		kx::TransformRequest small;
		small.max_bytes = 1 << 20;
		const std::string huge = "<r><xsl:for-each select=\"1 to 1000000\"><xsl:for-each select=\"1 to 1000000\"><e a=\"1\">text text text text text text text text</e></xsl:for-each></xsl:for-each></r>";
		Check(Ran(folder, "huge.xsl", Sheet("", huge), small).ErrorCodeView() == "KXLM0003", "a megabyte is not enough for a huge result");
		// What a job holds counts too, though nothing counts it as made: 300 calls, each with its copy of 20,000 integers.
		const std::string handed = "<xsl:template name=\"a\"><xsl:param name=\"s\"/><xsl:param name=\"d\"/><xsl:if test=\"$d lt 300\"><xsl:call-template name=\"a\"><xsl:with-param name=\"s\" select=\"$s\"/><xsl:with-param name=\"d\" select=\"$d + 1\"/></xsl:call-template></xsl:if></xsl:template>";
		const std::string down = "<xsl:call-template name=\"a\"><xsl:with-param name=\"s\" select=\"1 to 20000\"/><xsl:with-param name=\"d\" select=\"1\"/></xsl:call-template>";
		small.max_bytes = 4 << 20;
		Check(Ran(folder, "held.xsl", Sheet(handed, down), small).ErrorCodeView() == "KXLM0003", "nor four megabytes for what 300 calls hold");
		// A source in memory that is more than the job may hold is not copied: the job has ended before it began.
		const std::string long_source = "<a>" + std::string(9 << 20, 'x') + "</a>";
		small.source_bytes = long_source.data();
		small.source_length = long_source.size();
		kx::Job refused = Ran(folder, "long.xsl", Sheet("", "<r/>"), small);
		Check(refused.ErrorCodeView() == "KXLM0003" && Contains(refused.Error(), "KXLM0003: the source document is "), "nor for a source of nine");
		kx::TransformRequest brief;
		brief.time_limit_ms = 300;
		const std::chrono::steady_clock::time_point start = std::chrono::steady_clock::now();
		Check(Ran(folder, "spin.xsl", Sheet("", kSpin), brief).ErrorCodeView() == "KXLM0002" && SecondsSince(start) < 5.0, "a time limit ends a job that spins");
	}
	{
		// Stopping one, and freeing one that runs.
		const std::string path = folder + "\\spin.xsl";
		kx::TransformRequest request;
		request.stylesheet_path = path.c_str();
		kx::Job job = kx::Job::Transform(request);
		Check(!job.Wait(200), "a spinning job runs on");
		Check(!job.Succeeded() && job.ErrorView().empty() && job.Shape() == -1 && job.ResultView().empty(), "a running job reads as nothing yet");
		std::chrono::steady_clock::time_point start = std::chrono::steady_clock::now();
		job.Cancel();
		Check(Ended(job, 2) && SecondsSince(start) < 2.0, "it stops within two seconds of being asked");
		Check(job.ErrorCodeView() == "KXLM0002", "with KXLM0002");
		job.Cancel();
		Check(job.ErrorCodeView() == "KXLM0002", "asking again changes nothing");
		start = std::chrono::steady_clock::now();
		{
			kx::Job abandoned = kx::Job::Transform(request);
			Check(!abandoned.Wait(100), "another runs");
		}
		Check(SecondsSince(start) < 3.0, "freeing a running job stops it");
		kx::Job moved = kx::Job::Transform(request);
		kx::Job holder(std::move(moved));
		Check(moved.Wait(0) && !moved.Succeeded(), "a job moved from is no job");
		holder = kx::Job();
	}
}

// The shape of a result and its events.
void Shapes(const std::string& folder)
{
	const std::string apart = "<xsl:output build-tree=\"no\"/>";
	Check(Ran(folder, "shape.xsl", Sheet("", "<r/>")).Shape() == 1, "one element");
	Check(Ran(folder, "shape.xsl", Sheet("", "<xsl:comment>only</xsl:comment>")).Shape() == 0, "nothing");
	Check(Ran(folder, "shape.xsl", Sheet("", "just text")).Shape() == 2, "text at the top");
	Check(Ran(folder, "shape.xsl", Sheet("", "<a/><b/>")).Shape() == 3, "two elements");
	Check(Ran(folder, "shape.xsl", Sheet(apart, "<a/><b/>")).Shape() == 3, "two elements apart");
	{
		kx::Job map = Ran(folder, "shape.xsl", Sheet("<xsl:output method=\"json\" build-tree=\"no\"/>", "<xsl:sequence select=\"map{'a': 1}\"/>"));
		Recorder recorder;
		Check(map.Succeeded() && map.Shape() == 4 && map.ResultView() == "{\"a\":1}", "a map is no tree");
		Check(!map.Events(AllEvents(), &recorder) && recorder.log.empty(), "and has no events");
	}
	const std::string body = std::string("<xsl:comment>before</xsl:comment><Root xmlns:aid=\"") + kAid + "\"><p aid:pstyle=\"Body\" n=\"1\">text<b/></p>" +
		"<xsl:processing-instruction name=\"pi\">data</xsl:processing-instruction><e xmlns=\"urn:e\"/></Root>";
	const std::string expected = std::string("<!--before--> <Root xmlns:aid=") + kAid + " <p @aid:pstyle{" + kAid + "}=Body @n=1 'text' <b / / <?pi data?> <e{urn:e} xmlns:=urn:e / / ";
	{
		kx::Job job = Ran(folder, "events.xsl", Sheet("", body));
		Recorder recorder;
		Check(job.Shape() == 1 && job.Events(AllEvents(), &recorder), "a tree has events");
		Check(recorder.log == expected, "in document order, with the namespaced attribute");
		if (recorder.log != expected)
			std::printf("  events: %s\n", recorder.log.c_str());
		Check(recorder.starts == 4, "four elements");
		// An entry that is NULL is not called; one past the size given is not read.
		Recorder text;
		kx::ResultEvents only;
		only.characters = OnCharacters;
		Check(job.Events(only, &text) && text.log == "'text' ", "only the entries given are called");
		Recorder counted;
		kx::ResultEvents older = AllEvents();
		older.size = offsetof(kx_result_events, namespace_declaration);
		Check(job.Events(older, &counted) && counted.starts == 4 && counted.log == "<Root <p <b <e{urn:e} ", "an older, shorter table");
		Check(kx_job_result_events(nullptr, &older, &counted) == 0, "no job, no events");
	}
	{
		// The element alone brings the namespaces it has in scope.
		kx::Job job = Ran(folder, "events.xsl", Sheet(apart, body));
		Recorder recorder;
		Check(job.Events(AllEvents(), &recorder) && recorder.log == expected, "the same apart");
	}
}

// A sink that keeps what it is given, as a caller writing each result to its own file would.
struct Kept
{
	std::string log;
	std::string results[4];
	int opened = 0;
	bool refuse = false;
};

void* OnOpen(void* context, const char* uri, const char* encoding)
{
	Kept& kept = *static_cast<Kept*>(context);
	if (kept.refuse || kept.opened == 4)
		return nullptr;
	kept.log += std::string("open ") + uri + " " + encoding + "; ";
	return &kept.results[kept.opened++];
}

int OnWrite(void*, void* result, const char* bytes, size_t length)
{
	static_cast<std::string*>(result)->append(bytes, length);
	return 1;
}

void OnClose(void* context, void* result, int complete)
{
	Kept& kept = *static_cast<Kept*>(context);
	kept.log += "close " + std::to_string(static_cast<std::string*>(result) - kept.results) + (complete != 0 ? " whole; " : " cut; ");
}

// Results written to the caller's sink as they are made, from a source read as a stream.
void Sinks(const std::string& folder)
{
	const std::string source = folder + "\\stream.xml";
	WriteBytes(source, "<doc><p>a</p><p>b</p></doc>");
	const std::string streamed = std::string("<xsl:stylesheet version=\"3.0\" ") + kXsl + "><xsl:output omit-xml-declaration=\"yes\"/>"
		"<xsl:mode streamable=\"yes\" on-no-match=\"shallow-copy\"/><xsl:template match=\"p\"><q><xsl:value-of select=\".\"/></q></xsl:template></xsl:stylesheet>";
	kx_output_sink sink = {};
	sink.size = sizeof(kx_output_sink);
	sink.open = OnOpen;
	sink.write = OnWrite;
	sink.close = OnClose;
	const auto request = [&](Kept& kept)
	{
		kx::TransformRequest r;
		r.source_path = source.c_str();
		r.base_output_uri = "file:///C:/out/main.xml";
		r.stream_source = 1;
		r.output_sink = &sink;
		r.output_context = &kept;
		return r;
	};
	{
		Kept kept;
		kx::Job job = Ran(folder, "stream.xsl", streamed, request(kept));
		Check(job.Succeeded() && job.Streamed(), "a streamable stylesheet reads its source as a stream");
		Same(kept.log, "open file:///C:/out/main.xml UTF-8; close 0 whole; ", "the sink takes the principal result");
		Same(kept.results[0], "<doc><q>a</q><q>b</q></doc>", "as it was made");
		Check(job.ResultView().empty(), "and the job keeps none of it");
	}
	{
		Kept kept;
		kept.refuse = true;
		kx::Job job = Ran(folder, "stream.xsl", streamed, request(kept));
		Check(!job.Succeeded() && job.ErrorCodeView() == "KXIO0004" && kept.log.empty(), "a result the sink does not take ends the job");
	}
	{
		Kept kept;
		kx::Job job = Ran(folder, "fails.xsl", Sheet("", "<r><xsl:result-document href=\"s.xml\"><s/></xsl:result-document><xsl:value-of select=\"error()\"/></r>"), request(kept));
		Check(!job.Succeeded() && !job.Streamed(), "a stylesheet with a template to start from reads a tree");
		Check(kept.log.find(" cut; ") != std::string::npos || kept.log.find("open") == std::string::npos, "a result the job did not finish is closed as cut");
	}
}

// Requests that are none, and reading what is not there.
void Refusals(const std::string& folder)
{
	const std::string path = folder + "\\ok.xsl";
	const auto refused = [](const kx_transform_request* request, const char* what)
	{
		kx_job* job = kx_transform_start(request);
		Check(job != nullptr && kx_job_wait(job, 0) == 1 && kx_job_succeeded(job) == 0 && std::strcmp(kx_job_error_code(job), "KXIO0002") == 0, what);
		Check(job != nullptr && std::strncmp(kx_job_error(job), "KXIO0002: ", 10) == 0, "and says why");
		kx_job_free(job);
	};
	refused(nullptr, "a NULL request is refused");
	kx_transform_request none = {};
	refused(&none, "a request of no size is refused");
	kx::TransformRequest notUtf8;
	notUtf8.stylesheet_path = "\xFF\xFE.xsl";
	refused(&notUtf8, "a path that is not UTF-8 is refused");
	kx::TransformRequest both;
	both.stylesheet_path = path.c_str();
	both.initial_template = "a";
	both.initial_mode = "b";
	refused(&both, "a template and a mode are refused");
	kx::TransformRequest badName;
	badName.stylesheet_path = path.c_str();
	const kx_param params[] = { { "1x", "v" } };
	badName.params = params;
	badName.param_count = 1;
	refused(&badName, "a parameter whose name is none is refused");
	kx::TransformRequest twoSources;
	twoSources.stylesheet_path = path.c_str();
	twoSources.source_path = path.c_str();
	twoSources.source_bytes = "<a/>";
	twoSources.source_length = 4;
	refused(&twoSources, "two sources are refused");

	// A caller built with a shorter request: what is past its size is not read.
	kx::TransformRequest older;
	older.size = offsetof(kx_transform_request, source_path);
	older.stylesheet_path = path.c_str();
	older.source_path = "C:\\kx-no-such-folder\\never read.xml";
	kx::Job job = kx::Job::Transform(older);
	Check(Ended(job) && job.Succeeded() && job.ResultView() == "<r/>", "a shorter request is read as far as it goes");

	// No job at all.
	size_t length = 7;
	int terminated = 7;
	Check(kx_job_wait(nullptr, 0) == 1 && kx_job_succeeded(nullptr) == 0 && kx_job_result_shape(nullptr) == -1, "no job has ended, and failed");
	Check(*kx_job_error(nullptr) == 0 && *kx_job_error_code(nullptr) == 0 && *kx_job_error_file(nullptr) == 0 && kx_job_error_line(nullptr) == 0, "it has no error to tell");
	Check(kx_job_result(nullptr, &length) != nullptr && length == 0 && kx_job_result(nullptr, nullptr) != nullptr && *kx_job_result_encoding(nullptr) == 0, "nor a result");
	Check(kx_job_secondary_count(nullptr) == 0 && kx_job_message_count(nullptr) == 0 && kx_job_warning_count(nullptr) == 0, "nor anything counted");
	Check(*kx_job_message(nullptr, 0, &terminated) == 0 && terminated == 0 && *kx_job_message(nullptr, 0, nullptr) == 0 && *kx_job_warning(nullptr, 0) == 0, "nor a message");
	Check(*kx_job_secondary_uri(nullptr, 0) == 0 && kx_job_secondary(nullptr, 0, &length) != nullptr && length == 0, "nor a secondary result");
	kx_job_cancel(nullptr);
	kx_job_free(nullptr);
	kx::Job empty;
	Check(empty.Wait(0) && !empty.Succeeded() && empty.ErrorView().empty() && empty.ResultView().empty(), "a Job that holds none");
	// The table of events may be NULL too.
	Check(kx_job_result_events(nullptr, nullptr, nullptr) == 0, "no table, no events");
}

void Versions(const std::string& folder)
{
	const auto version = [&folder](const char* name, const std::string& text)
	{
		const std::string path = folder + "\\" + name;
		WriteBytes(path, text);
		std::string v;
		std::string error;
		return kx::StylesheetVersion(path, v, error) ? v : "error: " + error;
	};
	Check(version("v1.xsl", std::string("<xsl:stylesheet version=\"1.0\" ") + kXsl + "/>") == "1.0", "a 1.0 stylesheet");
	Check(version("v3.xsl", std::string("<?xml version=\"1.0\"?>\n<xsl:transform version=\"3.0\" ") + kXsl + "/>") == "3.0", "a 3.0 stylesheet");
	Check(version("simplified.xsl", std::string("<html xsl:version=\"2.0\" ") + kXsl + "/>") == "2.0", "a simplified stylesheet");
	Check(version("package.xsl", std::string("<xsl:package version=\"3.0\" package-version=\"1.2\" name=\"urn:p\" ") + kXsl + "/>") == "3.0", "a package");
	Check(Contains(version("other.xml", "<a version=\"1.0\"/>"), "error: XTSE0165: "), "a document that is no stylesheet");
	Check(Contains(version("text.xsl", "not XML"), "text.xsl:1:1: "), "a file that is not XML");
	std::string v = "kept";
	std::string error;
	Check(!kx::StylesheetVersion(folder + "\\no such.xsl", v, error) && v.empty() && !error.empty(), "a missing file");
	char* e = nullptr;
	Check(kx_stylesheet_version(nullptr, &e) == nullptr && e != nullptr, "a NULL path");
	kx_free_string(e);
	Check(kx_stylesheet_version(nullptr, nullptr) == nullptr, "a NULL path with no error out");
}

// Where a secondary result may be written: under the principal result's folder, and nowhere else.
void SecondaryPaths(const std::string& folder)
{
	const std::string principal = folder + "\\main.xml";
	std::string uriFolder = "file:///" + folder;
	for (char& c : uriFolder)
		if (c == '\\')
			c = '/';
	std::string path;
	std::string error;
	Check(kx::SecondaryPath(principal, uriFolder + "/sub/b%20c.xml", path, error) && path == folder + "\\sub\\b c.xml" && error.empty(), "a secondary result under the principal result's folder");
	for (const char* tail : {"/../a.xml", "/%2E%2E/a.xml", "/x%5C..%5C..%5Ca.xml", "/nul.xml", "/a.xml:s", "/"})
	{
		path = "kept";
		Check(!kx::SecondaryPath(principal, uriFolder + tail, path, error) && path.empty() && !error.empty(), (std::string("not written: ") + tail).c_str());
	}
	Check(!kx::SecondaryPath(principal, "file://server/share/a.xml", path, error) && !error.empty(), "not written: another machine");
	Check(!kx::SecondaryPath(principal, "http://e.x/a.xml", path, error) && !error.empty(), "not written: not file:");
	char* e = nullptr;
	Check(kx_secondary_path(nullptr, "file:///C:/a.xml", &e) == nullptr && e != nullptr, "a NULL principal path");
	kx_free_string(e);
	Check(kx_secondary_path(principal.c_str(), nullptr, nullptr) == nullptr, "a NULL URI with no error out");
}

void XPaths()
{
	const std::string source = "<d><e>1</e><e>2</e></d>";
	kx::XPathRequest request;
	request.source_bytes = source.data();
	request.source_length = source.size();
	request.expression = "count(//e), string(/d/e[2])";
	kx::Job counted = kx::Job::XPath(request);
	Check(Ended(counted) && counted.Succeeded() && counted.ResultView() == "integer 2, string \"2\"", "an XPath expression over a document");
	Check(counted.Shape() == 4 && counted.ResultEncodingView() == "UTF-8", "atomic values are no tree");
	request.expression = "//e";
	kx::Job nodes = kx::Job::XPath(request);
	Recorder recorder;
	Check(Ended(nodes) && nodes.Shape() == 3 && nodes.Events(AllEvents(), &recorder) && recorder.log == "<e '1' / <e '2' / ", "nodes have events");
	request.expression = "1 +";
	kx::Job wrong = kx::Job::XPath(request);
	Check(Ended(wrong) && wrong.ErrorCodeView() == "XPST0003", "an expression that is none");
	request.expression = nullptr;
	kx::Job none = kx::Job::XPath(request);
	Check(Ended(none) && none.ErrorCodeView() == "KXIO0002", "no expression is refused");
	request.expression = "count(for $i in 1 to 1000000, $j in 1 to 1000000 return 1[$i = -1])";
	request.time_limit_ms = 300;
	kx::Job spinning = kx::Job::XPath(request);
	Check(Ended(spinning) && spinning.ErrorCodeView() == "KXLM0002", "a time limit ends an expression that spins");
	kx_job* job = kx_xpath_start(nullptr);
	Check(job != nullptr && kx_job_wait(job, 0) == 1 && std::strcmp(kx_job_error_code(job), "KXIO0002") == 0, "a NULL request is refused");
	kx_job_free(job);
}

void XQueries(const std::string& folder)
{
	const std::string source = "<d><e>1</e><e>2</e></d>";
	kx::XQueryRequest request;
	request.source_bytes = source.data();
	request.source_length = source.size();
	request.query_text = "<n>{count(//e)}</n>";
	kx::Job made = kx::Job::XQuery(request);
	Same(Ended(made) && made.Succeeded() ? made.ResultView() : "", "<?xml version=\"1.0\" encoding=\"UTF-8\"?><n>2</n>", "a query makes XML");
	request.query_text = "declare namespace output = \"http://www.w3.org/2010/xslt-xquery-serialization\"; declare option output:method \"text\"; declare variable $p external; $p || '/' || /d/e[1]";
	kx_param param{"p", "x"};
	request.params = &param;
	request.param_count = 1;
	kx::Job texted = kx::Job::XQuery(request);
	Same(Ended(texted) ? texted.ResultView() : "", "x/1", "output declarations and an external variable");
	request.params = nullptr;
	request.param_count = 0;
	request.query_text = "declare variable $p external; $p";
	kx::Job unbound = kx::Job::XQuery(request);
	Check(Ended(unbound) && unbound.ErrorCodeView() == "XPDY0002", "an external variable with no value");
	const std::string file = folder + "\\\xE6\x97\xA5\xE6\x9C\xAC query.xq";
	WriteBytes(file, "string(/d/e[2])");
	request.query_text = nullptr;
	request.query_path = file.c_str();
	kx::Job read = kx::Job::XQuery(request);
	Same(Ended(read) ? read.ResultView() : "", "<?xml version=\"1.0\" encoding=\"UTF-8\"?>2", "a query read from a Japanese path");
	request.query_text = "1";
	kx::Job both = kx::Job::XQuery(request);
	Check(Ended(both) && both.ErrorCodeView() == "KXIO0002", "a query given twice is refused");
	kx_job* job = kx_xquery_start(nullptr);
	Check(job != nullptr && kx_job_wait(job, 0) == 1 && std::strcmp(kx_job_error_code(job), "KXIO0002") == 0, "a NULL query request is refused");
	kx_job_free(job);
}

}	// namespace

int main()
{
	const char* version = kx::Version();
	Check(version != nullptr && std::strncmp(version, "Kohaku XSLT ", 12) == 0, "Version names the library");
	Check(kx_selftest_panic() == -1, "a panic inside the library comes back as -1");
	Check(kx_selftest_panic() == -1, "and again: the library still works after one");

	// In memory: Shift_JIS in, UTF-8 out; a broken document names its place.
	std::string out;
	std::string error;
	Check(kx::CopyXml("<?xml version=\"1.0\" encoding=\"Shift_JIS\"?><a>\x93\xFA</a>", "mem.xml", out, error), "CopyXml reads Shift_JIS");
	Check(out == "<?xml version=\"1.0\" encoding=\"UTF-8\"?><a>\xE6\x97\xA5</a>", "CopyXml writes UTF-8");
	Check(!kx::CopyXml("<a>", "mem.xml", out, error) && Contains(error, "mem.xml:1:4: "), "CopyXml names where the input is wrong");

	// Files with a Japanese name (U+65E5 U+672C and a space) in and out.
	const std::filesystem::path dir = std::filesystem::temp_directory_path() / "kx-test" / "capi";
	std::filesystem::create_directories(dir);
	const std::string folder = dir.u8string();
	const std::string in = folder + "\\\xE6\x97\xA5\xE6\x9C\xAC capi.xml";
	const std::string copy = folder + "\\\xE6\x97\xA5\xE6\x9C\xAC capi.out.xml";
	WriteBytes(in, "<a>\xE6\x97\xA5</a>");
	Check(kx::CheckXmlFile(in, error), "CheckXmlFile reads a Japanese path");
	Check(kx::CopyXmlFile(in, copy, error), "CopyXmlFile copies to a Japanese path");
	Check(ReadBytes(copy) == "<?xml version=\"1.0\" encoding=\"UTF-8\"?><a>\xE6\x97\xA5</a>", "and writes UTF-8 XML");
	WriteBytes(in, "<a>\n<b></a>");
	Check(!kx::CopyXmlFile(in, copy, error) && Contains(error, ":2:4: "), "CopyXmlFile names where the input is wrong");
	Check(!kx::CopyXmlFile(folder + "\\no such file.xml", copy, error) && !error.empty(), "CopyXmlFile reports a missing file");

	// NULL pointers come back as failures with a message, not as crashes.
	char* e = nullptr;
	Check(kx_copy_xml_file(nullptr, nullptr, &e) == 0 && e != nullptr, "a NULL path is a failure");
	kx_free_string(e);
	Check(kx_check_xml_file(nullptr, nullptr) == 0, "a NULL path with no error out");
	char* o = nullptr;
	e = nullptr;
	Check(kx_copy_xml(nullptr, 0, nullptr, &o, &e) == 0 && e != nullptr, "an empty document is a failure");
	kx_free_string(o);
	kx_free_string(e);
	kx_free_string(nullptr);

	Transformations(folder);
	Failures(folder);
	Shapes(folder);
	Refusals(folder);
	Sinks(folder);
	Versions(folder);
	SecondaryPaths(folder);
	XPaths();
	XQueries(folder);

	std::printf("capi: %d failed\n", failed);
	return failed == 0 ? 0 : 1;
}
