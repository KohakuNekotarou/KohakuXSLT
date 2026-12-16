<?xml version="1.0" encoding="UTF-8"?>
<!-- A glossary grouped by the row of the kana table its reading starts in (a, ka, sa ...), the rows in order and the
     terms in each by reading, as tagged text for InDesign. -->
<xsl:stylesheet version="3.0"
    xmlns:xsl="http://www.w3.org/1999/XSL/Transform"
    xmlns:xs="http://www.w3.org/2001/XMLSchema"
    xmlns:k="urn:kohaku-xslt:samples"
    xmlns:aid="http://ns.adobe.com/AdobeInDesign/4.0/"
    exclude-result-prefixes="xs k">

  <xsl:output method="xml" encoding="UTF-8" indent="no"/>

  <!-- The rows of the kana table, each led by its first kana. -->
  <xsl:variable name="rows" as="xs:string*"
      select="'あいうえお', 'かきくけこ', 'さしすせそ', 'たちつてと', 'なにぬねの', 'はひふへほ', 'まみむめも', 'やゆよ', 'らりるれろ', 'わをん'"/>

  <!-- The first kana of the row a reading starts in; a voiced or half-voiced kana counts as the plain one. -->
  <xsl:function name="k:row" as="xs:string">
    <xsl:param name="reading" as="xs:string"/>
    <xsl:variable name="first" select="translate(substring($reading, 1, 1),
        'がぎぐげござじずぜぞだぢづでどばびぶべぼぱぴぷぺぽ',
        'かきくけこさしすせそたちつてとはひふへほはひふへほ')"/>
    <xsl:sequence select="(substring($rows[contains(., $first)], 1, 1), '他')[1]"/>
  </xsl:function>

  <xsl:template match="/glossary">
    <Root>
      <Title aid:pstyle="タイトル"><xsl:value-of select="@title"/></Title>
      <xsl:text>&#10;</xsl:text>
      <xsl:for-each-group select="term" group-by="k:row(@reading)">
        <xsl:sort select="current-grouping-key()"/>
        <Group>
          <Heading aid:pstyle="見出し"><xsl:value-of select="current-grouping-key()"/>行</Heading>
          <xsl:text>&#10;</xsl:text>
          <xsl:for-each select="current-group()">
            <xsl:sort select="@reading"/>
            <Entry aid:pstyle="用語">
              <Term aid:cstyle="用語名"><xsl:value-of select="name"/></Term>
              <xsl:text>（</xsl:text>
              <xsl:value-of select="@reading"/>
              <xsl:text>）&#x3000;</xsl:text>
              <xsl:value-of select="desc"/>
            </Entry>
            <xsl:text>&#10;</xsl:text>
          </xsl:for-each>
        </Group>
      </xsl:for-each-group>
    </Root>
  </xsl:template>

</xsl:stylesheet>
