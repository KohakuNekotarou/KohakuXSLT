<xsl:stylesheet version="3.0" xmlns:xsl="http://www.w3.org/1999/XSL/Transform" xmlns:xs="http://www.w3.org/2001/XMLSchema" xmlns:f="urn:f" >
<xsl:function name="f:f"><xsl:param name="n"/><xsl:sequence select="f:f($n + 1) + 1"/></xsl:function><xsl:template name="xsl:initial-template"><r><xsl:value-of select="f:f(1)"/></r></xsl:template>
</xsl:stylesheet>
