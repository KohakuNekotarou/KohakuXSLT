<xsl:stylesheet version="3.0" xmlns:xsl="http://www.w3.org/1999/XSL/Transform" xmlns:xs="http://www.w3.org/2001/XMLSchema" xmlns:f="urn:f" >
<xsl:template name="xsl:initial-template"><xsl:for-each select="1 to 1000000"><xsl:for-each select="1 to 1000000"><xsl:message>message message message message message message message</xsl:message></xsl:for-each></xsl:for-each></xsl:template>
</xsl:stylesheet>
