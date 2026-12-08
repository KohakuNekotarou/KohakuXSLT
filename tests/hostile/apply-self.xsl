<xsl:stylesheet version="3.0" xmlns:xsl="http://www.w3.org/1999/XSL/Transform" xmlns:xs="http://www.w3.org/2001/XMLSchema" xmlns:f="urn:f" >
<xsl:template name="xsl:initial-template"><xsl:variable name="d"><a/></xsl:variable><xsl:apply-templates select="$d/a"/></xsl:template><xsl:template match="a"><x><xsl:apply-templates select="."/></x></xsl:template>
</xsl:stylesheet>
