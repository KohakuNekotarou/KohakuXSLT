// What the parser keeps from a document's DTD (internal and external subsets): entity declarations and
// attribute-list declarations. (Element and notation declarations are read and dropped: a
// non-validating parser needs nothing from them.)
#pragma once

#include <string>
#include <string_view>
#include <unordered_map>
#include <vector>

namespace kx
{

struct EntityDecl
{
	std::string value;	// the replacement text of an internal entity
	bool external = false;
	bool unparsed = false;	// external with NDATA
	std::string systemId;
	std::string publicId;
	std::string notation;
	std::string baseUri;  // the URI of the document or external text it was declared in
};

enum class AttributeType
{
	CData,
	Id,
	IdRef,
	IdRefs,
	Tokenized,	// ENTITY, ENTITIES, NMTOKEN, NMTOKENS, NOTATION or an enumeration
};

struct AttributeDecl
{
	std::string name;
	AttributeType type = AttributeType::CData;
	bool hasDefault = false;  // a default value, #FIXED or not
	std::string defaultValue;  // normalized as CDATA when declared
};

struct DtdModel
{
	std::unordered_map<std::string, EntityDecl> generalEntities;
	std::unordered_map<std::string, EntityDecl> parameterEntities;
	std::unordered_map<std::string, std::vector<AttributeDecl>> attributeLists;	 // by element name

	// The declaration of attribute attr on element, or nullptr.
	const AttributeDecl* FindAttribute(std::string_view element, std::string_view attr) const;
};

// The extra normalization of a non-CDATA attribute value (XML 1.0 section 3.3.3): leading and
// trailing spaces dropped, every run of spaces made one space.
std::string NormalizeTokenized(std::string_view cdataNormalized);

}	// namespace kx
