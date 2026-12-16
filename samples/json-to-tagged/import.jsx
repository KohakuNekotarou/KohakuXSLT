// Imports source.xml from this script's folder into a new InDesign document through stylesheet.xsl.
// The stylesheet is XSLT 3.0: InDesign's own XSLT processor (1.0) cannot run it, so the import needs
// Kohaku XSLT's import hook in the InDesign plug-in.
#target indesign

(function () {
    var folder = File($.fileName).parent;
    var doc = app.documents.add();
    var preferences = doc.xmlImportPreferences;
    preferences.allowTransform = true;
    preferences.transformFilename = File(folder.fsName + "/stylesheet.xsl");
    doc.importXML(File(folder.fsName + "/source.xml"));
})();
