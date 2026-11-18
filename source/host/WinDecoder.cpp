#include "host/WinDecoder.h"

#include "core/Utf8.h"

#include <windows.h>

#include <climits>
#include <string>

namespace kx::host
{

namespace
{

struct CodePageName
{
	const char* name;  // lower case
	UINT codePage;
};

const CodePageName kCodePages[] = {
	{"shift_jis", 932},	   {"shift-jis", 932},	  {"sjis", 932},		 {"windows-31j", 932},	{"cp932", 932},
	{"ms932", 932},		   {"x-sjis", 932},		  {"euc-jp", 20932},	 {"x-euc-jp", 20932},	{"iso-2022-jp", 50220},
	{"windows-1250", 1250}, {"windows-1251", 1251}, {"windows-1252", 1252}, {"windows-1253", 1253}, {"windows-1254", 1254},
	{"windows-1255", 1255}, {"windows-1256", 1256}, {"windows-1257", 1257}, {"windows-1258", 1258}, {"iso-8859-2", 28592},
	{"iso-8859-3", 28593},	{"iso-8859-4", 28594},	{"iso-8859-5", 28595},	{"iso-8859-6", 28596},	{"iso-8859-7", 28597},
	{"iso-8859-8", 28598},	{"iso-8859-9", 28599},	{"iso-8859-15", 28605}, {"gbk", 936},			{"gb2312", 936},
	{"big5", 950},		   {"euc-kr", 949},		  {"koi8-r", 20866},	 {"koi8-u", 21866},
};

// MultiByteToWideChar refuses MB_ERR_INVALID_CHARS for these code pages (its documentation lists them).
bool TakesNoFlags(UINT cp)
{
	return cp == 42 || (cp >= 50220 && cp <= 50229) || cp == 52936 || cp == 54936 || (cp >= 57002 && cp <= 57011) || cp == 65000;
}

bool Decode(const std::string& encodingName, std::string_view bytes, std::string& out)
{
	std::string name(encodingName);
	for (char& c : name)
	{
		if (c >= 'A' && c <= 'Z')
			c = static_cast<char>(c - 'A' + 'a');
	}
	UINT codePage = 0;
	for (const CodePageName& entry : kCodePages)
	{
		if (name == entry.name)
		{
			codePage = entry.codePage;
			break;
		}
	}
	if (codePage == 0 || bytes.size() > static_cast<size_t>(INT_MAX))
		return false;
	out.clear();
	if (bytes.empty())
		return true;
	const DWORD flags = TakesNoFlags(codePage) ? 0 : MB_ERR_INVALID_CHARS;
	const int length = static_cast<int>(bytes.size());
	const int units = MultiByteToWideChar(codePage, flags, bytes.data(), length, nullptr, 0);
	if (units <= 0)
		return false;
	std::wstring wide(static_cast<size_t>(units), L'\0');
	if (MultiByteToWideChar(codePage, flags, bytes.data(), length, wide.data(), units) != units)
		return false;
	out.reserve(wide.size() * 3 / 2);
	for (size_t i = 0; i < wide.size(); ++i)
	{
		char32_t u = static_cast<char32_t>(wide[i]);
		if (u >= 0xD800 && u <= 0xDBFF)
		{
			if (i + 1 >= wide.size() || wide[i + 1] < 0xDC00 || wide[i + 1] > 0xDFFF)
				return false;
			u = 0x10000 + ((u - 0xD800) << 10) + (static_cast<char32_t>(wide[i + 1]) - 0xDC00);
			++i;
		}
		else if (u >= 0xDC00 && u <= 0xDFFF)
		{
			return false;
		}
		utf8::Append(out, u);
	}
	return true;
}

}	// namespace

DecodeHook WindowsDecodeHook()
{
	return &Decode;
}

}	// namespace kx::host
