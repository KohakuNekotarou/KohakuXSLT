// A Receiver that writes every event down as a short string, for the parser's tests.
//   startdoc / enddoc, "<name" (+ " xmlns:p=uri" per declaration), "@name=value" (+ "#id" / "#idrefs"),
//   ">" (end of start tag), "</", "t:text", "c:comment", "pi:target data".
// A name prints as local, prefix:local, and with "{uri}" in front when it has a namespace.
#pragma once

#include "xml/NamePool.h"
#include "xml/Receiver.h"

#include <string>
#include <vector>

namespace kxtest
{

class RecordingReceiver : public kx::Receiver
{
public:
	explicit RecordingReceiver(const kx::NamePool& pool) : pool_(pool) {}

	std::vector<std::string> events;

	std::string Name(const kx::NodeName& n) const
	{
		std::string s;
		const std::string_view uri = pool_.Uri(n.fp);
		if (!uri.empty())
			s += "{" + std::string(uri) + "}";
		const std::string_view prefix = pool_.Prefix(n.prefix);
		if (!prefix.empty())
			s += std::string(prefix) + ":";
		s += std::string(pool_.Local(n.fp));
		return s;
	}

	void StartDocument(std::string_view) override { events.push_back("startdoc"); }
	void EndDocument() override { events.push_back("enddoc"); }
	void StartElement(const kx::NodeName& name, const kx::NamespaceList& declaredHere) override
	{
		std::string s = "<" + Name(name);
		for (const kx::NamespaceBinding& b : declaredHere)
		{
			const std::string_view prefix = pool_.Prefix(b.prefix);
			s += (prefix.empty() ? std::string(" xmlns") : " xmlns:" + std::string(prefix)) + "=" + std::string(pool_.UriText(b.uri));
		}
		events.push_back(s);
	}
	void Attribute(const kx::NodeName& name, std::string_view value, uint8_t flags) override
	{
		std::string s = "@" + Name(name) + "=" + std::string(value);
		if (flags & kx::kAttrIsId)
			s += "#id";
		if (flags & kx::kAttrIsIdrefs)
			s += "#idrefs";
		events.push_back(s);
	}
	void EndStartTag() override { events.push_back(">"); }
	void EndElement() override { events.push_back("</"); }
	void Characters(std::string_view text) override { events.push_back("t:" + std::string(text)); }
	void Comment(std::string_view text) override { events.push_back("c:" + std::string(text)); }
	void ProcessingInstruction(std::string_view target, std::string_view data) override
	{
		events.push_back("pi:" + std::string(target) + " " + std::string(data));
	}

	std::string Joined() const
	{
		std::string s;
		for (const std::string& e : events)
			s += (s.empty() ? "" : "|") + e;
		return s;
	}

private:
	const kx::NamePool& pool_;
};

// Counts events without keeping them (for very large inputs).
class CountingReceiver : public kx::Receiver
{
public:
	size_t starts = 0;
	size_t ends = 0;
	size_t documents = 0;

	void StartDocument(std::string_view) override { ++documents; }
	void EndDocument() override { ++documents; }
	void StartElement(const kx::NodeName&, const kx::NamespaceList&) override { ++starts; }
	void Attribute(const kx::NodeName&, std::string_view, uint8_t) override {}
	void EndStartTag() override {}
	void EndElement() override { ++ends; }
	void Characters(std::string_view) override {}
	void Comment(std::string_view) override {}
	void ProcessingInstruction(std::string_view, std::string_view) override {}
};

}	// namespace kxtest
