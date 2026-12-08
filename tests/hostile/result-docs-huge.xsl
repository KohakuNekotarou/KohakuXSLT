<xsl:stylesheet version="3.0" xmlns:xsl="http://www.w3.org/1999/XSL/Transform" xmlns:xs="http://www.w3.org/2001/XMLSchema" xmlns:f="urn:f" >
<xsl:template name="xsl:initial-template"><xsl:for-each select="1 to 1000000"><xsl:variable name="i" select="."/><xsl:for-each select="1 to 1000000"><xsl:result-document href="out/{$i}-{.}.xml"><a>text text text text text text text text</a></xsl:result-document></xsl:for-each></xsl:for-each></xsl:template>
</xsl:stylesheet>
