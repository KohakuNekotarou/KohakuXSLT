//! ISO Schematron (ISO/IEC 19757-3), the XSLT query bindings (xslt, xslt2, xslt3): a schema read (prepare: its
//! inclusions, abstract patterns and rules, the phase), translated into an XSLT stylesheet (translate), which the
//! processor compiles and runs; what it makes is the SVRL report, finished here (report): each failed assertion and
//! successful report is given the line and document of the node it is about, and their number is limited.
//! A schema without queryBinding is read with the xslt binding (XSLT 1.0's XPath, in XPath 1.0 compatibility mode),
//! as ISO Schematron's reference implementation reads it, and a warning says so: read as 3.0, a comparison of two
//! attributes could compare strings where 1.0 compares numbers, and a document could pass that fails.
//! Nothing here reads a file itself: the schema's inclusions are read by the caller's loader (job::schematron).

mod model;
mod prepare;
mod report;
mod translate;

use std::sync::Arc;

use crate::core::error::{SourcePlace, XPathError};
use crate::tree::Document;

pub use report::{Findings, ReportLimits, finish};

pub const SCHEMATRON_NAMESPACE: &str = "http://purl.oclc.org/dsdl/schematron";
pub const SVRL_NAMESPACE: &str = "http://purl.oclc.org/dsdl/svrl";
/// Kohaku XSLT's extension namespace: the attributes it adds to SVRL (kx:line, kx:document ...).
pub const KX_NAMESPACE: &str = "https://github.com/KohakuNekotarou/KohakuXSLT/ns";
/// What the translated stylesheet marks the report with for report::finish; never in a finished report.
pub(crate) const INTERNAL_NAMESPACE: &str = "urn:x-kohaku-xslt:schematron-internal";

/// A query binding this version reads.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Binding {
    /// XSLT 1.0: the expressions in XPath 1.0 compatibility mode.
    Xslt,
    Xslt2,
    Xslt3,
}

impl Binding {
    pub fn name(self) -> &'static str {
        match self {
            Binding::Xslt => "xslt",
            Binding::Xslt2 => "xslt2",
            Binding::Xslt3 => "xslt3",
        }
    }
}

/// How a schema is read.
#[derive(Clone, Debug)]
pub struct SchemaOptions {
    /// The phase: None for the schema's default (#DEFAULT); "#ALL" for every pattern.
    pub phase: Option<String>,
    /// The binding a schema without queryBinding is read with (Binding::Xslt unless the host says otherwise).
    pub without_binding: Binding,
}

impl Default for SchemaOptions {
    fn default() -> Self {
        Self { phase: None, without_binding: Binding::Xslt }
    }
}

/// The files a schema was read from: number 0 is the schema's own.
#[derive(Clone, Debug, Default)]
pub struct Files {
    pub uris: Vec<String>,
}

impl Files {
    pub(crate) fn add(&mut self, uri: &str) -> u32 {
        self.uris.push(uri.to_owned());
        (self.uris.len() - 1) as u32
    }

    pub fn uri(&self, file: u32) -> &str {
        self.uris.get(file as usize).map_or("", String::as_str)
    }
}

/// A schema made a stylesheet.
pub struct Translated {
    /// The stylesheet's tree, for xslt::compile (its base URI the schema's).
    pub stylesheet: Arc<Document>,
    pub binding: Binding,
    /// The phase in effect ("#ALL" or a phase's id).
    pub phase: String,
    pub files: Files,
    /// Line n of the stylesheet stands for (file, line) of the schema at lines[n - 1].
    lines: Vec<(u32, u32)>,
    pub warnings: Vec<String>,
}

impl Translated {
    /// error with its place in the stylesheet made the place in the schema it came from.
    pub fn placed(&self, mut error: XPathError) -> XPathError {
        if let Some(place) = &mut error.source
            && place.line != 0
            && let Some(&(file, line)) = self.lines.get(place.line as usize - 1)
        {
            **place = SourcePlace { module: Arc::from(self.files.uri(file)), line };
        }
        error
    }
}

/// The schema doc holds (read from uri, with its elements' lines), made a stylesheet; its inclusions read with
/// load (an absolute URI in, the document out). Errors: KXSC0001 a schema that is not one (the place says where),
/// KXSC0002 a query binding this version does not read, KXSC0003 a phase the schema does not have, KXSC0004 an
/// inclusion that cannot be read (a cycle, too deep, no such element).
pub fn translate(doc: &Arc<Document>, uri: &str, options: &SchemaOptions, load: &mut dyn FnMut(&str) -> Result<Arc<Document>, XPathError>) -> Result<Translated, XPathError> {
    let mut files = Files::default();
    files.add(uri);
    let Some(mut schema) = model::document_element(doc, 0)? else {
        return Err(XPathError::new("KXSC0001", format!("{uri}: the schema holds no element")));
    };
    if !schema.is(SCHEMATRON_NAMESPACE, "schema") {
        return Err(prepare::schema_error(&files, &schema, format!("the schema's outermost element is {{{}}}{}, not sch:schema (in {SCHEMATRON_NAMESPACE})", schema.uri, schema.local)));
    }
    let mut warnings = Vec::new();
    let binding = match schema.attr("queryBinding").map(str::trim) {
        None => {
            if options.without_binding == Binding::Xslt {
                warnings.push(format!("{uri}: the schema says no queryBinding: it is read with the xslt binding (XPath 1.0 compatibility mode), as ISO Schematron reads it"));
            } else {
                warnings.push(format!("{uri}: the schema says no queryBinding: it is read with the {} binding, as the host asked", options.without_binding.name()));
            }
            options.without_binding
        }
        Some("xslt") => Binding::Xslt,
        Some("xslt2") => Binding::Xslt2,
        Some("xslt3") => Binding::Xslt3,
        Some(other) => {
            return Err(prepare::at(&files, &schema, "KXSC0002", format!("queryBinding=\"{other}\" is not read by this version: it reads xslt, xslt2 and xslt3 (written so, in lower case)")));
        }
    };
    let mut stack = vec![uri.to_owned()];
    prepare::include(&mut schema, &mut files, load, &mut stack)?;
    prepare::expand_patterns(&mut schema, &files)?;
    prepare::expand_rules(&mut schema, &files)?;
    let t = translate::translate(&schema, &files, binding, options.phase.as_deref())?;
    Ok(Translated { stylesheet: t.doc, binding, phase: t.phase, files, lines: t.lines, warnings })
}

