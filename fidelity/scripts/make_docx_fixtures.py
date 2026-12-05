#!/usr/bin/env python3
# This Source Code Form is subject to the terms of the Mozilla Public
# License, v. 2.0. If a copy of the MPL was not distributed with this
# file, You can obtain one at https://mozilla.org/MPL/2.0/.
"""Hand-written OOXML fixtures for crates/docx/tests/fixtures.

    python3 fidelity/scripts/make_docx_fixtures.py crates/docx/tests/fixtures

Two files: `handwritten-minimal.docx` (every feature the reader maps, in the
smallest package that has it, plus parts skriv carries through untouched) and
`google-docs-style.docx` (what a Google Docs export looks like: explicit run
properties everywhere, `w:lang`, nil borders, nine-level numbering, table
styles named by letter).
"""

import base64
import sys
import zipfile
from pathlib import Path

W = 'xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"'
R = 'xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships"'
WP = 'xmlns:wp="http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing"'
A = 'xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main"'
PIC = 'xmlns:pic="http://schemas.openxmlformats.org/drawingml/2006/picture"'
NS = f"{W} {R} {WP} {A} {PIC}"
REL = "http://schemas.openxmlformats.org/officeDocument/2006/relationships"
DECL = '<?xml version="1.0" encoding="UTF-8" standalone="yes"?>\n'

# A 2x2 red and blue PNG.
PNG = base64.b64decode(
    "iVBORw0KGgoAAAANSUhEUgAAAAIAAAACCAIAAAD91JpzAAAAFElEQVR4nGP8z8Dwn4GBgYEJRIAAAEQ2Af+gKIQGAAAAAElFTkSuQmCC"
)


def rels(items):
    s = DECL + '<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">'
    for i, t, target, *ext in items:
        mode = ' TargetMode="External"' if ext else ""
        s += f'<Relationship Id="{i}" Type="{t}" Target="{target}"{mode}/>'
    return s + "</Relationships>"


def content_types(overrides, defaults=(("rels", "application/vnd.openxmlformats-package.relationships+xml"), ("xml", "application/xml"), ("png", "image/png"))):
    s = DECL + '<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types">'
    for e, t in defaults:
        s += f'<Default Extension="{e}" ContentType="{t}"/>'
    for p, t in overrides:
        s += f'<Override PartName="{p}" ContentType="{t}"/>'
    return s + "</Types>"


WML = "application/vnd.openxmlformats-officedocument.wordprocessingml."


def write(path, parts):
    with zipfile.ZipFile(path, "w", zipfile.ZIP_DEFLATED) as z:
        for name, data in parts:
            z.writestr(name, data)


def minimal():
    styles = f"""{DECL}<w:styles {W}>
<w:docDefaults><w:rPrDefault><w:rPr><w:rFonts w:ascii="Calibri" w:hAnsi="Calibri"/><w:sz w:val="22"/><w:lang w:val="da-DK"/></w:rPr></w:rPrDefault>
<w:pPrDefault><w:pPr><w:spacing w:after="160" w:line="259" w:lineRule="auto"/></w:pPr></w:pPrDefault></w:docDefaults>
<w:style w:type="paragraph" w:default="1" w:styleId="Normal"><w:name w:val="Normal"/><w:qFormat/></w:style>
<w:style w:type="paragraph" w:styleId="Overskrift1"><w:name w:val="heading 1"/><w:basedOn w:val="Normal"/><w:next w:val="Normal"/><w:qFormat/><w:pPr><w:keepNext/><w:spacing w:before="240" w:after="60"/><w:outlineLvl w:val="0"/></w:pPr><w:rPr><w:b/><w:color w:val="1F3864"/><w:sz w:val="32"/></w:rPr></w:style>
<w:style w:type="paragraph" w:styleId="Overskrift2"><w:name w:val="heading 2"/><w:basedOn w:val="Overskrift1"/><w:next w:val="Normal"/><w:pPr><w:outlineLvl w:val="1"/></w:pPr><w:rPr><w:sz w:val="26"/></w:rPr></w:style>
<w:style w:type="paragraph" w:styleId="Titel"><w:name w:val="Title"/><w:basedOn w:val="Normal"/><w:qFormat/><w:pPr><w:jc w:val="center"/></w:pPr><w:rPr><w:sz w:val="52"/></w:rPr></w:style>
<w:style w:type="paragraph" w:styleId="Citat"><w:name w:val="Quote"/><w:basedOn w:val="Normal"/><w:pPr><w:ind w:left="720" w:right="720"/></w:pPr><w:rPr><w:i/></w:rPr></w:style>
<w:style w:type="paragraph" w:styleId="Listeafsnit"><w:name w:val="List Paragraph"/><w:basedOn w:val="Normal"/><w:pPr><w:ind w:left="720"/><w:contextualSpacing/></w:pPr></w:style>
<w:style w:type="paragraph" w:styleId="Fodnotetekst"><w:name w:val="footnote text"/><w:basedOn w:val="Normal"/><w:pPr><w:spacing w:after="0" w:line="240" w:lineRule="auto"/></w:pPr><w:rPr><w:sz w:val="20"/></w:rPr></w:style>
<w:style w:type="character" w:styleId="Fodnotehenvisning"><w:name w:val="footnote reference"/><w:rPr><w:vertAlign w:val="superscript"/></w:rPr></w:style>
<w:style w:type="character" w:styleId="Hyperlink"><w:name w:val="Hyperlink"/><w:rPr><w:color w:val="0563C1"/><w:u w:val="single"/></w:rPr></w:style>
<w:style w:type="character" w:styleId="Kraftig"><w:name w:val="Strong"/><w:rPr><w:b/></w:rPr></w:style>
<w:style w:type="paragraph" w:styleId="Sidehoved"><w:name w:val="header"/><w:basedOn w:val="Normal"/><w:pPr><w:tabs><w:tab w:val="center" w:pos="4819"/><w:tab w:val="right" w:pos="9638"/></w:tabs><w:spacing w:after="0"/></w:pPr></w:style>
<w:style w:type="paragraph" w:styleId="Sidefod"><w:name w:val="footer"/><w:basedOn w:val="Normal"/><w:pPr><w:tabs><w:tab w:val="center" w:pos="4819"/><w:tab w:val="right" w:pos="9638"/></w:tabs><w:spacing w:after="0"/></w:pPr></w:style>
<w:style w:type="table" w:styleId="Tabelgitter"><w:name w:val="Table Grid"/><w:tblPr><w:tblBorders><w:top w:val="single" w:sz="4" w:space="0" w:color="auto"/><w:left w:val="single" w:sz="4" w:space="0" w:color="auto"/><w:bottom w:val="single" w:sz="4" w:space="0" w:color="auto"/><w:right w:val="single" w:sz="4" w:space="0" w:color="auto"/><w:insideH w:val="single" w:sz="4" w:space="0" w:color="auto"/><w:insideV w:val="single" w:sz="4" w:space="0" w:color="auto"/></w:tblBorders></w:tblPr></w:style>
</w:styles>"""
    numbering = f"""{DECL}<w:numbering {W}>
<w:abstractNum w:abstractNumId="0"><w:multiLevelType w:val="hybridMultilevel"/>
<w:lvl w:ilvl="0"><w:start w:val="1"/><w:numFmt w:val="bullet"/><w:lvlText w:val="&#8226;"/><w:lvlJc w:val="left"/><w:pPr><w:ind w:left="720" w:hanging="360"/></w:pPr></w:lvl>
<w:lvl w:ilvl="1"><w:start w:val="1"/><w:numFmt w:val="bullet"/><w:lvlText w:val="o"/><w:lvlJc w:val="left"/><w:pPr><w:ind w:left="1440" w:hanging="360"/></w:pPr></w:lvl></w:abstractNum>
<w:abstractNum w:abstractNumId="1"><w:multiLevelType w:val="multilevel"/>
<w:lvl w:ilvl="0"><w:start w:val="1"/><w:numFmt w:val="decimal"/><w:lvlText w:val="%1."/><w:lvlJc w:val="left"/><w:pPr><w:ind w:left="720" w:hanging="360"/></w:pPr></w:lvl>
<w:lvl w:ilvl="1"><w:start w:val="1"/><w:numFmt w:val="lowerLetter"/><w:lvlText w:val="%2)"/><w:lvlJc w:val="left"/><w:pPr><w:ind w:left="1440" w:hanging="360"/></w:pPr></w:lvl></w:abstractNum>
<w:num w:numId="1"><w:abstractNumId w:val="0"/></w:num>
<w:num w:numId="2"><w:abstractNumId w:val="1"/></w:num>
<w:num w:numId="3"><w:abstractNumId w:val="1"/><w:lvlOverride w:ilvl="0"><w:startOverride w:val="1"/></w:lvlOverride></w:num>
</w:numbering>"""
    footnotes = f"""{DECL}<w:footnotes {NS}>
<w:footnote w:type="separator" w:id="-1"><w:p><w:r><w:separator/></w:r></w:p></w:footnote>
<w:footnote w:type="continuationSeparator" w:id="0"><w:p><w:r><w:continuationSeparator/></w:r></w:p></w:footnote>
<w:footnote w:id="1"><w:p><w:pPr><w:pStyle w:val="Fodnotetekst"/></w:pPr><w:r><w:rPr><w:rStyle w:val="Fodnotehenvisning"/></w:rPr><w:footnoteRef/></w:r><w:r><w:t xml:space="preserve"> Se kilden for detaljer.</w:t></w:r></w:p></w:footnote>
</w:footnotes>"""
    header = f"""{DECL}<w:hdr {NS}><w:p><w:pPr><w:pStyle w:val="Sidehoved"/></w:pPr><w:r><w:t>Sagsnr. 2024-17</w:t></w:r><w:r><w:tab/></w:r><w:r><w:tab/></w:r><w:r><w:t>Kommunen</w:t></w:r></w:p></w:hdr>"""
    footer = f"""{DECL}<w:ftr {NS}><w:p><w:pPr><w:pStyle w:val="Sidefod"/><w:jc w:val="center"/></w:pPr><w:r><w:t xml:space="preserve">Side </w:t></w:r><w:r><w:fldChar w:fldCharType="begin"/></w:r><w:r><w:instrText xml:space="preserve"> PAGE </w:instrText></w:r><w:r><w:fldChar w:fldCharType="separate"/></w:r><w:r><w:t>1</w:t></w:r><w:r><w:fldChar w:fldCharType="end"/></w:r><w:r><w:t xml:space="preserve"> af </w:t></w:r><w:fldSimple w:instr=" NUMPAGES "><w:r><w:t>2</w:t></w:r></w:fldSimple></w:p></w:ftr>"""
    first = f"""{DECL}<w:ftr {NS}><w:p><w:pPr><w:pStyle w:val="Sidefod"/></w:pPr><w:r><w:t>Forside</w:t></w:r></w:p></w:ftr>"""
    body = f"""{DECL}<w:document {NS}><w:body>
<w:p><w:pPr><w:pStyle w:val="Titel"/></w:pPr><w:r><w:t>Håndskrevet prøve</w:t></w:r></w:p>
<w:p><w:pPr><w:pStyle w:val="Overskrift1"/></w:pPr><w:bookmarkStart w:id="0" w:name="indledning"/><w:r><w:t>Indledning</w:t></w:r><w:bookmarkEnd w:id="0"/></w:p>
<w:p><w:r><w:t xml:space="preserve">Almindelig tekst med </w:t></w:r><w:r><w:rPr><w:b/></w:rPr><w:t>fed</w:t></w:r><w:r><w:t xml:space="preserve">, </w:t></w:r><w:r><w:rPr><w:i/></w:rPr><w:t>kursiv</w:t></w:r><w:r><w:t xml:space="preserve">, </w:t></w:r><w:r><w:rPr><w:u w:val="single"/></w:rPr><w:t>understreget</w:t></w:r><w:r><w:t xml:space="preserve"> og </w:t></w:r><w:r><w:rPr><w:color w:val="C00000"/><w:sz w:val="28"/></w:rPr><w:t>rød</w:t></w:r><w:r><w:t xml:space="preserve"> m</w:t></w:r><w:r><w:rPr><w:vertAlign w:val="superscript"/></w:rPr><w:t>2</w:t></w:r><w:r><w:t xml:space="preserve"> H</w:t></w:r><w:r><w:rPr><w:vertAlign w:val="subscript"/></w:rPr><w:t>2</w:t></w:r><w:r><w:t>O.</w:t></w:r><w:r><w:t xml:space="preserve"> Fodnote</w:t></w:r><w:r><w:rPr><w:rStyle w:val="Fodnotehenvisning"/></w:rPr><w:footnoteReference w:id="1"/></w:r><w:r><w:t xml:space="preserve"> og et </w:t></w:r><w:hyperlink r:id="rId20" w:history="1"><w:r><w:rPr><w:rStyle w:val="Hyperlink"/></w:rPr><w:t>link</w:t></w:r></w:hyperlink><w:r><w:t>.</w:t></w:r></w:p>
<w:p><w:pPr><w:tabs><w:tab w:val="left" w:pos="2835"/><w:tab w:val="right" w:leader="dot" w:pos="9071"/></w:tabs><w:spacing w:before="120" w:after="120" w:line="360" w:lineRule="auto"/><w:ind w:left="567" w:firstLine="284"/><w:jc w:val="both"/></w:pPr><w:r><w:t>Fra</w:t></w:r><w:r><w:tab/></w:r><w:r><w:t>Til</w:t></w:r><w:r><w:tab/></w:r><w:r><w:t>Side 3</w:t></w:r><w:r><w:br/></w:r><w:r><w:t>Ny linje i samme afsnit.</w:t></w:r></w:p>
<w:p><w:pPr><w:pStyle w:val="Overskrift2"/></w:pPr><w:r><w:t>Lister</w:t></w:r></w:p>
<w:p><w:pPr><w:pStyle w:val="Listeafsnit"/><w:numPr><w:ilvl w:val="0"/><w:numId w:val="1"/></w:numPr></w:pPr><w:r><w:t>Første punkt</w:t></w:r></w:p>
<w:p><w:pPr><w:pStyle w:val="Listeafsnit"/><w:numPr><w:ilvl w:val="1"/><w:numId w:val="1"/></w:numPr></w:pPr><w:r><w:t>Underpunkt</w:t></w:r></w:p>
<w:p><w:pPr><w:pStyle w:val="Listeafsnit"/><w:numPr><w:ilvl w:val="0"/><w:numId w:val="1"/></w:numPr></w:pPr><w:r><w:t>Andet punkt</w:t></w:r></w:p>
<w:p><w:pPr><w:pStyle w:val="Listeafsnit"/><w:numPr><w:ilvl w:val="0"/><w:numId w:val="2"/></w:numPr></w:pPr><w:r><w:t>Nummer et</w:t></w:r></w:p>
<w:p><w:pPr><w:pStyle w:val="Listeafsnit"/><w:numPr><w:ilvl w:val="1"/><w:numId w:val="2"/></w:numPr></w:pPr><w:r><w:t>Bogstav a</w:t></w:r></w:p>
<w:p><w:pPr><w:pStyle w:val="Listeafsnit"/><w:numPr><w:ilvl w:val="0"/><w:numId w:val="3"/></w:numPr></w:pPr><w:r><w:t>Forfra igen</w:t></w:r></w:p>
<w:p><w:pPr><w:pStyle w:val="Overskrift2"/></w:pPr><w:r><w:t>Tabel og billede</w:t></w:r></w:p>
<w:tbl><w:tblPr><w:tblStyle w:val="Tabelgitter"/><w:tblW w:w="9000" w:type="dxa"/><w:tblLook w:val="04A0"/></w:tblPr><w:tblGrid><w:gridCol w:w="3000"/><w:gridCol w:w="3000"/><w:gridCol w:w="3000"/></w:tblGrid>
<w:tr><w:trPr><w:tblHeader/></w:trPr><w:tc><w:tcPr><w:tcW w:w="6000" w:type="dxa"/><w:gridSpan w:val="2"/><w:shd w:val="clear" w:color="auto" w:fill="D9E2F3"/></w:tcPr><w:p><w:r><w:rPr><w:b/></w:rPr><w:t>Over to kolonner</w:t></w:r></w:p></w:tc><w:tc><w:tcPr><w:tcW w:w="3000" w:type="dxa"/><w:vMerge w:val="restart"/></w:tcPr><w:p><w:r><w:t>Lodret</w:t></w:r></w:p></w:tc></w:tr>
<w:tr><w:tc><w:tcPr><w:tcW w:w="3000" w:type="dxa"/></w:tcPr><w:p><w:r><w:t>A2</w:t></w:r></w:p></w:tc><w:tc><w:tcPr><w:tcW w:w="3000" w:type="dxa"/><w:vAlign w:val="center"/></w:tcPr><w:p><w:pPr><w:jc w:val="right"/></w:pPr><w:r><w:t>B2</w:t></w:r></w:p></w:tc><w:tc><w:tcPr><w:tcW w:w="3000" w:type="dxa"/><w:vMerge/></w:tcPr><w:p/></w:tc></w:tr></w:tbl>
<w:p><w:r><w:t xml:space="preserve">Billede i teksten: </w:t></w:r><w:r><w:drawing><wp:inline distT="0" distB="0" distL="0" distR="0"><wp:extent cx="720000" cy="720000"/><wp:docPr id="1" name="Billede 1" descr="Et lille billede"/><a:graphic><a:graphicData uri="http://schemas.openxmlformats.org/drawingml/2006/picture"><pic:pic><pic:nvPicPr><pic:cNvPr id="0" name="red.png"/><pic:cNvPicPr/></pic:nvPicPr><pic:blipFill><a:blip r:embed="rId21"/><a:stretch><a:fillRect/></a:stretch></pic:blipFill><pic:spPr><a:xfrm><a:off x="0" y="0"/><a:ext cx="720000" cy="720000"/></a:xfrm><a:prstGeom prst="rect"><a:avLst/></a:prstGeom></pic:spPr></pic:pic></a:graphicData></a:graphic></wp:inline></w:drawing></w:r></w:p>
<w:p><w:r><w:br w:type="page"/></w:r><w:r><w:t>Anden side efter sideskift.</w:t></w:r></w:p>
<w:sectPr><w:headerReference w:type="default" r:id="rId30"/><w:footerReference w:type="default" r:id="rId31"/><w:footerReference w:type="first" r:id="rId32"/><w:pgSz w:w="11906" w:h="16838"/><w:pgMar w:top="1701" w:right="1134" w:bottom="1701" w:left="1134" w:header="709" w:footer="709" w:gutter="0"/><w:titlePg/></w:sectPr>
</w:body></w:document>"""
    settings = f"""{DECL}<w:settings {W}><w:zoom w:percent="100"/><w:defaultTabStop w:val="1304"/><w:characterSpacingControl w:val="doNotCompress"/><w:footnotePr><w:footnote w:id="-1"/><w:footnote w:id="0"/></w:footnotePr><w:compat><w:compatSetting w:name="compatibilityMode" w:uri="http://schemas.microsoft.com/office/word" w:val="15"/></w:compat></w:settings>"""
    theme = f"""{DECL}<a:theme {A} name="Kontor"><a:themeElements><a:clrScheme name="Office"><a:dk1><a:sysClr val="windowText" lastClr="000000"/></a:dk1><a:lt1><a:sysClr val="window" lastClr="FFFFFF"/></a:lt1></a:clrScheme></a:themeElements></a:theme>"""
    core = f"""{DECL}<cp:coreProperties xmlns:cp="http://schemas.openxmlformats.org/package/2006/metadata/core-properties" xmlns:dc="http://purl.org/dc/elements/1.1/" xmlns:dcterms="http://purl.org/dc/terms/" xmlns:xsi="http://www.w3.org/2001/XMLSchema-instance"><dc:title>Håndskrevet prøve</dc:title><dc:creator>skriv</dc:creator><dcterms:created xsi:type="dcterms:W3CDTF">2024-05-01T08:00:00Z</dcterms:created></cp:coreProperties>"""
    custom = f"""{DECL}<root xmlns="urn:skriv:test"><keep>this part is carried through</keep></root>"""
    write(
        "handwritten-minimal.docx",
        [
            ("[Content_Types].xml", content_types([
                ("/word/document.xml", WML + "document.main+xml"),
                ("/word/styles.xml", WML + "styles+xml"),
                ("/word/numbering.xml", WML + "numbering+xml"),
                ("/word/footnotes.xml", WML + "footnotes+xml"),
                ("/word/settings.xml", WML + "settings+xml"),
                ("/word/header1.xml", WML + "header+xml"),
                ("/word/footer1.xml", WML + "footer+xml"),
                ("/word/footer2.xml", WML + "footer+xml"),
                ("/word/theme/theme1.xml", "application/vnd.openxmlformats-officedocument.theme+xml"),
                ("/customXml/item1.xml", "application/xml"),
                ("/docProps/core.xml", "application/vnd.openxmlformats-package.core-properties+xml"),
            ])),
            ("_rels/.rels", rels([
                ("rId1", REL + "/officeDocument", "word/document.xml"),
                ("rId2", "http://schemas.openxmlformats.org/package/2006/relationships/metadata/core-properties", "docProps/core.xml"),
            ])),
            ("word/_rels/document.xml.rels", rels([
                ("rId1", REL + "/styles", "styles.xml"),
                ("rId2", REL + "/numbering", "numbering.xml"),
                ("rId3", REL + "/footnotes", "footnotes.xml"),
                ("rId4", REL + "/settings", "settings.xml"),
                ("rId5", REL + "/theme", "theme/theme1.xml"),
                ("rId6", REL + "/customXml", "../customXml/item1.xml"),
                ("rId20", REL + "/hyperlink", "https://skriv.example/", True),
                ("rId21", REL + "/image", "media/red.png"),
                ("rId30", REL + "/header", "header1.xml"),
                ("rId31", REL + "/footer", "footer1.xml"),
                ("rId32", REL + "/footer", "footer2.xml"),
            ])),
            ("word/document.xml", body),
            ("word/styles.xml", styles),
            ("word/numbering.xml", numbering),
            ("word/footnotes.xml", footnotes),
            ("word/settings.xml", settings),
            ("word/header1.xml", header),
            ("word/footer1.xml", footer),
            ("word/footer2.xml", first),
            ("word/theme/theme1.xml", theme),
            ("word/media/red.png", PNG),
            ("customXml/item1.xml", custom),
            ("docProps/core.xml", core),
        ],
    )


def google():
    rpr = '<w:rPr><w:rFonts w:ascii="Arial" w:cs="Arial" w:eastAsia="Arial" w:hAnsi="Arial"/><w:color w:val="000000"/><w:sz w:val="22"/><w:szCs w:val="22"/><w:lang w:val="da"/></w:rPr>'
    nil = "".join(f'<w:{s} w:color="auto" w:space="0" w:sz="0" w:val="nil"/>' for s in ("top", "left", "bottom", "right"))
    ppr = f'<w:pPr><w:pBdr>{nil}</w:pBdr><w:spacing w:after="0" w:before="0" w:line="240" w:lineRule="auto"/><w:ind w:firstLine="0" w:left="0"/><w:rPr/></w:pPr>'

    def para(text, extra_run="", style=None, numpr=None, ppr_extra=""):
        st = f'<w:pStyle w:val="{style}"/>' if style else ""
        num = f'<w:numPr><w:ilvl w:val="{numpr[0]}"/><w:numId w:val="{numpr[1]}"/></w:numPr>' if numpr else ""
        pp = f'<w:pPr>{st}{num}<w:pBdr>{nil}</w:pBdr><w:spacing w:after="0" w:before="0" w:line="240" w:lineRule="auto"/>{ppr_extra}<w:rPr/></w:pPr>'
        r = rpr.replace("<w:color", extra_run + "<w:color") if extra_run else rpr
        return f"<w:p>{pp}<w:r>{r}<w:t xml:space=\"preserve\">{text}</w:t></w:r></w:p>"

    lvls = ""
    for i in range(9):
        lvls += (
            f'<w:lvl w:ilvl="{i}"><w:start w:val="1"/><w:numFmt w:val="{"bullet" if i % 3 else "decimal"}"/>'
            f'<w:lvlText w:val="{"●" if i % 3 == 1 else "○" if i % 3 == 2 else "%" + str(i + 1) + "."}"/><w:lvlJc w:val="left"/>'
            f'<w:pPr><w:ind w:left="{720 * (i + 1)}" w:hanging="360"/></w:pPr><w:rPr><w:u w:val="none"/></w:rPr></w:lvl>'
        )
    numbering = f'{DECL}<w:numbering {W}><w:abstractNum w:abstractNumId="0"><w:nsid w:val="1A2B3C4D"/><w:multiLevelType w:val="hybridMultilevel"/><w:tmpl w:val="0F0F0F0F"/>{lvls}</w:abstractNum><w:num w:numId="1"><w:abstractNumId w:val="0"/></w:num></w:numbering>'
    styles = f"""{DECL}<w:styles {W}><w:docDefaults><w:rPrDefault><w:rPr><w:rFonts w:ascii="Arial" w:cs="Arial" w:eastAsia="Arial" w:hAnsi="Arial"/><w:sz w:val="22"/><w:szCs w:val="22"/><w:lang w:bidi="ar-SA" w:eastAsia="en-US" w:val="da"/></w:rPr></w:rPrDefault><w:pPrDefault><w:pPr><w:spacing w:line="240" w:lineRule="auto"/></w:pPr></w:pPrDefault></w:docDefaults>
<w:style w:type="paragraph" w:default="1" w:styleId="Normal"><w:name w:val="Normal"/><w:qFormat/></w:style>
<w:style w:type="paragraph" w:styleId="Heading1"><w:name w:val="heading 1"/><w:basedOn w:val="Normal"/><w:next w:val="Normal"/><w:pPr><w:keepNext/><w:keepLines/><w:spacing w:after="120" w:before="480"/><w:outlineLvl w:val="0"/></w:pPr><w:rPr><w:sz w:val="40"/><w:szCs w:val="40"/></w:rPr></w:style>
<w:style w:type="paragraph" w:styleId="Heading2"><w:name w:val="heading 2"/><w:basedOn w:val="Normal"/><w:next w:val="Normal"/><w:pPr><w:keepNext/><w:keepLines/><w:spacing w:after="80" w:before="360"/><w:outlineLvl w:val="1"/></w:pPr><w:rPr><w:sz w:val="32"/><w:szCs w:val="32"/></w:rPr></w:style>
<w:style w:type="paragraph" w:styleId="Title"><w:name w:val="Title"/><w:basedOn w:val="Normal"/><w:next w:val="Normal"/><w:pPr><w:keepNext/><w:keepLines/><w:spacing w:after="60"/></w:pPr><w:rPr><w:sz w:val="52"/><w:szCs w:val="52"/></w:rPr></w:style>
<w:style w:type="table" w:default="1" w:styleId="TableNormal"><w:name w:val="Normal Table"/><w:tblPr><w:tblCellMar><w:top w:w="0" w:type="dxa"/><w:left w:w="0" w:type="dxa"/><w:bottom w:w="0" w:type="dxa"/><w:right w:w="0" w:type="dxa"/></w:tblCellMar></w:tblPr></w:style>
<w:style w:type="table" w:customStyle="1" w:styleId="a"><w:basedOn w:val="TableNormal"/><w:tblPr><w:tblStyleRowBandSize w:val="1"/><w:tblStyleColBandSize w:val="1"/><w:tblCellMar><w:left w:w="115" w:type="dxa"/><w:right w:w="115" w:type="dxa"/></w:tblCellMar></w:tblPr></w:style>
</w:styles>"""
    cell_b = "".join(f'<w:{s} w:color="000000" w:space="0" w:sz="8" w:val="single"/>' for s in ("top", "left", "bottom", "right"))

    def cell(w, text):
        return f'<w:tc><w:tcPr><w:tcW w:type="dxa" w:w="{w}"/><w:tcBorders>{cell_b}</w:tcBorders><w:tcMar><w:top w:w="100" w:type="dxa"/><w:left w:w="100" w:type="dxa"/><w:bottom w:w="100" w:type="dxa"/><w:right w:w="100" w:type="dxa"/></w:tcMar><w:vAlign w:val="top"/></w:tcPr>{para(text)}</w:tc>'

    body = f"""{DECL}<w:document {NS}><w:body>
{para("Referat fra bestyrelsesmødet", style="Title")}
{para("Dagsorden", style="Heading1")}
{para("Godkendelse af budget", extra_run="<w:b/>")}
{para("Valg af revisor", extra_run="<w:i/>")}
{para("Punkt på listen", numpr=(0, 1), ppr_extra='<w:ind w:left="720" w:hanging="360"/><w:contextualSpacing w:val="0"/>')}
{para("Underpunkt", numpr=(1, 1), ppr_extra='<w:ind w:left="1440" w:hanging="360"/>')}
{para("Under-underpunkt", numpr=(2, 1), ppr_extra='<w:ind w:left="2160" w:hanging="360"/>')}
<w:tbl><w:tblPr><w:tblStyle w:val="a"/><w:tblW w:type="dxa" w:w="9029"/><w:tblInd w:type="dxa" w:w="0"/><w:tblBorders><w:top w:color="000000" w:space="0" w:sz="8" w:val="single"/><w:left w:color="000000" w:space="0" w:sz="8" w:val="single"/><w:bottom w:color="000000" w:space="0" w:sz="8" w:val="single"/><w:right w:color="000000" w:space="0" w:sz="8" w:val="single"/><w:insideH w:color="000000" w:space="0" w:sz="8" w:val="single"/><w:insideV w:color="000000" w:space="0" w:sz="8" w:val="single"/></w:tblBorders><w:tblLayout w:type="fixed"/></w:tblPr><w:tblGrid><w:gridCol w:w="4514"/><w:gridCol w:w="4515"/></w:tblGrid>
<w:tr><w:trPr><w:cantSplit w:val="0"/></w:trPr>{cell(4514, "Navn")}{cell(4515, "Rolle")}</w:tr><w:tr><w:trPr><w:cantSplit w:val="0"/></w:trPr>{cell(4514, "Maja")}{cell(4515, "Formand")}</w:tr></w:tbl>
{para("")}
<w:p>{ppr}<w:r>{rpr}<w:t>Slut.</w:t></w:r></w:p>
<w:sectPr><w:pgSz w:h="16838" w:w="11906"/><w:pgMar w:bottom="1440" w:top="1440" w:left="1440" w:right="1440" w:header="720" w:footer="720"/></w:sectPr>
</w:body></w:document>"""
    write(
        "google-docs-style.docx",
        [
            ("[Content_Types].xml", content_types([
                ("/word/document.xml", WML + "document.main+xml"),
                ("/word/styles.xml", WML + "styles+xml"),
                ("/word/numbering.xml", WML + "numbering+xml"),
            ])),
            ("_rels/.rels", rels([("rId1", REL + "/officeDocument", "word/document.xml")])),
            ("word/_rels/document.xml.rels", rels([
                ("rId1", REL + "/styles", "styles.xml"),
                ("rId2", REL + "/numbering", "numbering.xml"),
            ])),
            ("word/document.xml", body),
            ("word/styles.xml", styles),
            ("word/numbering.xml", numbering),
        ],
    )


if __name__ == "__main__":
    out = Path(sys.argv[1] if len(sys.argv) > 1 else ".")
    out.mkdir(parents=True, exist_ok=True)
    import os

    os.chdir(out)
    minimal()
    google()
