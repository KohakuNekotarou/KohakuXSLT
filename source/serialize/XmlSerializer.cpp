#include "serialize/XmlSerializer.h"

#include "tree/Axis.h"

namespace kx
{

namespace
{

void EscapeText(std::string& out, std::string_view text)
{
	for (const char c : text)
	{
		switch (c)
		{
		case '&':
			out += "&amp;";
			break;
		case '<':
			out += "&lt;";
			break;
		case '>':
			out += "&gt;";
			break;
		case '\r':
			out += "&#xD;";
			break;
		default:
			out += c;
			break;
		}
	}
}

void EscapeAttribute(std::string& out, std::string_view text)
{
	for (const char c : text)
	{
		switch (c)
		{
		case '&':
			out += "&amp;";
			break;
		case '<':
			out += "&lt;";
			break;
		case '"':
			out += "&quot;";
			break;
		case '\t':
			out += "&#x9;";
			break;
		case '\n':
			out += "&#xA;";
			break;
		case '\r':
			out += "&#xD;";
			break;
		default:
			out += c;
			break;
		}
	}
}

}	// namespace

XmlSerializer::XmlSerializer(std::string& out, const NamePool& pool, SerializeOptions options)
	: out_(out), pool_(pool), options_(options)
{
}

void XmlSerializer::Begin()
{
	if (started_)
		return;
	started_ = true;
	if (!options_.omitXmlDeclaration)
		out_ += "<?xml version=\"1.0\" encoding=\"UTF-8\"?>";
}

void XmlSerializer::CloseTag()
{
	if (tagOpen_)
	{
		out_ += '>';
		tagOpen_ = false;
	}
}

void XmlSerializer::WriteQName(const NodeName& name)
{
	const std::string_view prefix = pool_.Prefix(name.prefix);
	if (!prefix.empty())
	{
		out_ += prefix;
		out_ += ':';
	}
	out_ += pool_.Local(name.fp);
}

bool XmlSerializer::BoundTo(PrefixCode prefix, UriCode uri) const
{
	for (auto it = bindings_.rbegin(); it != bindings_.rend(); ++it)
	{
		if (it->prefix == prefix)
			return it->uri == uri;
	}
	if (prefix == pool_.XmlPrefix())
		return uri == pool_.XmlUri();
	return prefix == 0 && uri == 0;	 // nothing declared: the default namespace is "none"
}

void XmlSerializer::Declare(PrefixCode prefix, UriCode uri)
{
	bindings_.push_back(NamespaceBinding{prefix, uri});
	if (prefix == 0)
	{
		out_ += " xmlns=\"";
	}
	else
	{
		out_ += " xmlns:";
		out_ += pool_.Prefix(prefix);
		out_ += "=\"";
	}
	EscapeAttribute(out_, pool_.UriText(uri));
	out_ += '"';
}

void XmlSerializer::StartDocument(std::string_view)
{
	Begin();
}

void XmlSerializer::EndDocument()
{
	CloseTag();
}

void XmlSerializer::StartElement(const NodeName& name, const NamespaceList& declaredHere)
{
	Begin();
	CloseTag();
	out_ += '<';
	WriteQName(name);
	tagOpen_ = true;
	scopes_.push_back(bindings_.size());
	open_.push_back(name);
	for (const NamespaceBinding& b : declaredHere)
	{
		if (b.prefix != pool_.XmlPrefix() && !BoundTo(b.prefix, b.uri))
			Declare(b.prefix, b.uri);
	}
	const UriCode uri = pool_.UriCodeOf(name.fp);
	if (!BoundTo(name.prefix, uri))
		Declare(name.prefix, uri);
}

void XmlSerializer::Attribute(const NodeName& name, std::string_view value, uint8_t)
{
	const UriCode uri = pool_.UriCodeOf(name.fp);
	if (name.prefix != 0 && !BoundTo(name.prefix, uri))
		Declare(name.prefix, uri);
	out_ += ' ';
	WriteQName(name);
	out_ += "=\"";
	EscapeAttribute(out_, value);
	out_ += '"';
}

void XmlSerializer::EndStartTag() {}

void XmlSerializer::EndElement()
{
	if (tagOpen_)
	{
		out_ += "/>";
		tagOpen_ = false;
	}
	else
	{
		out_ += "</";
		WriteQName(open_.back());
		out_ += '>';
	}
	open_.pop_back();
	bindings_.resize(scopes_.back());
	scopes_.pop_back();
}

void XmlSerializer::Characters(std::string_view text)
{
	Begin();
	CloseTag();
	EscapeText(out_, text);
}

void XmlSerializer::Comment(std::string_view text)
{
	Begin();
	CloseTag();
	out_ += "<!--";
	out_ += text;
	out_ += "-->";
}

void XmlSerializer::ProcessingInstruction(std::string_view target, std::string_view data)
{
	Begin();
	CloseTag();
	out_ += "<?";
	out_ += target;
	if (!data.empty())
	{
		out_ += ' ';
		out_ += data;
	}
	out_ += "?>";
}

namespace
{

// The subtree at root, in document order, closing elements as the depth comes back up.
void EmitSubtree(const Document& doc, uint32_t root, Receiver& out)
{
	const NamePool& pool = doc.Pool();
	std::vector<uint32_t> open;
	const uint32_t rootDepth = doc.DepthOf(root);
	for (uint32_t j = root; j < doc.NodeCount() && (j == root || doc.DepthOf(j) > rootDepth); ++j)
	{
		while (!open.empty() && doc.DepthOf(open.back()) >= doc.DepthOf(j))
		{
			out.EndElement();
			open.pop_back();
		}
		switch (doc.KindOf(j))
		{
		case NodeKind::Element:
		{
			NamespaceList declared;
			if (j == root)
			{
				declared = InScopeBindings(doc, j);	 // what it inherits must come with it
			}
			else
			{
				const uint32_t first = doc.FirstNamespaceOf(j);
				for (uint32_t n = first; n < first + doc.NamespaceCountOf(j); ++n)
					declared.push_back(doc.NamespaceDeclaration(n));
			}
			out.StartElement(doc.NameOf(j), declared);
			const uint32_t a0 = doc.FirstAttributeOf(j);
			for (uint32_t a = a0; a < a0 + doc.AttributeCountOf(j); ++a)
				out.Attribute(doc.AttributeName(a), doc.AttributeValue(a), doc.AttributeFlags(a));
			out.EndStartTag();
			open.push_back(j);
			break;
		}
		case NodeKind::Text:
			out.Characters(doc.TextOf(j));
			break;
		case NodeKind::Comment:
			out.Comment(doc.TextOf(j));
			break;
		case NodeKind::ProcessingInstruction:
			out.ProcessingInstruction(pool.Local(doc.NameOf(j).fp), doc.TextOf(j));
			break;
		default:
			break;	// the document node itself writes nothing
		}
	}
	while (!open.empty())
	{
		out.EndElement();
		open.pop_back();
	}
}

}	// namespace

void SerializeNode(const NodeRef& node, const NamePool& pool, const SerializeOptions& options, std::string& out)
{
	XmlSerializer serializer(out, pool, options);
	const Document& doc = *node.doc;
	switch (node.Kind())
	{
	case NodeKind::Document:
		serializer.StartDocument(doc.BaseUri());
		EmitSubtree(doc, 0, serializer);
		serializer.EndDocument();
		return;
	case NodeKind::Element:
		EmitSubtree(doc, node.index, serializer);
		serializer.EndDocument();
		return;
	case NodeKind::Text:
		serializer.Characters(doc.TextOf(node.index));
		return;
	case NodeKind::Comment:
		serializer.Comment(doc.TextOf(node.index));
		return;
	case NodeKind::ProcessingInstruction:
		serializer.ProcessingInstruction(pool.Local(doc.NameOf(node.index).fp), doc.TextOf(node.index));
		return;
	default:
		serializer.Characters(node.StringValue());	// attribute and namespace nodes: their value
		return;
	}
}

}	// namespace kx
