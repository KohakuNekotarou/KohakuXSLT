/* Kohaku XSLT - the C entry points of the Rust library kohaku_xslt.lib, for the InDesign plug-ins.
 * Strings are UTF-8. No entry point lets a failure inside the library reach the caller: a panic is caught and
 * reported as the entry point's failure value.
 * Link with kohaku_xslt.lib and the system libraries the Rust standard library uses:
 *   kernel32.lib ntdll.lib userenv.lib ws2_32.lib dbghelp.lib synchronization.lib
 * This header defines no macros other than its guard and includes nothing, so it can follow any other header. */
#ifndef KX_C_H
#define KX_C_H

#ifdef __cplusplus
extern "C" {
#endif

/* The library's name and version: "Kohaku XSLT <major>.<minor>.<patch>". The library owns the string. */
const char* kx_version(void);

/* For tests of the boundary: panics inside the library and returns -1. */
int kx_selftest_panic(void);

#ifdef __cplusplus
}
#endif

#endif /* KX_C_H */
