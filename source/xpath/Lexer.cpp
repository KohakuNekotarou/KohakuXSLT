#include "xpath/Lexer.h"

#include "core/Error.h"
#include "core/Utf8.h"
#include "core/XmlChars.h"

namespace kx::xpath
{

namespace
{

constexpr const char* kSyntax = "XPST0003";

bool IsDigit(char c)
{
	return c >= '0' && c <= '9';
}

// Longest first within each starting character.
constexpr std::string_view kSymbols[] = {
	"!=", "..", "//", "||", "<<", "<=", ">>", ">=", "::", ":=", "=>",						  //
	"!",  "(",	")",  "[",	"]",  "{",	"}",  ",",	".",  "@",	"$",  "/", "|", "=", "<", ">",	//
	"+",  "-",	"*",  "?",	":",  "#",
};

// The value of a BracedURILiteral as xs:anyURI takes it: leading and trailing white space dropped, every
// run inside made one space.
std::string CollapseWhitespace(std::string_view s)
{
	std::string out;
	bool pending = false;
	for (const char c : s)
	{
		if (c == ' ' || c == '\t' || c == '\n' || c == '\r')
		{
			pending = !out.empty();
			continue;
		}
		if (pending)
		{
			out += ' ';
			pending = false;
		}
		out += c;
	}
	return out;
}

class Lexer
{
public:
	explicit Lexer(std::string_view s) : s_(s) {}

	std::vector<Token> Run()
	{
		std::vector<Token> tokens;
		for (;;)
		{
			tokens.push_back(Next());
			if (tokens.back().kind == TokenKind::End)
				return tokens;
		}
	}

private:
	std::string_view s_;
	size_t pos_ = 0;
	uint32_t line_ = 1;	 // of pos_
	uint32_t column_ = 1;

	[[noreturn]] void Fail(uint32_t line, uint32_t column, const std::string& message) const
	{
		throw XPathError(kSyntax, message, line, column);
	}

	bool AtEnd() const { return pos_ >= s_.size(); }

	bool StartsWith(std::string_view literal) const { return s_.compare(pos_, literal.size(), literal) == 0; }

	// The code point at p (0 at the end); length gets its byte count.
	char32_t PeekAt(size_t p, size_t& length) const
	{
		if (p >= s_.size())
		{
			length = 0;
			return 0;
		}
		size_t q = p;
		char32_t cp = 0;
		if (!utf8::Decode(s_, q, cp))
		{
			uint32_t line = line_;
			uint32_t column = column_;
			Locate(p, line, column);
			Fail(line, column, "the expression is not valid UTF-8 here");
		}
		length = q - p;
		return cp;
	}

	// The line and column of p, counting on from pos_ (p >= pos_, with no line end between them).
	void Locate(size_t p, uint32_t& line, uint32_t& column) const
	{
		line = line_;
		column = column_;
		for (size_t i = pos_; i < p && i < s_.size(); ++i)
		{
			if ((static_cast<unsigned char>(s_[i]) & 0xC0) != 0x80)
				++column;
		}
	}

	// Moves past one character, counting lines (CRLF is one line end).
	void TakeChar()
	{
		const char c = s_[pos_];
		if (c == '\n' || c == '\r')
		{
			++pos_;
			if (c == '\r' && !AtEnd() && s_[pos_] == '\n')
				++pos_;
			++line_;
			column_ = 1;
			return;
		}
		size_t length = 0;
		PeekAt(pos_, length);
		pos_ += length;
		++column_;
	}

	// Moves past n bytes of characters that are not line ends.
	void Skip(size_t n)
	{
		for (size_t i = 0; i < n; ++i)
		{
			if ((static_cast<unsigned char>(s_[pos_ + i]) & 0xC0) != 0x80)
				++column_;
		}
		pos_ += n;
	}

	bool NCNameStartAt(size_t p) const
	{
		size_t length = 0;
		const char32_t cp = PeekAt(p, length);
		return length != 0 && cp != ':' && xmlchars::IsNameStartChar(cp);
	}

	// An NCName at pos_ (its first character already known to start one).
	std::string_view TakeNCName()
	{
		const size_t start = pos_;
		for (;;)
		{
			size_t length = 0;
			const char32_t cp = PeekAt(pos_, length);
			if (length == 0 || cp == ':' || !xmlchars::IsNameChar(cp))
				break;
			pos_ += length;
			++column_;
		}
		return s_.substr(start, pos_ - start);
	}

	// White space and comments.
	void SkipSeparators()
	{
		for (;;)
		{
			if (AtEnd())
				return;
			const char c = s_[pos_];
			if (c == ' ' || c == '\t' || c == '\n' || c == '\r')
			{
				TakeChar();
				continue;
			}
			if (!StartsWith("(:"))
				return;
			const uint32_t line = line_;
			const uint32_t column = column_;
			size_t depth = 0;
			for (;;)
			{
				if (AtEnd())
					Fail(line, column, "the comment is not closed");
				if (StartsWith("(:"))
				{
					Skip(2);
					++depth;
				}
				else if (StartsWith(":)"))
				{
					Skip(2);
					if (--depth == 0)
						break;
				}
				else
				{
					TakeChar();
				}
			}
		}
	}

	Token Next()
	{
		SkipSeparators();
		Token t;
		t.line = line_;
		t.column = column_;
		t.offset = pos_;
		if (AtEnd())
			return t;
		const char c = s_[pos_];
		if (IsDigit(c) || (c == '.' && pos_ + 1 < s_.size() && IsDigit(s_[pos_ + 1])))
			TakeNumber(t);
		else if (c == '"' || c == '\'')
			TakeString(t);
		else if (StartsWith("Q{"))
			TakeBraced(t);
		else if (c == '*' && pos_ + 1 < s_.size() && s_[pos_ + 1] == ':' && NCNameStartAt(pos_ + 2))
			TakeLocalWildcard(t);
		else if (NCNameStartAt(pos_))
			TakeName(t);
		else
			TakeSymbol(t);
		return t;
	}

	void TakeNumber(Token& t)
	{
		const size_t start = pos_;
		t.kind = TokenKind::Integer;
		while (!AtEnd() && IsDigit(s_[pos_]))
			++pos_;
		if (!AtEnd() && s_[pos_] == '.')
		{
			t.kind = TokenKind::Decimal;
			++pos_;
			while (!AtEnd() && IsDigit(s_[pos_]))
				++pos_;
		}
		if (!AtEnd() && (s_[pos_] == 'e' || s_[pos_] == 'E'))
		{
			size_t p = pos_ + 1;
			if (p < s_.size() && (s_[p] == '+' || s_[p] == '-'))
				++p;
			if (p < s_.size() && IsDigit(s_[p]))
			{
				t.kind = TokenKind::Double;
				pos_ = p;
				while (!AtEnd() && IsDigit(s_[pos_]))
					++pos_;
			}
		}
		t.text = std::string(s_.substr(start, pos_ - start));
		column_ += static_cast<uint32_t>(pos_ - start);
		// A number must be separated from a name, another number or '.' after it (XPath 3.1 A.2.2).
		if (!AtEnd() && (IsDigit(s_[pos_]) || s_[pos_] == '.' || NCNameStartAt(pos_)))
			Fail(t.line, t.column, "the number " + t.text + " must be separated from what follows it");
	}

	void TakeString(Token& t)
	{
		t.kind = TokenKind::String;
		const char quote = s_[pos_];
		Skip(1);
		for (;;)
		{
			if (AtEnd())
				Fail(t.line, t.column, "the string literal is not closed");
			if (s_[pos_] == quote)
			{
				if (pos_ + 1 < s_.size() && s_[pos_ + 1] == quote)
				{
					t.text += quote;
					Skip(2);
					continue;
				}
				Skip(1);
				return;
			}
			const size_t before = pos_;
			TakeChar();
			t.text.append(s_.data() + before, pos_ - before);
		}
	}

	// Q{uri}local or Q{uri}*.
	void TakeBraced(Token& t)
	{
		Skip(2);  // "Q{"
		const size_t start = pos_;
		for (;;)
		{
			if (AtEnd())
				Fail(t.line, t.column, "the braced URI literal is not closed");
			if (s_[pos_] == '}')
				break;
			if (s_[pos_] == '{')
				Fail(line_, column_, "'{' is not allowed in a braced URI literal");
			TakeChar();
		}
		t.uri = CollapseWhitespace(s_.substr(start, pos_ - start));
		Skip(1);  // '}'
		if (!AtEnd() && s_[pos_] == '*')
		{
			Skip(1);
			t.kind = TokenKind::Wildcard;
			t.text = "Q{" + t.uri + "}*";
			return;
		}
		if (!NCNameStartAt(pos_))
			Fail(line_, column_, "a local name or '*' must follow the braced URI literal");
		t.kind = TokenKind::BracedName;
		t.local = std::string(TakeNCName());
		t.text = "Q{" + t.uri + "}" + t.local;
	}

	// *:local
	void TakeLocalWildcard(Token& t)
	{
		Skip(2);  // "*:"
		t.kind = TokenKind::Wildcard;
		t.local = std::string(TakeNCName());
		t.text = "*:" + t.local;
	}

	// NCName, prefix:local, or prefix:*. The colon of a QName has nothing around it (XPath 3.1 A.2.4.1).
	void TakeName(Token& t)
	{
		const std::string_view first = TakeNCName();
		if (!AtEnd() && s_[pos_] == ':')
		{
			if (pos_ + 1 < s_.size() && s_[pos_ + 1] == '*')
			{
				Skip(2);
				t.kind = TokenKind::Wildcard;
				t.prefix = std::string(first);
				t.text = t.prefix + ":*";
				return;
			}
			if (NCNameStartAt(pos_ + 1))
			{
				Skip(1);
				t.kind = TokenKind::Name;
				t.prefix = std::string(first);
				t.local = std::string(TakeNCName());
				t.text = t.prefix + ":" + t.local;
				return;
			}
		}
		t.kind = TokenKind::Name;
		t.local = std::string(first);
		t.text = t.local;
	}

	void TakeSymbol(Token& t)
	{
		for (const std::string_view symbol : kSymbols)
		{
			if (StartsWith(symbol))
			{
				Skip(symbol.size());
				t.kind = TokenKind::Symbol;
				t.text = std::string(symbol);
				return;
			}
		}
		size_t length = 0;
		PeekAt(pos_, length);
		Fail(t.line, t.column, "'" + std::string(s_.substr(pos_, length)) + "' cannot start a token");
	}
};

}	// namespace

std::vector<Token> Tokenize(std::string_view expression)
{
	return Lexer(expression).Run();
}

}	// namespace kx::xpath
