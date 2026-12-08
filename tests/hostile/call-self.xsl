<xsl:stylesheet version="3.0" xmlns:xsl="http://www.w3.org/1999/XSL/Transform" xmlns:xs="http://www.w3.org/2001/XMLSchema" xmlns:f="urn:f" >
<xsl:template name="xsl:initial-template"><xsl:call-template name="a"/></xsl:template><xsl:template name="a"><x><xsl:call-template name="a"/></x></xsl:template>
</xsl:stylesheet>
