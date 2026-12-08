<xsl:stylesheet version="3.0" xmlns:xsl="http://www.w3.org/1999/XSL/Transform" xmlns:xs="http://www.w3.org/2001/XMLSchema" xmlns:f="urn:f" xmlns:map="http://www.w3.org/2005/xpath-functions/map">
<xsl:template name="xsl:initial-template"><xsl:variable name="s" select="string-join((1 to 100000) ! 'xxxxxxxxxx')"/><r><xsl:value-of select="1 to 2000000" separator="{$s}"/></r></xsl:template>
</xsl:stylesheet>
