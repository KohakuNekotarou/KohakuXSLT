<?xml version="1.0" encoding="UTF-8"?>
<!-- A company history with its dates in the Japanese calendar (era names and the years counted in them), in kanji
     numerals for vertical setting or in digits: format-date with the calendar JE. The first year of an era is
     written gan-nen, as books write it, not one. -->
<xsl:stylesheet version="3.0"
    xmlns:xsl="http://www.w3.org/1999/XSL/Transform"
    xmlns:xs="http://www.w3.org/2001/XMLSchema"
    xmlns:k="urn:kohaku-xslt:samples"
    xmlns:aid="http://ns.adobe.com/AdobeInDesign/4.0/"
    exclude-result-prefixes="xs k">

  <xsl:output method="xml" encoding="UTF-8" indent="no"/>

  <!-- kanji: numerals in kanji (vertical setting); digits: Arabic digits (horizontal setting). -->
  <xsl:param name="numerals" as="xs:string" select="'kanji'"/>

  <!-- The date in the Japanese calendar: era, year (gan-nen for the first), month, day and the day of the week. -->
  <xsl:function name="k:wareki" as="xs:string">
    <xsl:param name="date" as="xs:date"/>
    <xsl:param name="numeral" as="xs:string"/>
    <xsl:variable name="year" select="xs:integer(format-date($date, '[Y1]', 'ja', 'JE', ()))"/>
    <xsl:sequence select="format-date($date, '[E]', 'ja', 'JE', ())
        || (if ($year eq 1) then '元' else format-integer($year, $numeral)) || '年'
        || format-date($date, '[M' || $numeral || ']月[D' || $numeral || ']日（[FNn,*-1]）', 'ja', 'JE', ())"/>
  </xsl:function>

  <xsl:template match="/history">
    <xsl:variable name="numeral" select="if ($numerals eq 'digits') then '1' else '一'"/>
    <Root>
      <Title aid:pstyle="タイトル"><xsl:value-of select="@company"/>のあゆみ</Title>
      <xsl:text>&#10;</xsl:text>
      <xsl:for-each select="event">
        <Event aid:pstyle="年表">
          <Date aid:cstyle="年月日"><xsl:value-of select="k:wareki(xs:date(@date), $numeral)"/></Date>
          <xsl:text>&#x3000;</xsl:text>
          <xsl:value-of select="."/>
        </Event>
        <xsl:text>&#10;</xsl:text>
      </xsl:for-each>
    </Root>
  </xsl:template>

</xsl:stylesheet>
