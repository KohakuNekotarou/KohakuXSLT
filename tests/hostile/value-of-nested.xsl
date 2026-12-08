<xsl:stylesheet version="3.0" xmlns:xsl="http://www.w3.org/1999/XSL/Transform">
<xsl:template name="xsl:initial-template"><r><xsl:call-template name="a"><xsl:with-param name="d" select="1"/></xsl:call-template></r></xsl:template>
<xsl:template name="a"><xsl:param name="d"/><xsl:value-of><xsl:for-each select="1 to 8000"><xsl:text>a</xsl:text></xsl:for-each><xsl:if test="$d lt 900"><xsl:call-template name="a"><xsl:with-param name="d" select="$d + 1"/></xsl:call-template></xsl:if></xsl:value-of></xsl:template>
</xsl:stylesheet>
