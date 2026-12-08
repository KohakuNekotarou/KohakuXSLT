<xsl:stylesheet version="3.0" xmlns:xsl="http://www.w3.org/1999/XSL/Transform">
<xsl:template name="xsl:initial-template"><xsl:call-template name="a"><xsl:with-param name="s" select="1 to 100000"/><xsl:with-param name="d" select="1"/></xsl:call-template></xsl:template>
<xsl:template name="a"><xsl:param name="s"/><xsl:param name="d"/><xsl:if test="$d lt 900"><xsl:call-template name="a"><xsl:with-param name="s" select="$s"/><xsl:with-param name="d" select="$d + 1"/></xsl:call-template></xsl:if><x><xsl:value-of select="count($s)"/></x></xsl:template>
</xsl:stylesheet>
