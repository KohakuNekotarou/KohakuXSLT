// The XML 1.0 parser (well-formedness only - it does not validate).
//
// It reads the whole document from memory with one loop and an explicit stack of open elements, so
// a deep document costs heap, not stack. The replacement text of an entity is read by pushing an
// input frame, not by recursion. Every error is thrown as XmlError naming the first character of
// what is wrong (for an error inside an entity's replacement text: the reference that brought it
// in); the line and column are worked out only when an error is thrown.
#include "xml/XmlParser.h"

#include "core/Error.h"
#include "core/Utf8.h"
#include "core/XmlChars.h"
#include "xml/Dtd.h"

#include <algorithm>
#include <string>
#include <utility>
#include <vector>

namespace kx
{

namespace
{

constexpr const char* kWF = "XML-WF";
constexpr const char* kENC = "XML-ENC";
constexpr const char* kNS = "XML-NS";
constexpr const char* kLIMIT = "XML-LIMIT";

// How deeply entity references may nest inside each other's replacement text.
constexpr size_t kMaxEntityDepth = 64;

struct PendingAttribute
{
	std::string qname;
	std::string value;
	size_t at;	// where the attribute's name starts, for error positions
	uint8_t flags = 0;
	bool declaration = false;  // xmlns or xmlns:prefix
	NodeName name;			   // once resolved
};

// A namespace binding in scope.
struct ScopedBinding
{
	std::string prefix;
	std::string uri;
};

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

// The replacement of a predefined entity, or nullptr.
const char* PredefinedEntity(std::string_view name)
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

// A character reference "&#...;" starting at p in text. On success moves p past it.
// False for a malformed reference or one to a character XML does not allow (XML 1.1 allows the control characters).
bool ReadCharRef(std::string_view text, size_t& p, char32_t& out, bool xml11)
{
	size_t q = p + 2;	// "&#"
	bool hex = false;
	if (q < text.size() && text[q] == 'x')
	{
		hex = true;
		++q;
	}
	uint32_t value = 0;
	size_t digits = 0;
	while (q < text.size() && text[q] != ';')
	{
		const char c = text[q];
		uint32_t d = 0;
		if (c >= '0' && c <= '9')
			d = static_cast<uint32_t>(c - '0');
		else if (hex && c >= 'a' && c <= 'f')
			d = static_cast<uint32_t>(c - 'a' + 10);
		else if (hex && c >= 'A' && c <= 'F')
			d = static_cast<uint32_t>(c - 'A' + 10);
		else
			return false;
		value = value * (hex ? 16 : 10) + d;
		if (value > 0x10FFFF)
			value = 0x110000;	// stays out of range however many digits follow
		++digits;
		++q;
	}
	if (q >= text.size() || digits == 0)
		return false;
	if (xml11 ? !xmlchars::IsChar11(static_cast<char32_t>(value)) : !xmlchars::IsChar(static_cast<char32_t>(value)))
		return false;
	out = static_cast<char32_t>(value);
	p = q + 1;
	return true;
}

bool IsPubidChar(char c)
{
	if ((c >= 'a' && c <= 'z') || (c >= 'A' && c <= 'Z') || (c >= '0' && c <= '9'))
		return true;
	return std::string_view(" \r\n-'()+,./:=?;!*#@$_%").find(c) != std::string_view::npos;
}

class Parser
{
public:
	Parser(std::string_view text, const ParseOptions& options, NamePool& pool, Receiver& out, DtdInfo* dtdOut)
		: doc_(text), s_(text), opt_(options), pool_(pool), out_(out), dtdOut_(dtdOut)
	{
	}

	void Run()
	{
		out_.StartDocument(opt_.baseUri);
		if (StartsWith("\xEF\xBB\xBF"))
			pos_ += 3;
		if (StartsWith("<?xml") && pos_ + 5 < s_.size() && IsWhitespaceByte(s_[pos_ + 5]))
			ParseXmlDeclaration();
		ParseMisc(true);
		if (AtEnd() || !StartsWith("<") || StartsWith("<!") || StartsWith("<?") || StartsWith("</"))
			Fail(pos_, kWF, "the document has no root element");
		ParseRootElement();
		ParseMisc(false);
		if (!AtEnd())
		{
			if (StartsWith("<"))
				Fail(pos_, kWF, "a document has only one root element");
			Fail(pos_, kWF, "text is not allowed after the root element");
		}
		if (dtdOut_ != nullptr)
			*dtdOut_ = info_;
		out_.EndDocument();
	}

private:
	// An input the parser left to read an entity's replacement text.
	struct Frame
	{
		std::string_view s;
		size_t pos;
		size_t openDepth;  // open_.size() when the entity began
		size_t refAt;	   // where the reference is in the input that made it
		std::string name;  // "e" for &e;, "%p" for %p;
	};

	std::string_view doc_;	// the whole document
	std::string_view s_;	// what is being read now: the document, or a replacement text
	size_t pos_ = 0;
	const ParseOptions& opt_;
	NamePool& pool_;
	Receiver& out_;
	DtdInfo* dtdOut_;
	std::vector<std::string> open_;	 // the qualified names of the open elements
	std::string text_;				 // character data not yet delivered
	std::vector<PendingAttribute> attributes_;
	std::vector<ScopedBinding> bindings_;  // the namespace declarations in scope, innermost last
	std::vector<size_t> scopeStarts_;	   // bindings_.size() when each open element started

	DtdModel dtd_;
	DtdInfo info_;
	bool xml11_ = false;  // the XML declaration said version="1.1"
	bool sawDoctype_ = false;
	bool skippedExternal_ = false;	 // an external subset or external parameter entity was not read
	bool stopDeclarations_ = false;	 // after an unread external parameter entity (XML 1.0 section 5.1)
	std::vector<Frame> frames_;
	std::vector<std::string> expanding_;  // every entity being expanded, frames and attribute values alike
	uint64_t expanded_ = 0;

	// ---- errors and positions

	[[noreturn]] void Fail(size_t at, const char* code, std::string message) const
	{
		size_t docAt = at;
		if (!frames_.empty())
		{
			docAt = frames_.front().refAt;
			const std::string& name = frames_.back().name;
			message += name[0] == '%' ? " (in the replacement text of " + name + ";)" : " (in the replacement text of &" + name + ";)";
		}
		uint32_t line = 1;
		uint32_t column = 1;
		const size_t end = docAt < doc_.size() ? docAt : doc_.size();
		for (size_t i = 0; i < end; ++i)
		{
			const unsigned char c = static_cast<unsigned char>(doc_[i]);
			if (c == '\n' || (c == '\r' && !(i + 1 < end && doc_[i + 1] == '\n')))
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
		throw XmlError(code, std::move(message), opt_.baseUri, line, column);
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

	void RequireWhitespace(const char* after)
	{
		if (!SkipWhitespace())
			Fail(pos_, kWF, std::string("white space must follow ") + after);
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
		ReadNameChars();
		return s_.substr(start, pos_ - start);
	}

	// Nmtoken (production [7]).
	void ReadNmtoken()
	{
		const size_t start = pos_;
		ReadNameChars();
		if (pos_ == start)
			Fail(pos_, kWF, "a name token was expected");
	}

	void ReadNameChars()
	{
		while (!AtEnd())
		{
			size_t length = 0;
			const char32_t cp = PeekCodepoint(length);
			if (!xmlchars::IsNameChar(cp))
				break;
			pos_ += length;
		}
	}

	// Appends the character at pos_ to out after checking it is a Char. Line ends become LF: CRLF and CR, and in
	// XML 1.1 also NEL, CR NEL and LSEP (XML 1.1 section 2.11).
	void TakeChar(std::string& out)
	{
		const unsigned char c = static_cast<unsigned char>(s_[pos_]);
		if (c == '\r')
		{
			out += '\n';
			++pos_;
			if (pos_ < s_.size() && s_[pos_] == '\n')
				++pos_;
			else if (xml11_ && StartsWith("\xC2\x85"))
				pos_ += 2;
			return;
		}
		if (c < 0x80)
		{
			if (c < 0x20 && c != '\t' && c != '\n')
				Fail(pos_, kWF, "this character is not allowed in XML");
			if (xml11_ && c == 0x7F)
				Fail(pos_, kWF, "in XML 1.1 this character may only be written as a character reference");
			out += static_cast<char>(c);
			++pos_;
			return;
		}
		size_t length = 0;
		const char32_t cp = PeekCodepoint(length);
		if (xml11_)
		{
			if (cp == 0x85 || cp == 0x2028)
			{
				out += '\n';
				pos_ += length;
				return;
			}
			if (xmlchars::IsRestrictedChar11(cp))
				Fail(pos_, kWF, "in XML 1.1 this character may only be written as a character reference");
		}
		if (!xmlchars::IsChar(cp))
			Fail(pos_, kWF, "this character is not allowed in XML");
		out.append(s_.data() + pos_, length);
		pos_ += length;
	}

	// A quoted string with no references in it (system and public literals).
	std::string ReadQuotedLiteral()
	{
		if (AtEnd() || (s_[pos_] != '"' && s_[pos_] != '\''))
			Fail(pos_, kWF, "a quoted literal was expected");
		const char quote = s_[pos_++];
		std::string value;
		for (;;)
		{
			if (AtEnd())
				Fail(pos_, kWF, "the quoted literal is not closed");
			if (s_[pos_] == quote)
			{
				++pos_;
				return value;
			}
			TakeChar(value);
		}
	}

	// ExternalID: SYSTEM "sys" | PUBLIC "pub" "sys". publicIdAlone: a NOTATION may name a public ID only.
	void ReadExternalId(std::string& systemId, std::string& publicId, bool publicIdAlone)
	{
		if (StartsWith("SYSTEM"))
		{
			pos_ += 6;
			RequireWhitespace("SYSTEM");
			systemId = ReadQuotedLiteral();
			return;
		}
		pos_ += 6;	// "PUBLIC"
		RequireWhitespace("PUBLIC");
		const size_t at = pos_;
		publicId = ReadQuotedLiteral();
		for (const char c : publicId)
		{
			if (!IsPubidChar(c))
				Fail(at, kWF, "this character is not allowed in a public identifier");
		}
		const bool space = SkipWhitespace();
		if (publicIdAlone && (AtEnd() || (s_[pos_] != '"' && s_[pos_] != '\'')))
			return;
		if (!space)
			Fail(pos_, kWF, "white space must follow the public identifier");
		systemId = ReadQuotedLiteral();
	}

	// ---- entities

	void CountExpansion(size_t at, size_t length)
	{
		expanded_ += length;
		if (expanded_ > opt_.maxEntityExpansion)
			Fail(at, kLIMIT, "entity references expand to more than " + std::to_string(opt_.maxEntityExpansion) + " characters");
	}

	void CheckNotExpanding(size_t at, const std::string& key)
	{
		if (std::find(expanding_.begin(), expanding_.end(), key) != expanding_.end())
		{
			const std::string shown = key[0] == '%' ? key + ";" : "&" + key + ";";
			Fail(at, kWF, "the entity " + shown + " refers to itself");
		}
		if (expanding_.size() >= kMaxEntityDepth)
			Fail(at, kLIMIT, "entity references are nested too deeply");
	}

	// Starts reading replacement text in place of the current input.
	void PushFrame(size_t refAt, std::string key, std::string_view replacement)
	{
		frames_.push_back(Frame{s_, pos_, open_.size(), refAt, key});
		expanding_.push_back(std::move(key));
		s_ = replacement;
		pos_ = 0;
	}

	void PopFrame()
	{
		s_ = frames_.back().s;
		pos_ = frames_.back().pos;
		frames_.pop_back();
		expanding_.pop_back();
	}

	const EntityDecl& FindGeneralEntity(size_t at, const std::string& name) const
	{
		const auto it = dtd_.generalEntities.find(name);
		if (it != dtd_.generalEntities.end())
			return it->second;
		std::string message = "the entity &" + name + "; is not declared";
		if (skippedExternal_)
			message += " (it may be declared in the external DTD, which is not read)";
		Fail(at, kWF, message);
	}

	// A reference at pos_ ("&..."): its name, with pos_ moved past the ';'.
	std::string ReadEntityReferenceName(size_t at)
	{
		++pos_;	 // '&'
		std::string name(ReadName());
		if (AtEnd() || s_[pos_] != ';')
			Fail(at, kWF, "an entity reference must end with ';'");
		++pos_;
		return name;
	}

	char32_t TakeCharacterReference()
	{
		const size_t at = pos_;
		char32_t cp = 0;
		if (!ReadCharRef(s_, pos_, cp, xml11_))
			Fail(at, kWF, "a malformed character reference, or one to a character that is not allowed in XML");
		return cp;
	}

	// A reference in content: characters go to text_; an internal entity's replacement is read next.
	void TakeContentReference()
	{
		const size_t at = pos_;
		if (pos_ + 1 < s_.size() && s_[pos_ + 1] == '#')
		{
			utf8::Append(text_, TakeCharacterReference());
			return;
		}
		const std::string name = ReadEntityReferenceName(at);
		if (const char* predefined = PredefinedEntity(name))
		{
			text_ += predefined;
			return;
		}
		const EntityDecl& entity = FindGeneralEntity(at, name);
		if (entity.unparsed)
			Fail(at, kWF, "the unparsed entity &" + name + "; cannot be referenced in content");
		if (entity.external)
			Fail(at, kWF, "the external entity &" + name + "; is not read");
		CheckNotExpanding(at, name);
		CountExpansion(at, entity.value.size());
		PushFrame(at, name, entity.value);
	}

	// The replacement text of an entity referenced from an attribute value, normalized as CDATA.
	void ExpandInAttribute(size_t at, const std::string& name, const EntityDecl& entity, std::string& out)
	{
		if (entity.external || entity.unparsed)
			Fail(at, kWF, "an attribute value cannot refer to the external entity &" + name + ";");
		CheckNotExpanding(at, name);
		CountExpansion(at, entity.value.size());
		expanding_.push_back(name);
		const std::string_view r = entity.value;
		size_t p = 0;
		while (p < r.size())
		{
			const char c = r[p];
			if (c == '<')
				Fail(at, kWF, "'<' is not allowed in an attribute value (it comes from the entity &" + name + ";)");
			if (c == '&')
			{
				if (p + 1 < r.size() && r[p + 1] == '#')
				{
					char32_t cp = 0;
					if (!ReadCharRef(r, p, cp, xml11_))
						Fail(at, kWF, "a malformed character reference in the entity &" + name + ";");
					utf8::Append(out, cp);
					continue;
				}
				// A general entity reference: its syntax was checked when the entity was declared.
				const size_t semi = r.find(';', p);
				const std::string inner(r.substr(p + 1, semi - p - 1));
				p = semi + 1;
				if (const char* predefined = PredefinedEntity(inner))
				{
					out += predefined;
					continue;
				}
				ExpandInAttribute(at, inner, FindGeneralEntity(at, inner), out);
				continue;
			}
			if (c == ' ' || c == '\t' || c == '\n' || c == '\r')
			{
				out += ' ';
				++p;
				continue;
			}
			out += c;
			++p;
		}
		expanding_.pop_back();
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
		xml11_ = version == "1.1";	// any other 1.x is read as 1.0 (XML 1.0 Fifth Edition, section 2.8)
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

	// Misc*: comments, processing instructions and white space - and, in the prolog, the DOCTYPE.
	void ParseMisc(bool prolog)
	{
		for (;;)
		{
			SkipWhitespace();
			if (AtEnd())
				return;
			if (StartsWith("<!--"))
			{
				ParseComment(true);
			}
			else if (StartsWith("<?"))
			{
				ParseProcessingInstruction(true);
			}
			else if (StartsWith("<!DOCTYPE"))
			{
				if (!prolog)
					Fail(pos_, kWF, "the document type declaration must come before the root element");
				if (sawDoctype_)
					Fail(pos_, kWF, "a document has only one document type declaration");
				ParseDoctype();
			}
			else if (StartsWith("<"))
			{
				return;
			}
			else
			{
				Fail(pos_, kWF, "text is not allowed outside the root element");
			}
		}
	}

	// ---- the document type declaration

	void ParseDoctype()
	{
		pos_ += 9;	// "<!DOCTYPE"
		RequireWhitespace("<!DOCTYPE");
		sawDoctype_ = true;
		info_.hasDoctype = true;
		info_.rootName = std::string(ReadName());
		const bool space = SkipWhitespace();
		if (space && (StartsWith("SYSTEM") || StartsWith("PUBLIC")))
		{
			ReadExternalId(info_.systemId, info_.publicId, false);
			info_.hasExternalSubset = true;
			skippedExternal_ = true;
			SkipWhitespace();
		}
		if (!AtEnd() && s_[pos_] == '[')
		{
			++pos_;
			ParseInternalSubset();
			SkipWhitespace();
		}
		Expect('>', "'>' at the end of the document type declaration");
	}

	void ParseInternalSubset()
	{
		for (;;)
		{
			if (AtEnd())
			{
				if (!frames_.empty())
				{
					PopFrame();
					continue;
				}
				Fail(pos_, kWF, "the internal DTD subset is not closed");
			}
			if (SkipWhitespace())
				continue;
			const char c = s_[pos_];
			if (c == ']')
			{
				if (!frames_.empty())
					Fail(pos_, kWF, "']' is not allowed in the replacement text of a parameter entity");
				++pos_;
				return;
			}
			if (c == '%')
				TakeDeclarationSeparatorReference();
			else if (StartsWith("<!--"))
				ParseComment(false);
			else if (StartsWith("<?"))
				ParseProcessingInstruction(false);
			else if (StartsWith("<!ENTITY"))
				ParseEntityDeclaration();
			else if (StartsWith("<!ATTLIST"))
				ParseAttributeListDeclaration();
			else if (StartsWith("<!ELEMENT") || StartsWith("<!NOTATION"))
				SkipDeclaration();
			else
				Fail(pos_, kWF, "a markup declaration was expected in the DTD");
		}
	}

	// A parameter-entity reference between declarations: its replacement text is read as declarations.
	void TakeDeclarationSeparatorReference()
	{
		const size_t at = pos_;
		++pos_;	 // '%'
		const std::string name(ReadName());
		Expect(';', "';' at the end of the parameter-entity reference");
		const auto it = dtd_.parameterEntities.find(name);
		if (it == dtd_.parameterEntities.end())
			Fail(at, kWF, "the parameter entity %" + name + "; is not declared");
		if (it->second.external)
		{
			// Not read: and so no later entity or attribute-list declaration may be used (XML 1.0 section 5.1).
			skippedExternal_ = true;
			stopDeclarations_ = true;
			return;
		}
		const std::string key = "%" + name;
		CheckNotExpanding(at, key);
		CountExpansion(at, it->second.value.size());
		PushFrame(at, key, it->second.value);
	}

	// EntityValue: character references are expanded now, general entity references are kept as written.
	std::string ReadEntityValue()
	{
		const char quote = s_[pos_++];
		std::string value;
		for (;;)
		{
			if (AtEnd())
				Fail(pos_, kWF, "the entity value is not closed");
			const char c = s_[pos_];
			if (c == quote)
			{
				++pos_;
				return value;
			}
			if (c == '%')
				Fail(pos_, kWF, "a parameter-entity reference is not allowed inside a declaration in the internal DTD subset");
			if (c == '&')
			{
				if (pos_ + 1 < s_.size() && s_[pos_ + 1] == '#')
				{
					utf8::Append(value, TakeCharacterReference());
					continue;
				}
				const size_t start = pos_;
				ReadEntityReferenceName(start);
				value.append(s_.data() + start, pos_ - start);
				continue;
			}
			TakeChar(value);
		}
	}

	void ParseEntityDeclaration()
	{
		pos_ += 8;	// "<!ENTITY"
		RequireWhitespace("<!ENTITY");
		bool parameter = false;
		if (!AtEnd() && s_[pos_] == '%')
		{
			++pos_;
			RequireWhitespace("'%'");
			parameter = true;
		}
		const std::string name(ReadName());
		RequireWhitespace("the entity name");
		EntityDecl decl;
		if (!AtEnd() && (s_[pos_] == '"' || s_[pos_] == '\''))
		{
			decl.value = ReadEntityValue();
		}
		else if (StartsWith("SYSTEM") || StartsWith("PUBLIC"))
		{
			ReadExternalId(decl.systemId, decl.publicId, false);
			decl.external = true;
			const bool space = SkipWhitespace();
			if (space && StartsWith("NDATA"))
			{
				if (parameter)
					Fail(pos_, kWF, "a parameter entity cannot be unparsed (NDATA)");
				pos_ += 5;
				RequireWhitespace("NDATA");
				decl.notation = std::string(ReadName());
				decl.unparsed = true;
			}
		}
		else
		{
			Fail(pos_, kWF, "an entity value or an external identifier was expected");
		}
		SkipWhitespace();
		Expect('>', "'>' at the end of the entity declaration");
		if (stopDeclarations_ || (!parameter && PredefinedEntity(name) != nullptr))
			return;
		auto& table = parameter ? dtd_.parameterEntities : dtd_.generalEntities;
		if (table.find(name) != table.end())
			return;	 // the first declaration binds
		if (!parameter && decl.unparsed)
			info_.unparsedEntities.push_back(DtdInfo::UnparsedEntity{name, decl.systemId, decl.publicId, decl.notation});
		table.emplace(name, std::move(decl));
	}

	// '(' token ('|' token)* ')' with optional white space; names (NOTATION) or name tokens.
	void ReadEnumeration(bool names)
	{
		Expect('(', "'('");
		for (;;)
		{
			SkipWhitespace();
			if (names)
				ReadName();
			else
				ReadNmtoken();
			SkipWhitespace();
			if (!AtEnd() && s_[pos_] == ')')
			{
				++pos_;
				return;
			}
			Expect('|', "'|' or ')'");
		}
	}

	AttributeType ReadAttributeType()
	{
		struct Keyword
		{
			const char* text;
			AttributeType type;
		};
		// Longest first, so ID does not match the start of IDREFS.
		static const Keyword keywords[] = {
			{"CDATA", AttributeType::CData},		 {"IDREFS", AttributeType::IdRefs},	   {"IDREF", AttributeType::IdRef},
			{"ID", AttributeType::Id},				 {"ENTITIES", AttributeType::Tokenized}, {"ENTITY", AttributeType::Tokenized},
			{"NMTOKENS", AttributeType::Tokenized}, {"NMTOKEN", AttributeType::Tokenized},
		};
		for (const Keyword& k : keywords)
		{
			const std::string_view text(k.text);
			if (StartsWith(text) && pos_ + text.size() < s_.size() && IsWhitespaceByte(s_[pos_ + text.size()]))
			{
				pos_ += text.size();
				return k.type;
			}
		}
		if (StartsWith("NOTATION"))
		{
			pos_ += 8;
			RequireWhitespace("NOTATION");
			ReadEnumeration(true);
			return AttributeType::Tokenized;
		}
		if (!AtEnd() && s_[pos_] == '(')
		{
			ReadEnumeration(false);
			return AttributeType::Tokenized;
		}
		Fail(pos_, kWF, "an attribute type was expected");
	}

	void ParseAttributeListDeclaration()
	{
		pos_ += 9;	// "<!ATTLIST"
		RequireWhitespace("<!ATTLIST");
		const std::string element(ReadName());
		for (;;)
		{
			const bool space = SkipWhitespace();
			if (AtEnd())
				Fail(pos_, kWF, "the attribute-list declaration is not closed");
			if (s_[pos_] == '>')
			{
				++pos_;
				return;
			}
			if (!space)
				Fail(pos_, kWF, "white space must separate attribute definitions");
			AttributeDecl decl;
			decl.name = std::string(ReadName());
			RequireWhitespace("the attribute name");
			decl.type = ReadAttributeType();
			RequireWhitespace("the attribute type");
			if (StartsWith("#REQUIRED"))
			{
				pos_ += 9;
			}
			else if (StartsWith("#IMPLIED"))
			{
				pos_ += 8;
			}
			else
			{
				if (StartsWith("#FIXED"))
				{
					pos_ += 6;
					RequireWhitespace("#FIXED");
				}
				decl.defaultValue = ReadAttributeValue();
				decl.hasDefault = true;
			}
			if (stopDeclarations_)
				continue;
			std::vector<AttributeDecl>& list = dtd_.attributeLists[element];
			const bool known = std::any_of(list.begin(), list.end(), [&](const AttributeDecl& d) { return d.name == decl.name; });
			if (!known)
				list.push_back(std::move(decl));  // the first declaration binds
		}
	}

	// An element or notation declaration: read to its '>' and dropped.
	void SkipDeclaration()
	{
		const size_t at = pos_;
		pos_ += 2;	// "<!"
		std::string scratch;
		for (;;)
		{
			if (AtEnd())
				Fail(at, kWF, "the declaration is not closed");
			const char c = s_[pos_];
			if (c == '>')
			{
				++pos_;
				return;
			}
			if (c == '"' || c == '\'')
			{
				ReadQuotedLiteral();
				continue;
			}
			TakeChar(scratch);
		}
	}

	// ---- markup

	void ParseComment(bool report)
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
		if (report)
		{
			FlushText();
			out_.Comment(text);
		}
	}

	void ParseProcessingInstruction(bool report)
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
		if (report)
		{
			FlushText();
			out_.ProcessingInstruction(target, data);
		}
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
				const size_t at = pos_;
				if (pos_ + 1 < s_.size() && s_[pos_ + 1] == '#')
				{
					utf8::Append(value, TakeCharacterReference());
					continue;
				}
				const std::string name = ReadEntityReferenceName(at);
				if (const char* predefined = PredefinedEntity(name))
					value += predefined;
				else
					ExpandInAttribute(at, name, FindGeneralEntity(at, name), value);
				continue;
			}
			if (c == '\t' || c == '\n' || c == '\r')
			{
				std::string scratch;
				TakeChar(scratch);	// CRLF counts once
				value += ' ';
				continue;
			}
			const size_t before = value.size();
			TakeChar(value);
			if (xml11_ && value.size() == before + 1 && value.back() == '\n')
				value.back() = ' ';	 // NEL or LSEP: a line end, so a space (XML 1.1 section 3.3.3)
		}
	}

	static uint8_t FlagsOf(AttributeType type)
	{
		if (type == AttributeType::Id)
			return kAttrIsId;
		if (type == AttributeType::IdRef || type == AttributeType::IdRefs)
			return kAttrIsIdrefs;
		return 0;
	}

	// Applies the DTD to the attributes just read: declared types (normalization, ID flags) and defaults.
	void ApplyAttributeDeclarations(const std::string& element)
	{
		for (PendingAttribute& a : attributes_)
		{
			if (a.qname == "xml:id")
			{
				a.value = NormalizeTokenized(a.value);
				a.flags = kAttrIsId;
				continue;
			}
			const AttributeDecl* decl = dtd_.FindAttribute(element, a.qname);
			if (decl != nullptr && decl->type != AttributeType::CData)
			{
				a.value = NormalizeTokenized(a.value);
				a.flags = FlagsOf(decl->type);
			}
		}
		const auto list = dtd_.attributeLists.find(element);
		if (list == dtd_.attributeLists.end())
			return;
		for (const AttributeDecl& decl : list->second)
		{
			if (!decl.hasDefault)
				continue;
			const bool given = std::any_of(attributes_.begin(), attributes_.end(), [&](const PendingAttribute& a) { return a.qname == decl.name; });
			if (given)
				continue;
			PendingAttribute a;
			a.qname = decl.name;
			a.value = decl.type == AttributeType::CData ? decl.defaultValue : NormalizeTokenized(decl.defaultValue);
			a.at = pos_;
			a.flags = FlagsOf(decl.type);
			attributes_.push_back(std::move(a));
		}
	}

	// The URI a prefix is bound to in scope ("" is the default namespace); false when it is not declared.
	bool LookUp(std::string_view prefix, std::string& uri) const
	{
		if (prefix == "xml")
		{
			uri = kXmlNamespace;
			return true;
		}
		for (auto it = bindings_.rbegin(); it != bindings_.rend(); ++it)
		{
			if (it->prefix == prefix)
			{
				if (!prefix.empty() && it->uri.empty())
					return false;  // undeclared (Namespaces in XML 1.1)
				uri = it->uri;
				return true;
			}
		}
		uri.clear();
		return prefix.empty();	// no default namespace means "no namespace"
	}

	// An element's or attribute's QName as an interned name (Namespaces in XML 1.0).
	NodeName Resolve(std::string_view qname, size_t at, bool isElement)
	{
		const size_t colon = qname.find(':');
		const std::string_view prefix = colon == std::string_view::npos ? std::string_view() : qname.substr(0, colon);
		const std::string_view local = colon == std::string_view::npos ? qname : qname.substr(colon + 1);
		if (!xmlchars::IsNCName(local) || (colon != std::string_view::npos && !xmlchars::IsNCName(prefix)))
			Fail(at, kNS, std::string(qname) + " is not a qualified name");
		if (prefix == "xmlns")
			Fail(at, kNS, "the prefix xmlns is reserved for namespace declarations");
		std::string uri;
		if (!prefix.empty() || isElement)
		{
			if (!LookUp(prefix, uri))
				Fail(at, kNS, "the prefix " + std::string(prefix) + " is not declared");
		}
		return NodeName{pool_.Allocate(uri, local), pool_.AllocatePrefix(prefix)};
	}

	// The xmlns and xmlns:prefix attributes among attributes_ become bindings in scope.
	NamespaceList TakeNamespaceDeclarations()
	{
		NamespaceList declared;
		for (PendingAttribute& a : attributes_)
		{
			if (a.qname != "xmlns" && a.qname.compare(0, 6, "xmlns:") != 0)
				continue;
			a.declaration = true;
			const std::string prefix = a.qname == "xmlns" ? std::string() : a.qname.substr(6);
			if (!prefix.empty() && !xmlchars::IsNCName(prefix))
				Fail(a.at, kNS, a.qname + " is not a valid namespace declaration");
			if (prefix == "xmlns")
				Fail(a.at, kNS, "the prefix xmlns cannot be declared");
			if (prefix == "xml")
			{
				if (a.value != kXmlNamespace)
					Fail(a.at, kNS, "the prefix xml can only be bound to " + std::string(kXmlNamespace));
				continue;  // it always is: nothing changes
			}
			if (a.value == kXmlNamespace)
				Fail(a.at, kNS, "only the prefix xml can be bound to " + std::string(kXmlNamespace));
			if (a.value == kXmlnsNamespace)
				Fail(a.at, kNS, "no prefix can be bound to " + std::string(kXmlnsNamespace));
			if (!prefix.empty() && a.value.empty() && !xml11_)
				Fail(a.at, kNS, "a prefix cannot be undeclared in XML 1.0");
			bindings_.push_back(ScopedBinding{prefix, a.value});
			declared.push_back(NamespaceBinding{pool_.AllocatePrefix(prefix), pool_.AllocateUri(a.value)});
		}
		return declared;
	}

	void ParseStartTag()
	{
		++pos_;	 // '<'
		const size_t elementAt = pos_;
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
			attributes_.push_back(PendingAttribute{std::move(name), std::move(value), at, 0});
		}
		ApplyAttributeDeclarations(qname);
		const size_t scopeStart = bindings_.size();
		const NamespaceList declared = TakeNamespaceDeclarations();
		const NodeName elementName = Resolve(qname, elementAt, true);
		for (size_t i = 0; i < attributes_.size(); ++i)
		{
			PendingAttribute& a = attributes_[i];
			if (a.declaration)
				continue;
			a.name = Resolve(a.qname, a.at, false);
			for (size_t j = 0; j < i; ++j)
			{
				if (!attributes_[j].declaration && attributes_[j].name.fp == a.name.fp)
					Fail(a.at, kNS, "the attributes " + attributes_[j].qname + " and " + a.qname + " have the same expanded name");
			}
		}
		out_.StartElement(elementName, declared);
		for (const PendingAttribute& a : attributes_)
		{
			if (!a.declaration)
				out_.Attribute(a.name, a.value, a.flags);
		}
		out_.EndStartTag();
		if (empty)
		{
			out_.EndElement();
			bindings_.resize(scopeStart);
		}
		else
		{
			open_.push_back(std::move(qname));
			scopeStarts_.push_back(scopeStart);
		}
	}

	void ParseEndTag()
	{
		const size_t at = pos_;
		pos_ += 2;	// "</"
		const std::string_view name = ReadName();
		SkipWhitespace();
		Expect('>', "'>' at the end of the end tag");
		if (!frames_.empty() && open_.size() <= frames_.back().openDepth)
			Fail(at, kWF, "an end tag in an entity's replacement text cannot close an element started outside it");
		if (name != open_.back())
			Fail(at, kWF, "the end tag </" + std::string(name) + "> does not match <" + open_.back() + ">");
		open_.pop_back();
		bindings_.resize(scopeStarts_.back());
		scopeStarts_.pop_back();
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
			{
				if (!frames_.empty())
				{
					if (open_.size() != frames_.back().openDepth)
						Fail(pos_, kWF, "an element started in an entity's replacement text must end there");
					PopFrame();
					continue;
				}
				Fail(pos_, kWF, "the element <" + open_.back() + "> is not closed");
			}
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
					ParseComment(true);
				}
				else if (StartsWith("<![CDATA["))
				{
					ParseCData();
				}
				else if (StartsWith("<?"))
				{
					ParseProcessingInstruction(true);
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
				TakeContentReference();
			}
			else
			{
				ParseCharData();
			}
		}
		if (!frames_.empty())
			Fail(pos_, kWF, "the root element ended inside an entity's replacement text");
	}
};

}	// namespace

void ParseXml(std::string_view utf8, const ParseOptions& options, NamePool& pool, Receiver& out, DtdInfo* dtdOut)
{
	Parser parser(utf8, options, pool, out, dtdOut);
	parser.Run();
}

}	// namespace kx
