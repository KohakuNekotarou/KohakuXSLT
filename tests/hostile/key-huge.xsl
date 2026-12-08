<xsl:stylesheet version="3.0" xmlns:xsl="http://www.w3.org/1999/XSL/Transform" xmlns:xs="http://www.w3.org/2001/XMLSchema" xmlns:f="urn:f" xmlns:map="http://www.w3.org/2005/xpath-functions/map">
<xsl:key name="k" match="e" use="1 to 1000"/>
<xsl:template name="xsl:initial-template"><xsl:variable name="d"><xsl:for-each select="1 to 100000"><e/></xsl:for-each></xsl:variable><r><xsl:value-of select="count(key('k', 7, $d))"/></r></xsl:template>
</xsl:stylesheet>
