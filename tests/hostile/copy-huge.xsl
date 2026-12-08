<xsl:stylesheet version="3.0" xmlns:xsl="http://www.w3.org/1999/XSL/Transform" xmlns:xs="http://www.w3.org/2001/XMLSchema" xmlns:f="urn:f" xmlns:map="http://www.w3.org/2005/xpath-functions/map">
<xsl:template name="xsl:initial-template"><xsl:variable name="t"><xsl:for-each select="1 to 10000"><e a="1">text text text text</e></xsl:for-each></xsl:variable><r><xsl:for-each select="1 to 1000000"><xsl:copy-of select="$t"/></xsl:for-each></r></xsl:template>
</xsl:stylesheet>
