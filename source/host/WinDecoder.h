// Decoding the encodings the library does not know itself (Shift_JIS, EUC-JP and the like) with
// Windows' code pages. The library is Windows-only, but it keeps every Windows call under host/.
#pragma once

#include "xml/XmlParser.h"

namespace kx::host
{

// A DecodeHook backed by MultiByteToWideChar. It knows Shift_JIS (and its aliases Windows-31J,
// CP932, MS932, SJIS), EUC-JP, ISO-2022-JP, windows-1250..1258, ISO-8859-2..9, GBK, GB2312,
// Big5, EUC-KR and KOI8-R; for any other name, or bytes the code page rejects, it returns false.
DecodeHook WindowsDecodeHook();

}	// namespace kx::host
