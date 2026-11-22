/* Kohaku XSLT - the C entry points of the Rust library kohaku_xslt.lib, for the InDesign plug-ins.
 * Strings are UTF-8 and NUL-terminated unless a length comes with them. No entry point lets a failure inside the
 * library reach the caller: a panic is caught and reported as the entry point's failure. A string the library
 * returns through a char** belongs to the caller, who gives it back with kx_free_string (NULL is fine).
 * Link with kohaku_xslt.lib and the system libraries the Rust standard library uses:
 *   kernel32.lib ntdll.lib userenv.lib ws2_32.lib dbghelp.lib synchronization.lib
 * This header defines no macros other than its guard, so it can follow any other header. */
#ifndef KX_C_H
#define KX_C_H

#include <stddef.h>

#ifdef __cplusplus
extern "C" {
#endif

/* The library's name and version: "Kohaku XSLT <major>.<minor>.<patch>". The library owns the string. */
const char* kx_version(void);

/* Gives back a string the library returned. */
void kx_free_string(char* s);

/* Every external DTD and entity is read from files (a relative one from the document's own path); http:, https:
 * and other URIs are not fetched. Shift_JIS, EUC-JP and the other Windows code pages are read through Windows. */

/* Reads an XML file and writes it back out as UTF-8 XML. 1 on success; 0 on failure, with *error set (when error
 * is not NULL): "<path>:<line>:<column>: <message>" when the input is not well-formed, else what went wrong. */
int kx_copy_xml_file(const char* in_path, const char* out_path, char** error);

/* Parses an XML file. 1 when it is well-formed; 0 otherwise, *error set as kx_copy_xml_file sets it. */
int kx_check_xml_file(const char* path, char** error);

/* kx_copy_xml_file in memory: the length bytes at bytes (any encoding the parser knows) as UTF-8 XML in *out.
 * base_uri (NULL for none) names the document in errors and is the base for relative external identifiers. */
int kx_copy_xml(const char* bytes, size_t length, const char* base_uri, char** out, char** error);

/* For tests of the boundary: panics inside the library and returns -1. */
int kx_selftest_panic(void);

#ifdef __cplusplus
}
#endif

#endif /* KX_C_H */
