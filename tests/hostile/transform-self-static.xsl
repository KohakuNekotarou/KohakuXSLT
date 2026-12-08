<xsl:stylesheet version="3.0" xmlns:xsl="http://www.w3.org/1999/XSL/Transform" xmlns:xs="http://www.w3.org/2001/XMLSchema" xmlns:f="urn:f" xmlns:map="http://www.w3.org/2005/xpath-functions/map">
<xsl:variable name="v" static="yes" select="transform(map{'stylesheet-location': static-base-uri(), 'delivery-format': 'raw'})?output"/>
<xsl:template name="xsl:initial-template"><r/></xsl:template>
</xsl:stylesheet>
