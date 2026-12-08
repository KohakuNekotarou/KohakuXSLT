<xsl:stylesheet version="3.0" xmlns:xsl="http://www.w3.org/1999/XSL/Transform" xmlns:xs="http://www.w3.org/2001/XMLSchema" xmlns:f="urn:f" >
<xsl:template name="xsl:initial-template"><r><xsl:for-each select="1 to 1000000"><xsl:for-each select="1 to 1000000"><xsl:variable name="t"><a><b/></a></xsl:variable><xsl:variable name="n"><xsl:number select="$t/a/b" level="any"/></xsl:variable><xsl:if test="$n = '0'"><x/></xsl:if></xsl:for-each></xsl:for-each></r></xsl:template>
</xsl:stylesheet>
