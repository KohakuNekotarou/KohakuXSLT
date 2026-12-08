<xsl:stylesheet version="3.0" xmlns:xsl="http://www.w3.org/1999/XSL/Transform" xmlns:xs="http://www.w3.org/2001/XMLSchema" xmlns:f="urn:f" xmlns:map="http://www.w3.org/2005/xpath-functions/map">
<xsl:accumulator name="a" initial-value="()" as="item()*"><xsl:accumulator-rule match="e" select="($value, 1 to 1000)"/></xsl:accumulator>
<xsl:template name="xsl:initial-template"><xsl:variable name="d"><xsl:for-each select="1 to 1900"><e/></xsl:for-each></xsl:variable><r><xsl:value-of select="count($d/e[last()]/accumulator-after('a'))"/></r></xsl:template>
</xsl:stylesheet>
