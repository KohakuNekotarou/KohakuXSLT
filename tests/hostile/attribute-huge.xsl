<xsl:stylesheet version="3.0" xmlns:xsl="http://www.w3.org/1999/XSL/Transform" xmlns:xs="http://www.w3.org/2001/XMLSchema" xmlns:f="urn:f" xmlns:map="http://www.w3.org/2005/xpath-functions/map">
<xsl:template name="xsl:initial-template"><xsl:variable name="s" select="string-join((1 to 10000) ! 'xxxxxxxxxx')"/><r><xsl:for-each select="1 to 1000000"><e a="{$s}{$s}"/></xsl:for-each></r></xsl:template>
</xsl:stylesheet>
