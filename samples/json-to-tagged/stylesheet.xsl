<?xml version="1.0" encoding="UTF-8"?>
<!-- A JSON catalogue as tagged text for InDesign: one paragraph per line, paragraph styles named with
     aid:pstyle and character styles with aid:cstyle. -->
<xsl:stylesheet version="3.0"
    xmlns:xsl="http://www.w3.org/1999/XSL/Transform"
    xmlns:xs="http://www.w3.org/2001/XMLSchema"
    xmlns:map="http://www.w3.org/2005/xpath-functions/map"
    xmlns:aid="http://ns.adobe.com/AdobeInDesign/4.0/"
    exclude-result-prefixes="xs map">

  <xsl:output method="xml" encoding="UTF-8" indent="no"/>

  <xsl:template match="/catalog-source">
    <xsl:variable name="catalog" as="map(*)" select="json-doc(resolve-uri(@href, base-uri(.)))"/>
    <Root>
      <Title aid:pstyle="タイトル"><xsl:value-of select="$catalog?title"/></Title>
      <xsl:text>&#10;</xsl:text>
      <xsl:for-each select="$catalog?items?*">
        <Item>
          <Name aid:pstyle="商品名">
            <Code aid:cstyle="品番"><xsl:value-of select="?code"/></Code>
            <xsl:text>&#x3000;</xsl:text>
            <xsl:value-of select="?name"/>
          </Name>
          <xsl:text>&#10;</xsl:text>
          <Price aid:pstyle="価格"><xsl:value-of select="format-number(?price, '#,##0')"/>円（税込）</Price>
          <xsl:text>&#10;</xsl:text>
          <xsl:if test="exists(?tags?*)">
            <Tags aid:pstyle="タグ"><xsl:value-of select="string-join(?tags?*, '・')"/></Tags>
            <xsl:text>&#10;</xsl:text>
          </xsl:if>
          <xsl:if test="map:contains(., 'note')">
            <Note aid:pstyle="注記">※<xsl:value-of select="?note"/></Note>
            <xsl:text>&#10;</xsl:text>
          </xsl:if>
        </Item>
      </xsl:for-each>
    </Root>
  </xsl:template>

</xsl:stylesheet>
