<xsl:stylesheet version="3.0" xmlns:xsl="http://www.w3.org/1999/XSL/Transform" xmlns:xs="http://www.w3.org/2001/XMLSchema" xmlns:f="urn:f" >
<xsl:template name="xsl:initial-template"><xsl:variable name="all" as="document-node()*"><xsl:for-each select="1 to 1000000"><xsl:for-each select="1 to 1000000"><xsl:document><a>text text text text text text</a></xsl:document></xsl:for-each></xsl:for-each></xsl:variable><r><xsl:value-of select="count($all)"/></r></xsl:template>
</xsl:stylesheet>
