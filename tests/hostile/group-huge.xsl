<xsl:stylesheet version="3.0" xmlns:xsl="http://www.w3.org/1999/XSL/Transform" xmlns:xs="http://www.w3.org/2001/XMLSchema" xmlns:f="urn:f" xmlns:map="http://www.w3.org/2005/xpath-functions/map">
<xsl:template name="xsl:initial-template"><r><xsl:for-each select="1 to 1000"><xsl:for-each-group select="1 to 2000000" group-by="."><xsl:if test="position() = last()"><g/></xsl:if></xsl:for-each-group></xsl:for-each></r></xsl:template>
</xsl:stylesheet>
