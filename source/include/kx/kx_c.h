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

/* --- Jobs: a transformation, an XPath expression or an XQuery query on a thread of the library's own. ---
 * The caller starts a job, looks now and then whether it has ended (kx_job_wait), may ask it to stop, reads how it
 * ended, and frees it. A job is used from one thread at a time. A request, and everything it points to, need only
 * stay valid during the call that starts the job: the library copies what it keeps.
 * Requests begin with their own size, so that a caller built with an older header keeps working: fields past the
 * size given are taken as zero. Set every field you do not use to zero (memset, or {0}).
 * The values of the date and time functions' implicit timezone, the collations (InDesign's ICU, when it is there)
 * and the legacy encodings come from Windows. */

typedef struct kx_job kx_job;

/* A stylesheet parameter: name is a local name or Q{namespace-uri}local; value becomes an xs:untypedAtomic. */
typedef struct kx_param {
    const char* name;
    const char* value;
} kx_param;

/* Where the results of a transformation go as they are made, in place of kx_job_result and kx_job_secondary (which
 * are empty then). Its functions are called on the job's thread while it runs, with the request's output_context;
 * they, and what the context points to, must stay valid until the job has ended, and must not let a C++ exception
 * out. */
typedef struct kx_output_sink {
    size_t size;                    /* sizeof(kx_output_sink) */
    /* A result begins: uri its absolute URI (the principal result's is base_output_uri, "" when that is NULL),
     * encoding its encoding's name in upper case. What it returns is given to write and close for this result;
     * NULL: the result is not taken, and the job ends with KXIO0004. */
    void* (*open)(void* context, const char* uri, const char* encoding);
    /* length bytes more of the result, in its encoding. 0: they are not taken, and the job ends with KXIO0004. */
    int (*write)(void* context, void* result, const char* bytes, size_t length);
    /* The result ends, once for each open that returned one: complete is 1 when all of it was written, 0 when the
     * job ended first (failed, or was stopped). A complete result can still belong to a job that fails after:
     * keep the results only once the job has succeeded. NULL: not called. */
    void (*close)(void* context, void* result, int complete);
} kx_output_sink;

typedef struct kx_transform_request {
    size_t size;                    /* sizeof(kx_transform_request) */
    const char* stylesheet_path;    /* NULL: the stylesheet the source names for itself (xml-stylesheet) */
    const char* source_path;        /* the source document's file; or */
    const char* source_bytes;       /* the source document in memory, source_length bytes (no more than twice
                                       max_bytes, or the job ends with KXLM0003) in any encoding the */
    size_t source_length;           /*   parser knows, with source_base_uri (NULL for none) its URI. */
    const char* source_base_uri;    /*   Neither: no source. Both: the request is refused. */
    const kx_param* params;         /* param_count stylesheet parameters */
    size_t param_count;
    const char* initial_template;   /* a name as kx_param's; NULL: xsl:initial-template, or the template rules */
    const char* initial_mode;       /* a name, "#unnamed" or "#default"; NULL: the default. Not with a template. */
    unsigned int time_limit_ms;     /* how long the whole job may take; 0: 120000 */
    unsigned long long max_bytes;   /* how many bytes the whole job may make, roughly, and half of what its thread
                                       may hold at once; 0: 512 MiB */
    int forbid_evaluate;            /* not 0: xsl:evaluate is not there */
    int forbid_transform;           /* not 0: fn:transform is not there */
    const char* base_output_uri;    /* the principal result's URI, which xsl:result-document resolves against */
    int stream_source;              /* not 0: the source is read as a stream, when the stylesheet's initial mode is
                                       streamable and nothing else needs the whole tree (kx_job_streamed says
                                       whether it was); then a source of any size is held in a little memory */
    const kx_output_sink* output_sink; /* NULL: the results are kept, for kx_job_result and kx_job_secondary */
    void* output_context;           /* given to output_sink's functions */
    int allow_unstreamable;         /* not 0: a mode, function, accumulator, xsl:source-document and the like
                                       declared streamable that is not (XSLT 3.0 chapter 19) runs with its
                                       document read whole; 0: it is refused (XTSE3430) */
} kx_transform_request;

typedef struct kx_xpath_request {
    size_t size;                    /* sizeof(kx_xpath_request) */
    const char* expression;
    const char* source_path;        /* the context item's document, as kx_transform_request's source */
    const char* source_bytes;
    size_t source_length;
    const char* source_base_uri;
    unsigned int time_limit_ms;     /* 0: 120000 */
    unsigned long long max_bytes;   /* 0: 512 MiB */
} kx_xpath_request;

typedef struct kx_xquery_request {
    size_t size;                    /* sizeof(kx_xquery_request) */
    const char* query_path;         /* the query's file (a main module); or */
    const char* query_text;         /* the query itself, with query_base_uri (NULL for none) its base URI. */
    const char* query_base_uri;     /*   Neither, or both: the request is refused. */
    const char* source_path;        /* the context item's document, as kx_transform_request's source */
    const char* source_bytes;
    size_t source_length;
    const char* source_base_uri;
    const kx_param* params;         /* param_count external variables, each an xs:untypedAtomic */
    size_t param_count;
    unsigned int time_limit_ms;     /* 0: 120000 */
    unsigned long long max_bytes;   /* 0: 512 MiB */
} kx_xquery_request;

/* Starts the job and returns at once. Never NULL: a request that cannot be honoured (NULL, a size of nothing, a
 * string that is not UTF-8, a name that is none) is a job that has ended with the error KXIO0002. */
kx_job* kx_transform_start(const kx_transform_request* request);
kx_job* kx_xpath_start(const kx_xpath_request* request);
/* The result is the query's value serialized as its output declarations say (XML, with an XML declaration, when
 * it declares none); kx_job_result_shape and the events read the value itself, as for an XPath expression. */
kx_job* kx_xquery_start(const kx_xquery_request* request);

/* Waits at most ms milliseconds (0: only looks) for the job to end. 1: it has ended (and at once for NULL); 0: it is
 * still running. */
int kx_job_wait(kx_job* job, unsigned int ms);

/* Asks the job to stop: it ends soon after, with the error KXLM0002. Nothing changes for one that has ended. */
void kx_job_cancel(kx_job* job);

/* Frees the job and every string it gave; a job still running is asked to stop and waited for. NULL is fine. */
void kx_job_free(kx_job* job);

/* What follows reads a job that has ended - one kx_job_wait has returned 1 for. The job owns every string, which
 * lasts until kx_job_free. No string returned is NULL: there is "" where there is nothing to say, as for a job that
 * is NULL or has not ended. */

/* 1: the job gave its result; 0: it ended with an error (or is NULL, or has not ended). */
int kx_job_succeeded(const kx_job* job);

/* The error as a line for a person: "<file>:<line>: <code>: <message>" for one with a place in a stylesheet,
 * "<file>:<line>:<column>: <message>" for a document that is not well-formed, else "<code>: <message>" or what
 * went wrong with a file. An error in an XPath expression ends with " (<line>:<column> in the expression)": the
 * place in the expression's text, not a line of the file. "" for a job that succeeded. */
const char* kx_job_error(const kx_job* job);

/* The error's name: "XTSE0010", "FOAR0001", "XML-WF" ...; of this library's own, "KXLM0001" to "KXLM0007" for a
 * limit passed (KXLM0002: the time, or stopped; KXLM0003: the bytes), "KXIO0001" for a file that cannot be read,
 * "KXIO0002" for a request refused, "KXIO0004" for a result the output sink did not take, "KXIE0001" for an error
 * inside the library. */
const char* kx_job_error_code(const kx_job* job);

/* Where the error is, when that is known: the URI of the stylesheet module, or of the document that is not
 * well-formed, and the line in it (from 1). "" and 0 otherwise. */
const char* kx_job_error_file(const kx_job* job);
unsigned int kx_job_error_line(const kx_job* job);

/* The principal result serialized as its output definition says, in the encoding it names: *length bytes (length
 * may be NULL), not NUL-terminated. For an XPath job: its value as a line for a person, in UTF-8. */
const char* kx_job_result(const kx_job* job, size_t* length);
/* The encoding's name in upper case: "UTF-8", "UTF-16" ... */
const char* kx_job_result_encoding(const kx_job* job);

/* 1: the transformation succeeded and read its source as a stream (kx_transform_request's stream_source); 0
 * otherwise. */
int kx_job_streamed(const kx_job* job);

/* What the principal result (an XPath job's value) holds at its top, comments, processing instructions and white
 * space aside: 1 one element; 0 nothing; 2 text; 3 two elements or more; 4 an item that is no node of a tree (an
 * atomic value, a map, an attribute on its own ...). -1 for a job with no result. */
int kx_job_result_shape(const kx_job* job);

/* The principal result's nodes as events, for a caller that builds its own tree. Names are NUL-terminated (uri and
 * prefix "" for none); text comes with its length in bytes and is not NUL-terminated. An entry that is NULL is not
 * called. For each element: start_element, its namespace declarations (prefix "" for the default namespace),
 * its attributes, then its content, then end_element. */
typedef struct kx_result_events {
    size_t size;                    /* sizeof(kx_result_events) */
    void (*start_element)(void* context, const char* uri, const char* prefix, const char* local);
    void (*namespace_declaration)(void* context, const char* prefix, const char* uri);
    void (*attribute)(void* context, const char* uri, const char* prefix, const char* local, const char* value, size_t length);
    void (*characters)(void* context, const char* text, size_t length);
    void (*comment)(void* context, const char* text, size_t length);
    void (*processing_instruction)(void* context, const char* target, const char* data, size_t length);
    void (*end_element)(void* context);
} kx_result_events;

/* Calls events for every node of the principal result, in document order, on the calling thread: the comments and
 * processing instructions beside a root element too; the document nodes themselves are no event. 1: all were given.
 * 0, with no event given: the result's shape is 4, the job has no result, or events is NULL. The entries must not
 * let a C++ exception out. */
int kx_job_result_events(const kx_job* job, const kx_result_events* events, void* context);

/* The secondary results (xsl:result-document), in the order they were made: none is written to a file. */
size_t kx_job_secondary_count(const kx_job* job);
const char* kx_job_secondary_uri(const kx_job* job, size_t index);
const char* kx_job_secondary(const kx_job* job, size_t index, size_t* length);
const char* kx_job_secondary_encoding(const kx_job* job, size_t index);

/* Where the caller may write the secondary result whose URI is uri (kx_job_secondary_uri) when it writes the
 * principal result to the file principal_path: the path the file: URI names, for the caller to give back with
 * kx_free_string. It is under the principal result's folder (".." and %2E%2E folded first) and below it; NULL, with
 * *error set to why, for any other URI - out of that folder, on another drive or machine, a device (NUL, COM1 ...,
 * \\.\...), a name with ':' (an alternate data stream), a URI that is not file:. Reads nothing and makes nothing.
 * Two URIs can still name one file, as Windows does not tell case apart: the caller compares the paths it gets,
 * without case, before it writes any. */
char* kx_secondary_path(const char* principal_path, const char* uri, char** error);

/* What xsl:message wrote, each message as its string value: also for a transformation that failed, the messages
 * before the error. *terminated (it may be NULL) is 1 for a message that ended the transformation. */
size_t kx_job_message_count(const kx_job* job);
const char* kx_job_message(const kx_job* job, size_t index, int* terminated);

/* The warnings of a transformation that succeeded. */
size_t kx_job_warning_count(const kx_job* job);
const char* kx_job_warning(const kx_job* job, size_t index);

/* The version the stylesheet in the file says it is written for ("1.0", "3.0" ...): the version attribute of its
 * xsl:stylesheet, xsl:transform or xsl:package, the xsl:version of a simplified stylesheet. The caller gives the
 * string back with kx_free_string. NULL, with *error set as kx_job_error's line, for a file that cannot be read
 * or is no stylesheet. Reads the file on the calling thread. */
char* kx_stylesheet_version(const char* path, char** error);

/* For tests of the boundary: panics inside the library and returns -1. */
int kx_selftest_panic(void);

#ifdef __cplusplus
}
#endif

#endif /* KX_C_H */
