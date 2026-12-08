<xsl:stylesheet version="3.0" xmlns:xsl="http://www.w3.org/1999/XSL/Transform" xmlns:xs="http://www.w3.org/2001/XMLSchema" xmlns:f="urn:f" >
<xsl:template name="xsl:initial-template"><r><xsl:value-of select="count(for $i in 1 to 1000000, $j in 1 to 1000000 return 1[$i = -1])"/></r></xsl:template>
</xsl:stylesheet>
