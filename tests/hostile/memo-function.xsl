<xsl:stylesheet version="3.0" xmlns:xsl="http://www.w3.org/1999/XSL/Transform" xmlns:xs="http://www.w3.org/2001/XMLSchema" xmlns:f="urn:f" >
<xsl:variable name="long" select="string-join((1 to 20000) ! 'xxxxxxxxxx')"/>
<xsl:function name="f:m" as="xs:integer" new-each-time="no"><xsl:param name="s" as="xs:string"/><xsl:param name="i" as="xs:integer"/><xsl:sequence select="$i"/></xsl:function>
<xsl:template name="xsl:initial-template"><r><xsl:value-of select="count(for $i in 1 to 1000000, $j in 1 to 1000000 return f:m($long, $i * 1000000 + $j)[. = 0])"/></r></xsl:template>
</xsl:stylesheet>
