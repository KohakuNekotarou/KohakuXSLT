#include "Test.h"
#include "RecordingReceiver.h"

#include "core/Error.h"
#include "host/FileResolver.h"
#include "host/Files.h"
#include "host/WinDecoder.h"
#include "xml/XmlParser.h"

#include <filesystem>
#include <string>

namespace
{

// The folder the tests' external files are written to, as UTF-8.
std::string Folder()
{
	const std::filesystem::path folder = std::filesystem::temp_directory_path() / L"kx-test" / L"ext";
	std::filesystem::create_directories(folder / L"sub");
	return folder.u8string();
}

void Put(const std::string& name, const std::string& bytes)
{
	std::string error;
	kx::host::WriteFile(Folder() + "\\" + name, bytes, error);
}

kx::ParseOptions Options(bool withResolver = true)
{
	kx::ParseOptions options;
	options.baseUri = Folder() + "\\doc.xml";
	options.decoder = kx::host::WindowsDecodeHook();
	if (withResolver)
		options.resolver = kx::host::FileEntityResolver();
	return options;
}

std::string Events(const std::string& xml, bool withResolver = true)
{
	kx::NamePool pool;
	kxtest::RecordingReceiver r(pool);
	kx::ParseXmlBytes(xml, Options(withResolver), pool, r);
	return r.Joined();
}

// "<code>: <message>" of the error, or "accepted".
std::string Rejection(const std::string& xml, bool withResolver = true)
{
	try
	{
		Events(xml, withResolver);
	}
	catch (const kx::XmlError& e)
	{
		return e.code + ": " + e.what();
	}
	return "accepted";
}

bool StartsWith(const std::string& s, const std::string& prefix)
{
	return s.compare(0, prefix.size(), prefix) == 0;
}

}	// namespace

KX_TEST(ext_dtd_declares_entities_and_defaults)
{
	Put("x.dtd", "<!ENTITY e \"x\"><!ATTLIST a k CDATA \"1\">");
	KX_CHECK_EQ(Events("<!DOCTYPE a SYSTEM \"x.dtd\"><a>&e;</a>"), std::string("startdoc|<a|@k=1|>|t:x|</|enddoc"));
}

KX_TEST(ext_internal_subset_wins)
{
	Put("x2.dtd", "<!ENTITY e \"external\">");
	KX_CHECK_EQ(Events("<!DOCTYPE a SYSTEM \"x2.dtd\" [<!ENTITY e \"internal\">]><a>&e;</a>"), std::string("startdoc|<a|>|t:internal|</|enddoc"));
}

KX_TEST(ext_pe_in_internal_subset)
{
	Put("ents.ent", "<!ENTITY f \"from-pe\">");
	KX_CHECK_EQ(Events("<!DOCTYPE a [<!ENTITY % ents SYSTEM \"ents.ent\"> %ents;]><a>&f;</a>"), std::string("startdoc|<a|>|t:from-pe|</|enddoc"));
}

KX_TEST(ext_pe_inside_declarations)
{
	Put("y.dtd", "<!ENTITY % att \"k CDATA 'v'\">\n<!ATTLIST a %att;>\n<!ENTITY % types \"p|q\">\n<!ATTLIST a t (%types;) 'q'>");
	KX_CHECK_EQ(Events("<!DOCTYPE a SYSTEM \"y.dtd\"><a/>"), std::string("startdoc|<a|@k=v|@t=q|>|</|enddoc"));
}

KX_TEST(ext_conditional_sections)
{
	Put("z.dtd", "<!ENTITY % draft \"INCLUDE\"><![%draft;[<!ENTITY d \"in\">]]><![ IGNORE [<!ENTITY d \"out\"> <![INCLUDE[ x ]]> ]]>");
	KX_CHECK_EQ(Events("<!DOCTYPE a SYSTEM \"z.dtd\"><a>&d;</a>"), std::string("startdoc|<a|>|t:in|</|enddoc"));
	KX_CHECK(StartsWith(Rejection("<!DOCTYPE a [<![INCLUDE[<!ENTITY d 'x'>]]>]><a/>"), "XML-WF"));	// not in the internal subset
}

KX_TEST(ext_entity_value_takes_pe_in_external_subset)
{
	Put("w.dtd", "<!ENTITY % p \"pp\"><!ENTITY q \"a%p;b\">");
	KX_CHECK_EQ(Events("<!DOCTYPE a SYSTEM \"w.dtd\"><a>&q;</a>"), std::string("startdoc|<a|>|t:appb|</|enddoc"));
}

KX_TEST(ext_general_entity_in_content)
{
	Put("chap.xml", "<?xml version=\"1.0\" encoding=\"Shift_JIS\"?><c>\x93\xFA</c>");
	KX_CHECK_EQ(Events("<!DOCTYPE a [<!ENTITY chap SYSTEM \"chap.xml\">]><a>&chap;</a>"),
				std::string("startdoc|<a|>|<c|>|t:\xE6\x97\xA5|</|</|enddoc"));
}

KX_TEST(ext_declarations_resolve_relative_to_their_entity)
{
	Put("sub\\inner.dtd", "<!ENTITY in SYSTEM \"inner.xml\">");
	Put("sub\\inner.xml", "<i/>");
	KX_CHECK_EQ(Events("<!DOCTYPE a SYSTEM \"sub/inner.dtd\"><a>&in;</a>"), std::string("startdoc|<a|>|<i|>|</|</|enddoc"));
}

KX_TEST(ext_http_dtd_is_not_read)
{
	// Refused, not fetched: the document still parses when it needs nothing from the DTD...
	KX_CHECK_EQ(Events("<!DOCTYPE a PUBLIC \"-//X//DTD X//EN\" \"http://example.com/x.dtd\"><a/>"), std::string("startdoc|<a|>|</|enddoc"));
	// ...and an entity it might have declared says which DTD was not read.
	const std::string r = Rejection("<!DOCTYPE a SYSTEM \"http://example.com/x.dtd\"><a>&e;</a>");
	KX_CHECK(StartsWith(r, "XML-WF"));
	KX_CHECK(r.find("http://example.com/x.dtd") != std::string::npos);
}

KX_TEST(ext_resolver_refuses_http_entity)
{
	KX_CHECK(StartsWith(Rejection("<!DOCTYPE a [<!ENTITY e SYSTEM \"https://example.com/e.xml\">]><a>&e;</a>"), "XML-IO"));
}

KX_TEST(ext_missing_file_errors)
{
	const std::string r = Rejection("<!DOCTYPE a SYSTEM \"nope.dtd\"><a/>");
	KX_CHECK(StartsWith(r, "XML-IO"));
	KX_CHECK(r.find("nope.dtd") != std::string::npos);
}

KX_TEST(ext_recursive_external_entity)
{
	Put("rec.xml", "x&rec;");
	KX_CHECK(StartsWith(Rejection("<!DOCTYPE a [<!ENTITY rec SYSTEM \"rec.xml\">]><a>&rec;</a>"), "XML-WF"));
}

KX_TEST(ext_nesting_is_limited)
{
	// n0.ent refers to n1, n1 to n2, ... 70 deep: refused at the limit, not followed to the end.
	std::string decls;
	for (int i = 0; i < 70; ++i)
	{
		const std::string n = "n" + std::to_string(i);
		decls += "<!ENTITY " + n + " SYSTEM \"" + n + ".ent\">";
		Put(n + ".ent", i + 1 < 70 ? "&n" + std::to_string(i + 1) + ";" : "end");
	}
	KX_CHECK(StartsWith(Rejection("<!DOCTYPE a [" + decls + "]><a>&n0;</a>"), "XML-LIMIT"));
}

KX_TEST(ext_text_declaration_needs_encoding)
{
	Put("noenc.xml", "<?xml version=\"1.0\"?><c/>");
	KX_CHECK(StartsWith(Rejection("<!DOCTYPE a [<!ENTITY e SYSTEM \"noenc.xml\">]><a>&e;</a>"), "XML-WF"));
	Put("enconly.xml", "<?xml encoding=\"UTF-8\"?><c/>");
	KX_CHECK_EQ(Events("<!DOCTYPE a [<!ENTITY e SYSTEM \"enconly.xml\">]><a>&e;</a>"), std::string("startdoc|<a|>|<c|>|</|</|enddoc"));
}

KX_TEST(ext_conditional_section_must_end_in_its_entity)
{
	Put("half.ent", "<![INCLUDE[<!ENTITY h 'x'>");
	Put("half.dtd", "<!ENTITY % half SYSTEM \"half.ent\"> %half; ]]>");
	KX_CHECK(StartsWith(Rejection("<!DOCTYPE a SYSTEM \"half.dtd\"><a/>"), "XML-WF"));
}

KX_TEST(ext_load_external_dtd_off)
{
	Put("x3.dtd", "<!ENTITY e \"x\">");
	kx::NamePool pool;
	kxtest::RecordingReceiver r(pool);
	kx::ParseOptions options = Options();
	options.loadExternalDtd = false;
	bool rejected = false;
	try
	{
		kx::ParseXmlBytes("<!DOCTYPE a SYSTEM \"x3.dtd\"><a>&e;</a>", options, pool, r);
	}
	catch (const kx::XmlError& e)
	{
		rejected = e.code == "XML-WF";
	}
	KX_CHECK(rejected);
}

KX_TEST(ext_error_inside_external_dtd_names_it)
{
	Put("bad.dtd", "<!ENTITY e \"x\">\n<!BOGUS>");
	kx::NamePool pool;
	kxtest::RecordingReceiver r(pool);
	try
	{
		kx::ParseXmlBytes("<!DOCTYPE a SYSTEM \"bad.dtd\"><a/>", Options(), pool, r);
		KX_CHECK(false);
	}
	catch (const kx::XmlError& e)
	{
		KX_CHECK(e.uri.find("bad.dtd") != std::string::npos);
		KX_CHECK_EQ(e.line, uint32_t(2));
	}
}

KX_TEST(ext_resolver_refuses_other_machines_and_devices)
{
	// An external DTD on another machine or naming a device is not read: nothing is fetched, nothing is opened...
	KX_CHECK_EQ(Events("<!DOCTYPE a SYSTEM \"\\\\kx.invalid\\share\\x.dtd\"><a/>"), std::string("startdoc|<a|>|</|enddoc"));
	KX_CHECK_EQ(Events("<!DOCTYPE a SYSTEM \"//kx.invalid/share/x.dtd\"><a/>"), std::string("startdoc|<a|>|</|enddoc"));
	KX_CHECK_EQ(Events("<!DOCTYPE a SYSTEM \"file://kx.invalid/share/x.dtd\"><a/>"), std::string("startdoc|<a|>|</|enddoc"));
	// ...and an entity referenced in content is an error that says it was not read (not that it failed).
	const std::string pipe = Rejection("<!DOCTYPE a [<!ENTITY e SYSTEM \"\\\\.\\pipe\\kx\">]><a>&e;</a>");
	KX_CHECK(StartsWith(pipe, "XML-IO"));
	KX_CHECK(pipe.find("is not read") != std::string::npos);
	const std::string nul = Rejection("<!DOCTYPE a [<!ENTITY e SYSTEM \"NUL\">]><a>&e;</a>");
	KX_CHECK(StartsWith(nul, "XML-IO"));
	KX_CHECK(nul.find("is not read") != std::string::npos);
	KX_CHECK(StartsWith(Rejection("<!DOCTYPE a [<!ENTITY e SYSTEM \"Nul.txt\">]><a>&e;</a>"), "XML-IO"));
	KX_CHECK(StartsWith(Rejection("<!DOCTYPE a [<!ENTITY e SYSTEM \"sub\">]><a>&e;</a>"), "XML-IO"));	// a folder
}

KX_TEST(ext_may_read_entity_file)
{
	using kx::host::MayReadEntityFile;
	std::string why;
	KX_CHECK(MayReadEntityFile("C:\\dir\\x.dtd", "C:\\dir\\doc.xml", why));
	KX_CHECK(MayReadEntityFile("C:\\dir\\console.xml", "C:\\dir\\doc.xml", why));
	KX_CHECK(MayReadEntityFile("C:\\dir\\com10.xml", "C:\\dir\\doc.xml", why));
	// A share is read when the document itself came from that server.
	KX_CHECK(MayReadEntityFile("\\\\nas\\books\\b.dtd", "\\\\NAS\\books\\b.xml", why));
	KX_CHECK(MayReadEntityFile("//nas/books/b.dtd", "\\\\nas\\other\\b.xml", why));
	KX_CHECK(!MayReadEntityFile("\\\\evil\\x\\b.dtd", "\\\\nas\\books\\b.xml", why));
	KX_CHECK(!MayReadEntityFile("\\\\nas\\books\\b.dtd", "C:\\dir\\doc.xml", why));
	KX_CHECK(why.find("nas") != std::string::npos);
	KX_CHECK(!MayReadEntityFile("\\\\?\\C:\\dir\\x.dtd", "C:\\dir\\doc.xml", why));
	KX_CHECK(!MayReadEntityFile("\\\\.\\pipe\\x", "C:\\dir\\doc.xml", why));
	KX_CHECK(!MayReadEntityFile("C:\\dir\\NUL", "C:\\dir\\doc.xml", why));
	KX_CHECK(!MayReadEntityFile("C:\\dir\\nul.txt", "C:\\dir\\doc.xml", why));
	KX_CHECK(!MayReadEntityFile("C:\\dir\\com1.xml", "C:\\dir\\doc.xml", why));
	KX_CHECK(!MayReadEntityFile("C:\\dir\\LPT9", "C:\\dir\\doc.xml", why));
	KX_CHECK(!MayReadEntityFile("C:\\dir\\conout$", "C:\\dir\\doc.xml", why));
}

KX_TEST(ext_resolver_size_limit)
{
	Put("big.ent", std::string(300, 'x'));
	kx::NamePool pool;
	kxtest::RecordingReceiver r(pool);
	kx::ParseOptions options = Options();
	options.resolver = kx::host::FileEntityResolver(200);
	std::string message;
	try
	{
		kx::ParseXmlBytes("<!DOCTYPE a [<!ENTITY e SYSTEM \"big.ent\">]><a>&e;</a>", options, pool, r);
	}
	catch (const kx::XmlError& e)
	{
		message = e.code + ": " + e.what();
	}
	KX_CHECK(StartsWith(message, "XML-IO"));
	KX_CHECK(message.find("larger") != std::string::npos);
}

KX_TEST(ext_external_subset_counts_toward_the_expansion_limit)
{
	Put("x4.dtd", "<!-- " + std::string(200, 'x') + " -->");
	kx::NamePool pool;
	kxtest::RecordingReceiver r(pool);
	kx::ParseOptions options = Options();
	options.maxEntityExpansion = 100;
	std::string code;
	try
	{
		kx::ParseXmlBytes("<!DOCTYPE a SYSTEM \"x4.dtd\"><a/>", options, pool, r);
	}
	catch (const kx::XmlError& e)
	{
		code = e.code;
	}
	KX_CHECK_EQ(code, std::string("XML-LIMIT"));
}

KX_TEST(ext_without_resolver_keeps_m0_behaviour)
{
	Put("x.dtd", "<!ENTITY e \"x\">");
	const std::string r = Rejection("<!DOCTYPE a SYSTEM \"x.dtd\"><a>&e;</a>", false);
	KX_CHECK(StartsWith(r, "XML-WF"));
	KX_CHECK(r.find("external") != std::string::npos);
}
