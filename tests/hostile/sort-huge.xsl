<xsl:stylesheet version="3.0" xmlns:xsl="http://www.w3.org/1999/XSL/Transform" xmlns:xs="http://www.w3.org/2001/XMLSchema" xmlns:f="urn:f" xmlns:map="http://www.w3.org/2005/xpath-functions/map">
<xsl:template name="xsl:initial-template"><xsl:variable name="pad" select="string-join((1 to 300) ! 'x')"/><r><xsl:for-each select="1 to 1000"><xsl:variable name="sorted" as="item()*"><xsl:perform-sort select="1 to 2000000"><xsl:sort select="$pad || ."/></xsl:perform-sort></xsl:variable><xsl:value-of select="count($sorted)"/></xsl:for-each></r></xsl:template>
</xsl:stylesheet>
