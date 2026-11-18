// The XML 1.0 parser (well-formedness only - it does not validate).
//
// It reads the whole document from memory with one loop and an explicit stack of open elements, so
// a deep document costs heap, not stack. Every error is thrown as XmlError naming the first
// character of what is wrong; the line and column are worked out only when an error is thrown.
#include "xml/XmlParser.h"

#include "core/Error.h"
#include "core/Utf8.h"
#include "core/XmlChars.h"

#include <string>
#include <utility>
#include <vector>

namespace kx
{

namespace
{

constexpr const char* kWF = "XML-WF";
constexpr const char* kENC = "XML-ENC";

struct PendingAttribute
{
	std::string qname;
	std::string value;
	size_t at;	// where the attribute's name starts, for error positions
};

NodeName SplitQName(std::string_view qname)
{
	NodeName n;
	const size_t colon = qname.find(':');
	if (colon == std::string_view::npos)
	{
		n.local = std::string(qname);
	}
	else
	{
		n.prefix = std::string(qname.substr(0, colon));
		n.local = std::string(qname.substr(colon + 1));
	}
	return n;
}

bool EqualsIgnoreAsciiCase(std::string_view a, std::string_view b)
{
	if (a.size() != b.size())
		return false;
	for (size_t i = 0; i < a.size(); ++i)
	{
		char x = a[i];
		char y = b[i];
		if (x >= 'A' && x <= 'Z')
			x = static_cast<char>(x - 'A' + 'a');
		if (y >= 'A' && y <= 'Z')
			y = static_cast<char>(y - 'A' + 'a');
		if (x != y)
			return false;
	}
	return true;
}

class Parser
{
public:
	Parser(std::string_view text, const ParseOptions& options, Receiver& out) : s_(text), opt_(options), out_(out) {}

	void Run()
	{
		out_.StartDocument(opt_.baseUri);
		if (StartsWith("\xEF\xBB\xBF"))
			pos_ += 3;
		if (StartsWith("<?xml") && pos_ + 5 < s_.size() && IsWhitespaceByte(s_[pos_ + 5]))
			ParseXmlDeclaration();
		ParseMisc();
		if (AtEnd() || !StartsWith("<") || StartsWith("<!") || StartsWith("<?") || StartsWith("</"))
			Fail(pos_, kWF, "the document has no root element");
		ParseRootElement();
		ParseMisc();
		if (!AtEnd())
		{
			if (StartsWith("<"))
				Fail(pos_, kWF, "a document has only one root element");
			Fail(pos_, kWF, "text is not allowed after the root element");
		}
		out_.EndDocument();
	}

private:
	std::string_view s_;
	size_t pos_ = 0;
	const ParseOptions& opt_;
	Receiver& out_;
	std::vector<std::string> open_;	 // the qualified names of the open elements
	std::string text_;				 // character data not yet delivered
	std::vector<PendingAttribute> attributes_;

	// ---- errors and positions

	[[noreturn]] void Fail(size_t at, const char* code, const std::string& message) const
	{
		uint32_t line = 1;
		uint32_t column = 1;
		const size_t end = at < s_.size() ? at : s_.size();
		for (size_t i = 0; i < end; ++i)
		{
			const unsigned char c = static_cast<unsigned char>(s_[i]);
			if (c == '\n' || (c == '\r' && !(i + 1 < end && s_[i + 1] == '\n')))
			{
				++line;
				column = 1;
			}
			else if (c == '\r')
			{
				// the CR of a CRLF: the LF that follows ends the line
			}
			else if ((c & 0xC0) != 0x80)
			{
				++column;
			}
		}
		throw XmlError(code, message, opt_.baseUri, line, column);
	}

	// ---- low-level reading

	bool AtEnd() const { return pos_ >= s_.size(); }

	bool StartsWith(std::string_view literal) const { return s_.compare(pos_, literal.size(), literal) == 0; }

	static bool IsWhitespaceByte(char c) { return c == ' ' || c == '\t' || c == '\n' || c == '\r'; }

	// Skips S; true when there was any.
	bool SkipWhitespace()
	{
		const size_t start = pos_;
		while (!AtEnd() && IsWhitespaceByte(s_[pos_]))
			++pos_;
		return pos_ != start;
	}

	void Expect(char c, const char* what)
	{
		if (AtEnd() || s_[pos_] != c)
			Fail(pos_, kWF, std::string("expected ") + what);
		++pos_;
	}

	// Decodes the code point at pos_ without moving; XML-ENC when the bytes are not UTF-8.
	char32_t PeekCodepoint(size_t& length) const
	{
		size_t p = pos_;
		char32_t cp = 0;
		if (!utf8::Decode(s_, p, cp))
			Fail(pos_, kENC, "the bytes here are not UTF-8");
		length = p - pos_;
		return cp;
	}

	// Name (production [5]).
	std::string_view ReadName()
	{
		const size_t start = pos_;
		if (AtEnd())
			Fail(pos_, kWF, "a name was expected");
		size_t length = 0;
		char32_t cp = PeekCodepoint(length);
		if (!xmlchars::IsNameStartChar(cp))
			Fail(pos_, kWF, "a name was expected");
		pos_ += length;
		while (!AtEnd())
		{
			cp = PeekCodepoint(length);
			if (!xmlchars::IsNameChar(cp))
				break;
			pos_ += length;
		}
		return s_.substr(start, pos_ - start);
	}

	// Appends the character at pos_ to out after checking it is a Char; CRLF and CR become LF.
	void TakeChar(std::string& out)
	{
		const unsigned char c = static_cast<unsigned char>(s_[pos_]);
		if (c == '\r')
		{
			out += '\n';
			pos_ += (pos_ + 1 < s_.size() && s_[pos_ + 1] == '\n') ? 2 : 1;
			return;
		}
		if (c < 0x80)
		{
			if (c < 0x20 && c != '\t' && c != '\n')
				Fail(pos_, kWF, "this character is not allowed in XML");
			out += static_cast<char>(c);
			++pos_;
			return;
		}
		size_t length = 0;
		const char32_t cp = PeekCodepoint(length);
		if (!xmlchars::IsChar(cp))
			Fail(pos_, kWF, "this character is not allowed in XML");
		out.append(s_.data() + pos_, length);
		pos_ += length;
	}

	// ---- references

	// A character reference "&#...;" at pos_; returns the character.
	char32_t ReadCharacterReference()
	{
		const size_t at = pos_;
		pos_ += 2;	// "&#"
		bool hex = false;
		if (!AtEnd() && s_[pos_] == 'x')
		{
			hex = true;
			++pos_;
		}
		uint32_t value = 0;
		size_t digits = 0;
		while (!AtEnd() && s_[pos_] != ';')
		{
			const char c = s_[pos_];
			uint32_t d = 0;
			if (c >= '0' && c <= '9')
				d = static_cast<uint32_t>(c - '0');
			else if (hex && c >= 'a' && c <= 'f')
				d = static_cast<uint32_t>(c - 'a' + 10);
			else if (hex && c >= 'A' && c <= 'F')
				d = static_cast<uint32_t>(c - 'A' + 10);
			else
				Fail(at, kWF, "a malformed character reference");
			value = value * (hex ? 16 : 10) + d;
			if (value > 0x10FFFF)
				value = 0x110000;	// stays out of range however many digits follow
			++digits;
			++pos_;
		}
		if (AtEnd() || digits == 0)
			Fail(at, kWF, "a malformed character reference");
		++pos_;	 // ';'
		if (!xmlchars::IsChar(static_cast<char32_t>(value)))
			Fail(at, kWF, "a reference to a character that is not allowed in XML");
		return static_cast<char32_t>(value);
	}

	// The replacement of a predefined entity, or nullptr.
	static const char* PredefinedEntity(std::string_view name)
	{
		if (name == "lt")
			return "<";
		if (name == "gt")
			return ">";
		if (name == "amp")
			return "&";
		if (name == "apos")
			return "'";
		if (name == "quot")
			return "\"";
		return nullptr;
	}

	// A reference at pos_ ("&..."), appended to out as the characters it stands for.
	void TakeReference(std::string& out)
	{
		const size_t at = pos_;
		if (pos_ + 1 < s_.size() && s_[pos_ + 1] == '#')
		{
			utf8::Append(out, ReadCharacterReference());
			return;
		}
		++pos_;	 // '&'
		const std::string_view name = ReadName();
		if (AtEnd() || s_[pos_] != ';')
			Fail(at, kWF, "an entity reference must end with ';'");
		++pos_;
		const char* predefined = PredefinedEntity(name);
		if (predefined == nullptr)
			Fail(at, kWF, "the entity &" + std::string(name) + "; is not declared");
		out += predefined;
	}

	// ---- prolog and epilog

	void ParseXmlDeclaration()
	{
		pos_ += 5;	// "<?xml"
		SkipWhitespace();
		if (!StartsWith("version"))
			Fail(pos_, kWF, "the XML declaration must start with version");
		pos_ += 7;
		const std::string version = ReadQuotedAfterEquals();
		if (version.size() < 3 || version.compare(0, 2, "1.") != 0)
			Fail(pos_, kWF, "the XML version must be 1.x");
		for (size_t i = 2; i < version.size(); ++i)
		{
			if (version[i] < '0' || version[i] > '9')
				Fail(pos_, kWF, "the XML version must be 1.x");
		}
		bool space = SkipWhitespace();
		if (space && StartsWith("encoding"))
		{
			pos_ += 8;
			const std::string encoding = ReadQuotedAfterEquals();
			if (encoding.empty() || !((encoding[0] >= 'A' && encoding[0] <= 'Z') || (encoding[0] >= 'a' && encoding[0] <= 'z')))
				Fail(pos_, kWF, "a malformed encoding name");
			space = SkipWhitespace();
		}
		if (space && StartsWith("standalone"))
		{
			pos_ += 10;
			const std::string standalone = ReadQuotedAfterEquals();
			if (standalone != "yes" && standalone != "no")
				Fail(pos_, kWF, "standalone must be yes or no");
			SkipWhitespace();
		}
		if (!StartsWith("?>"))
			Fail(pos_, kWF, "the XML declaration is malformed");
		pos_ += 2;
	}

	// Eq and a quoted value with no references (the XML declaration's pseudo-attributes).
	std::string ReadQuotedAfterEquals()
	{
		SkipWhitespace();
		Expect('=', "'='");
		SkipWhitespace();
		if (AtEnd() || (s_[pos_] != '"' && s_[pos_] != '\''))
			Fail(pos_, kWF, "a quoted value was expected");
		const char quote = s_[pos_++];
		const size_t start = pos_;
		while (!AtEnd() && s_[pos_] != quote)
			++pos_;
		if (AtEnd())
			Fail(start, kWF, "the quoted value is not closed");
		std::string value(s_.substr(start, pos_ - start));
		++pos_;
		return value;
	}

	// Misc*: comments, processing instructions and white space.
	void ParseMisc()
	{
		for (;;)
		{
			SkipWhitespace();
			if (AtEnd())
				return;
			if (StartsWith("<!--"))
				ParseComment();
			else if (StartsWith("<?"))
				ParseProcessingInstruction();
			else if (StartsWith("<!DOCTYPE"))
				Fail(pos_, kWF, "a document type declaration is not supported yet");
			else if (StartsWith("<"))
				return;
			else
				Fail(pos_, kWF, "text is not allowed outside the root element");
		}
	}

	// ---- markup

	void ParseComment()
	{
		pos_ += 4;	// "<!--"
		std::string text;
		for (;;)
		{
			if (AtEnd())
				Fail(pos_, kWF, "the comment is not closed");
			if (StartsWith("--"))
			{
				if (pos_ + 2 < s_.size() && s_[pos_ + 2] == '>')
				{
					pos_ += 3;
					break;
				}
				Fail(pos_, kWF, "'--' is not allowed inside a comment");
			}
			TakeChar(text);
		}
		FlushText();
		out_.Comment(text);
	}

	void ParseProcessingInstruction()
	{
		const size_t at = pos_;
		pos_ += 2;	// "<?"
		const std::string target(ReadName());
		if (EqualsIgnoreAsciiCase(target, "xml"))
			Fail(at, kWF, "the processing-instruction target 'xml' is reserved");
		std::string data;
		if (!StartsWith("?>"))
		{
			if (!SkipWhitespace())
				Fail(pos_, kWF, "white space must follow the processing-instruction target");
			for (;;)
			{
				if (AtEnd())
					Fail(at, kWF, "the processing instruction is not closed");
				if (StartsWith("?>"))
					break;
				TakeChar(data);
			}
		}
		pos_ += 2;	// "?>"
		FlushText();
		out_.ProcessingInstruction(target, data);
	}

	void ParseCData()
	{
		pos_ += 9;	// "<![CDATA["
		std::string text;
		for (;;)
		{
			if (AtEnd())
				Fail(pos_, kWF, "the CDATA section is not closed");
			if (StartsWith("]]>"))
			{
				pos_ += 3;
				break;
			}
			TakeChar(text);
		}
		FlushText();
		out_.Characters(text);
	}

	void FlushText()
	{
		if (!text_.empty())
		{
			out_.Characters(text_);
			text_.clear();
		}
	}

	// An attribute value at pos_ (the opening quote), normalized as CDATA (XML 1.0 section 3.3.3).
	std::string ReadAttributeValue()
	{
		if (AtEnd() || (s_[pos_] != '"' && s_[pos_] != '\''))
			Fail(pos_, kWF, "a quoted attribute value was expected");
		const char quote = s_[pos_++];
		std::string value;
		for (;;)
		{
			if (AtEnd())
				Fail(pos_, kWF, "the attribute value is not closed");
			const char c = s_[pos_];
			if (c == quote)
			{
				++pos_;
				return value;
			}
			if (c == '<')
				Fail(pos_, kWF, "'<' is not allowed in an attribute value");
			if (c == '&')
			{
				TakeReference(value);
				continue;
			}
			if (c == '\t' || c == '\n' || c == '\r')
			{
				std::string scratch;
				TakeChar(scratch);	// CRLF counts once
				value += ' ';
				continue;
			}
			TakeChar(value);
		}
	}

	void ParseStartTag()
	{
		++pos_;	 // '<'
		std::string qname(ReadName());
		attributes_.clear();
		bool empty = false;
		for (;;)
		{
			const bool space = SkipWhitespace();
			if (AtEnd())
				Fail(pos_, kWF, "the start tag is not closed");
			if (StartsWith("/>"))
			{
				pos_ += 2;
				empty = true;
				break;
			}
			if (s_[pos_] == '>')
			{
				++pos_;
				break;
			}
			if (!space)
				Fail(pos_, kWF, "white space must separate attributes");
			const size_t at = pos_;
			std::string name(ReadName());
			SkipWhitespace();
			Expect('=', "'=' after the attribute name");
			SkipWhitespace();
			std::string value = ReadAttributeValue();
			for (const PendingAttribute& a : attributes_)
			{
				if (a.qname == name)
					Fail(at, kWF, "the attribute " + name + " appears twice");
			}
			attributes_.push_back(PendingAttribute{std::move(name), std::move(value), at});
		}
		out_.StartElement(SplitQName(qname), NamespaceList());
		for (const PendingAttribute& a : attributes_)
			out_.Attribute(SplitQName(a.qname), a.value, 0);
		out_.EndStartTag();
		if (empty)
			out_.EndElement();
		else
			open_.push_back(std::move(qname));
	}

	void ParseEndTag()
	{
		const size_t at = pos_;
		pos_ += 2;	// "</"
		const std::string_view name = ReadName();
		SkipWhitespace();
		Expect('>', "'>' at the end of the end tag");
		if (name != open_.back())
			Fail(at, kWF, "the end tag </" + std::string(name) + "> does not match <" + open_.back() + ">");
		open_.pop_back();
		out_.EndElement();
	}

	// Character data up to the next '<' or '&'.
	void ParseCharData()
	{
		while (!AtEnd())
		{
			const char c = s_[pos_];
			if (c == '<' || c == '&')
				return;
			if (c == ']' && StartsWith("]]>"))
				Fail(pos_, kWF, "']]>' is not allowed in content");
			TakeChar(text_);
		}
	}

	void ParseRootElement()
	{
		ParseStartTag();
		while (!open_.empty())
		{
			if (AtEnd())
				Fail(pos_, kWF, "the element <" + open_.back() + "> is not closed");
			const char c = s_[pos_];
			if (c == '<')
			{
				if (StartsWith("</"))
				{
					FlushText();
					ParseEndTag();
				}
				else if (StartsWith("<!--"))
				{
					ParseComment();
				}
				else if (StartsWith("<![CDATA["))
				{
					ParseCData();
				}
				else if (StartsWith("<?"))
				{
					ParseProcessingInstruction();
				}
				else if (StartsWith("<!"))
				{
					Fail(pos_, kWF, "a markup declaration is not allowed in content");
				}
				else
				{
					FlushText();
					ParseStartTag();
				}
			}
			else if (c == '&')
			{
				TakeReference(text_);
			}
			else
			{
				ParseCharData();
			}
		}
	}
};

}	// namespace

void ParseXml(std::string_view utf8, const ParseOptions& options, Receiver& out)
{
	Parser parser(utf8, options, out);
	parser.Run();
}

}	// namespace kx
