<!-- Makes the inputs of the streamed cases (cases.tsv, source made/...) beside its principal result, index.txt, which
     is written last: kxrun xslt -\-out <OutDir>/made/index.txt stream-inputs.xsl -->
<xsl:stylesheet version="3.0" xmlns:xsl="http://www.w3.org/1999/XSL/Transform">
  <xsl:output method="text"/>
  <xsl:template name="xsl:initial-template">
    <!-- 1,000,000 items, about 75 MB; @k rises, seven items to a key. -->
    <xsl:result-document href="big.xml" method="text">
      <xsl:text>&lt;doc></xsl:text>
      <xsl:for-each select="1 to 1000000">
        <xsl:value-of select="'&lt;item id=&quot;i' || . || '&quot; k=&quot;' || . idiv 7 || '&quot;>&lt;v>' || . mod 100 || '&lt;/v>&lt;t>some text for item ' || . || '&lt;/t>&lt;/item>&#10;'"/>
      </xsl:for-each>
      <xsl:text>&lt;/doc></xsl:text>
    </xsl:result-document>
    <!-- 100,000 items, not well-formed at the 50,000th. -->
    <xsl:result-document href="broken.xml" method="text">
      <xsl:text>&lt;doc></xsl:text>
      <xsl:for-each select="1 to 100000">
        <xsl:value-of select="'&lt;item id=&quot;i' || . || '&quot; k=&quot;' || . idiv 7 || '&quot;>&lt;v>' || . mod 100 || '&lt;/v>' || (if (. = 50000) then '&lt;oops>' else '') || '&lt;/item>&#10;'"/>
      </xsl:for-each>
      <xsl:text>&lt;/doc></xsl:text>
    </xsl:result-document>
    <!-- One text node of 300,000,000 characters. -->
    <xsl:result-document href="text-huge.xml" method="text">
      <xsl:text>&lt;doc></xsl:text>
      <xsl:for-each select="1 to 3000">
        <xsl:for-each select="1 to 1000"><xsl:text>xxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxx</xsl:text></xsl:for-each>
      </xsl:for-each>
      <xsl:text>&lt;/doc></xsl:text>
    </xsl:result-document>
    <!-- One element with 1,000,000 attributes. -->
    <xsl:result-document href="attributes-huge.xml" method="text">
      <xsl:text>&lt;doc>&lt;e</xsl:text>
      <xsl:for-each select="1 to 1000000">
        <xsl:value-of select="' a' || . || '=&quot;v&quot;'"/>
      </xsl:for-each>
      <xsl:text>/>&lt;/doc></xsl:text>
    </xsl:result-document>
    <!-- 100,000 elements x, each inside the one before. -->
    <xsl:result-document href="deep.xml" method="text">
      <xsl:text>&lt;doc></xsl:text>
      <xsl:for-each select="1 to 100000">&lt;x></xsl:for-each>
      <xsl:for-each select="1 to 100000">&lt;/x></xsl:for-each>
      <xsl:text>&lt;/doc></xsl:text>
    </xsl:result-document>
    <!-- 1,000 merge inputs of 200 items with rising @k, their list, and a list of big.xml twice. -->
    <xsl:for-each select="0 to 999">
      <xsl:variable name="i" select="."/>
      <xsl:result-document href="m/{$i}.xml" method="text">
        <xsl:value-of select="'&lt;doc>' || string-join((0 to 199) ! ('&lt;item k=&quot;' || . * 1000 + $i || '&quot;/>')) || '&lt;/doc>'"/>
      </xsl:result-document>
    </xsl:for-each>
    <xsl:result-document href="many.xml" method="text">
      <xsl:value-of select="'&lt;list>' || string-join((0 to 999) ! ('&lt;f>m/' || . || '.xml&lt;/f>')) || '&lt;/list>'"/>
    </xsl:result-document>
    <xsl:result-document href="two.xml" method="text">&lt;list>&lt;f>big.xml&lt;/f>&lt;f>big.xml&lt;/f>&lt;/list></xsl:result-document>
    <!-- A stylesheet whose xsl:fork has 1,000 branches over big.xml. -->
    <xsl:result-document href="stream-fork-many.xsl" method="text">
      <xsl:text>&lt;xsl:stylesheet version="3.0" xmlns:xsl="http://www.w3.org/1999/XSL/Transform">&lt;xsl:mode streamable="yes"/>&lt;xsl:template match="/">&lt;r>&lt;xsl:fork></xsl:text>
      <xsl:for-each select="0 to 999">
        <xsl:value-of select="'&lt;xsl:sequence select=&quot;count(doc/item[@k = ' || . || '])&quot;/>'"/>
      </xsl:for-each>
      <xsl:text>&lt;/xsl:fork>&lt;/r>&lt;/xsl:template>&lt;/xsl:stylesheet></xsl:text>
    </xsl:result-document>
    <xsl:text>made</xsl:text>
  </xsl:template>
</xsl:stylesheet>
