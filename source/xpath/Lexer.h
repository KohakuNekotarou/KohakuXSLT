// The tokens of an XPath 3.1 expression (XPath 3.1 Appendix A.2). The lexer has no context: whether a
// name is a keyword, an element name or a function name, and what a bare '*' means, the parser decides.
#pragma once

#include <cstddef>
#include <cstdint>
#include <string>
#include <string_view>
#include <vector>

namespace kx::xpath
{

enum class TokenKind
{
	End,		 // after the last token
	Name,		 // NCName or QName: "l" or "p:l"
	BracedName,	 // URIQualifiedName: Q{uri}local
	Wildcard,	 // "p:*", "*:l" or "Q{uri}*" (a bare '*' is a Symbol)
	Integer,
	Decimal,
	Double,
	String,
	Symbol,
};

struct Token
{
	TokenKind kind = TokenKind::End;
	// Name and Wildcard: as written; BracedName: "Q{uri}local" (the uri whitespace-collapsed); numbers: as
	// written; String: the value (doubled quotes undone); Symbol: the symbol.
	std::string text;
	std::string prefix;	 // Name "p:l", Wildcard "p:*"
	std::string uri;	 // BracedName, Wildcard "Q{uri}*"
	std::string local;	 // Name, BracedName, Wildcard "*:l"
	uint32_t line = 1;	 // where it starts: 1-based, the column counting code points
	uint32_t column = 1;
	size_t offset = 0;	// its first byte
};

// The tokens of expression, ending with an End token. Whitespace and comments (which nest) are dropped.
// Throws XPathError (XPST0003) at the first malformed token.
std::vector<Token> Tokenize(std::string_view expression);

}	// namespace kx::xpath
