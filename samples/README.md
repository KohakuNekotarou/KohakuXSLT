# Samples

Each folder holds an XML document to import (`source.xml`), an XSLT 3.0 stylesheet (`stylesheet.xsl`), the
result Kohaku XSLT gives (`expected.xml`), and an InDesign script that imports the document through the
stylesheet (`import.jsx`). The results are tagged text for InDesign: one paragraph per line, paragraph styles
named with `aid:pstyle` and character styles with `aid:cstyle`.

- `json-to-tagged/` - a catalogue kept as JSON (`catalog.json`), read with `json-doc` from the file the source
  document names, as tagged text: prices with digit grouping, optional fields left out when absent.
- `grouping/` - a glossary in no order, grouped with `xsl:for-each-group` by the row of the kana table its
  reading starts in (a voiced kana counts as the plain one), the rows in order and the terms by reading.
- `japanese-dates/` - a company history with its dates in the Japanese calendar (`format-date` with the
  calendar `JE`): the era, the year (the first year of an era written gan-nen), the month, the day and the day
  of the week, in kanji numerals for vertical setting, or in digits with `-p numerals=digits`
  (`expected-digits.xml`).

To run one with the command-line tool:

    kxrun xslt samples/grouping/stylesheet.xsl samples/grouping/source.xml

`kxrun`'s tests run every sample and compare its result with the expected one.

`import.jsx` needs the plug-in's XSLT 3.0 import hook: InDesign's own XSLT processor runs XSLT 1.0 only and
refuses these stylesheets.
