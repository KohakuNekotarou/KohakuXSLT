#include "Test.h"

#include "xml/NamePool.h"

#include <string>

KX_TEST(namepool_same_name_same_fingerprint)
{
	kx::NamePool pool;
	const kx::Fingerprint a = pool.Allocate("u", "a");
	KX_CHECK_EQ(pool.Allocate("u", "a"), a);
	KX_CHECK(pool.Allocate("v", "a") != a);
	KX_CHECK(pool.Allocate("", "a") != a);
	KX_CHECK_EQ(std::string(pool.Uri(a)), std::string("u"));
	KX_CHECK_EQ(std::string(pool.Local(a)), std::string("a"));
	KX_CHECK_EQ(pool.UriCodeOf(a), pool.AllocateUri("u"));
	kx::Fingerprint found = 0;
	KX_CHECK(pool.Find("u", "a", found));
	KX_CHECK_EQ(found, a);
	KX_CHECK(!pool.Find("u", "never", found));
}

KX_TEST(namepool_prefixes_and_reserved_codes)
{
	kx::NamePool pool;
	KX_CHECK_EQ(pool.AllocatePrefix(""), kx::PrefixCode(0));
	KX_CHECK_EQ(pool.AllocateUri(""), kx::UriCode(0));
	const kx::PrefixCode p = pool.AllocatePrefix("p");
	KX_CHECK_EQ(pool.AllocatePrefix("p"), p);
	KX_CHECK_EQ(std::string(pool.Prefix(p)), std::string("p"));
	KX_CHECK_EQ(std::string(pool.Prefix(pool.XmlPrefix())), std::string("xml"));
	KX_CHECK_EQ(std::string(pool.UriText(pool.XmlUri())), std::string(kx::kXmlNamespace));
}

KX_TEST(namepool_views_stay_valid_as_it_grows)
{
	kx::NamePool pool;
	const kx::Fingerprint first = pool.Allocate("urn:first", "x");
	const std::string_view local = pool.Local(first);
	const std::string_view uri = pool.Uri(first);
	for (int i = 0; i < 10000; ++i)
		pool.Allocate("urn:" + std::to_string(i), "n" + std::to_string(i));
	KX_CHECK_EQ(std::string(local), std::string("x"));
	KX_CHECK_EQ(std::string(uri), std::string("urn:first"));
}
