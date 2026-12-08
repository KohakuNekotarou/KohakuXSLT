<xsl:stylesheet version="3.0" xmlns:xsl="http://www.w3.org/1999/XSL/Transform" xmlns:xs="http://www.w3.org/2001/XMLSchema" xmlns:f="urn:f" xmlns:map="http://www.w3.org/2005/xpath-functions/map">
<xsl:template name="xsl:initial-template"><r><xsl:copy-of select="parse-xml(string-join((1 to 200000) ! '&lt;a>') || string-join((1 to 200000) ! '&lt;/a>'))"/></r></xsl:template>
</xsl:stylesheet>
