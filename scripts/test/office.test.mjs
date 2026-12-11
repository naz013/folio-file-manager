import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";
import vm from "node:vm";
import zlib from "node:zlib";

const dir = new URL("../../src-tauri/resources/plugins/office-viewer/", import.meta.url);
const ctx = vm.createContext({ TextDecoder });
vm.runInContext(readFileSync(new URL("office.js", dir), "utf8"), ctx);
const { Office } = ctx;
const plain = (v) => JSON.parse(JSON.stringify(v));

// ---- A tiny ZIP writer ----

function crc32(buf) {
  let c = ~0;
  for (const b of buf) {
    c ^= b;
    for (let k = 0; k < 8; k++) c = (c >>> 1) ^ (0xedb88320 & -(c & 1));
  }
  return ~c >>> 0;
}
function zip(files, { deflate = true } = {}) {
  const parts = [];
  const central = [];
  let offset = 0;
  for (const [name, content] of Object.entries(files)) {
    const data = Buffer.from(content);
    const packed = deflate ? zlib.deflateRawSync(data) : data;
    const nm = Buffer.from(name);
    const head = Buffer.alloc(30);
    head.writeUInt32LE(0x04034b50, 0);
    head.writeUInt16LE(deflate ? 8 : 0, 8);
    head.writeUInt32LE(crc32(data), 14);
    head.writeUInt32LE(packed.length, 18);
    head.writeUInt32LE(data.length, 22);
    head.writeUInt16LE(nm.length, 26);
    parts.push(head, nm, packed);
    const cd = Buffer.alloc(46);
    cd.writeUInt32LE(0x02014b50, 0);
    cd.writeUInt16LE(deflate ? 8 : 0, 10);
    cd.writeUInt32LE(crc32(data), 16);
    cd.writeUInt32LE(packed.length, 20);
    cd.writeUInt32LE(data.length, 24);
    cd.writeUInt16LE(nm.length, 28);
    cd.writeUInt32LE(offset, 42);
    central.push(cd, nm);
    offset += 30 + nm.length + packed.length;
  }
  const cdBytes = Buffer.concat(central);
  const end = Buffer.alloc(22);
  end.writeUInt32LE(0x06054b50, 0);
  end.writeUInt16LE(Object.keys(files).length, 10);
  end.writeUInt16LE(Object.keys(files).length, 8);
  end.writeUInt32LE(cdBytes.length, 12);
  end.writeUInt32LE(offset, 16);
  return new Uint8Array(Buffer.concat([...parts, cdBytes, end]));
}
const inflate = async (bytes, max) => {
  try {
    return new Uint8Array(zlib.inflateRawSync(bytes, { maxOutputLength: max }));
  } catch {
    throw new Error("A part of the document is too large to preview.");
  }
};
const open = (files, ext, opts) => Office.open(zip(files, opts), ext, inflate);

// ---- XML ----

test("parseXml reads elements, attributes, entities and CDATA", () => {
  const root = Office.parseXml(
    `<?xml version="1.0"?><!-- c --><a:r x:id="1" q='&lt;'>t&amp;&#65;&#x42;<![CDATA[<raw>]]><b/></a:r>`,
  );
  const r = root.kids[0];
  assert.equal(r.name, "r");
  assert.equal(r.attrs["x:id"], "1");
  assert.equal(r.attrs.q, "<");
  assert.equal(r.kids[0], "t&AB");
  assert.equal(r.kids[1], "<raw>");
  assert.equal(r.kids[2].name, "b");
});

test("parseXml never expands declared entities", () => {
  const root = Office.parseXml(
    `<!DOCTYPE x [<!ENTITY a "aaaa"><!ENTITY b "&a;&a;">]><x>&b; &unknown;</x>`,
  );
  assert.equal(root.kids[0].kids[0], "&b; &unknown;");
});

test("parseXml rejects damaged and absurdly deep XML", () => {
  assert.throws(() => Office.parseXml("<a><!-- no end"));
  assert.throws(() => Office.parseXml("<a ".padEnd(10, "x")));
  assert.throws(() => Office.parseXml("<a>".repeat(1000)), /nested/);
});

// ---- ZIP ----

test("readZip lists stored and deflated parts, and refuses non-ZIP data", () => {
  assert.deepEqual(
    [...Office.readZip(zip({ "a.txt": "hi", "d/b.txt": "yo" })).keys()],
    ["a.txt", "d/b.txt"],
  );
  assert.throws(() => Office.readZip(new Uint8Array(100)), /ZIP/);
  assert.throws(() => Office.readZip(new Uint8Array(3)), /ZIP/);
});

test("a part that unpacks past the cap is refused (zip bomb)", async () => {
  const bomb = `<w:document><w:body>${"<w:p/>".repeat(10)}</w:body></w:document>${" ".repeat(30 * 1024 * 1024)}`;
  await assert.rejects(open({ "word/document.xml": bomb }, "docx"), /too large/);
});

test("encrypted parts are refused", async () => {
  const bytes = zip({ "word/document.xml": "<w:document/>" });
  // Set the encrypted flag in the central directory entry.
  const dv = new DataView(bytes.buffer, bytes.byteOffset);
  for (let i = 0; i < bytes.length - 4; i++) {
    if (dv.getUint32(i, true) === 0x02014b50) dv.setUint16(i + 8, 1, true);
  }
  await assert.rejects(Office.open(bytes, "docx", inflate), /Encrypted/);
});

// ---- .docx ----

const W = `xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"`;
const docx = {
  "word/styles.xml": `<w:styles ${W}><w:style w:styleId="H1"><w:name w:val="heading 1"/></w:style><w:style w:styleId="Title"><w:name w:val="Title"/></w:style></w:styles>`,
  "word/numbering.xml": `<w:numbering ${W}>
    <w:abstractNum w:abstractNumId="0"><w:lvl w:ilvl="0"><w:numFmt w:val="bullet"/></w:lvl></w:abstractNum>
    <w:abstractNum w:abstractNumId="1"><w:lvl w:ilvl="0"><w:numFmt w:val="decimal"/></w:lvl></w:abstractNum>
    <w:num w:numId="1"><w:abstractNumId w:val="0"/></w:num>
    <w:num w:numId="2"><w:abstractNumId w:val="1"/></w:num></w:numbering>`,
  "word/document.xml": `<w:document ${W}><w:body>
    <w:p><w:pPr><w:pStyle w:val="H1"/></w:pPr><w:r><w:t>Intro</w:t></w:r></w:p>
    <w:p><w:r><w:t xml:space="preserve">Hello </w:t></w:r><w:r><w:t>&lt;b&gt;world&lt;/b&gt;</w:t></w:r><w:r><w:br/><w:t>next</w:t></w:r></w:p>
    <w:p/>
    <w:p><w:pPr><w:numPr><w:ilvl w:val="0"/><w:numId w:val="1"/></w:numPr></w:pPr><w:r><w:t>bullet</w:t></w:r></w:p>
    <w:p><w:pPr><w:numPr><w:ilvl w:val="1"/><w:numId w:val="2"/></w:numPr></w:pPr><w:r><w:t>one</w:t></w:r></w:p>
    <w:p><w:pPr><w:outlineLvl w:val="1"/></w:pPr><w:r><w:t>Outlined</w:t></w:r></w:p>
    <w:p><w:del><w:r><w:delText>gone</w:delText></w:r></w:del><w:r><w:t>kept</w:t></w:r></w:p>
    <w:tbl><w:tr><w:tc><w:p><w:r><w:t>A1</w:t></w:r></w:p></w:tc><w:tc><w:p><w:r><w:t>B1</w:t></w:r></w:p><w:p><w:r><w:t>B1b</w:t></w:r></w:p></w:tc></w:tr></w:tbl>
  </w:body></w:document>`,
};

test("docx: headings, paragraphs, lists and tables", async () => {
  const d = await open(docx, "docx");
  assert.equal(d.kind, "doc");
  assert.deepEqual(plain(d.blocks), [
    { type: "heading", level: 1, text: "Intro" },
    { type: "p", text: "Hello <b>world</b>\nnext" },
    { type: "item", ordered: false, level: 0, text: "bullet" },
    { type: "item", ordered: true, level: 1, text: "one" },
    { type: "heading", level: 2, text: "Outlined" },
    { type: "p", text: "kept" },
    { type: "table", rows: [["A1", "B1\nB1b"]] },
  ]);
});

test("docx without a body is refused, and stored parts work too", async () => {
  await assert.rejects(open({ "word/document.xml": "<x/>" }, "docx"), /Word/);
  const d = await open(docx, "docx", { deflate: false });
  assert.equal(d.blocks.length, 7);
});

test("docx: long documents are cut and say so", async () => {
  const body = "<w:p><w:r><w:t>x</w:t></w:r></w:p>".repeat(20050);
  const d = await open(
    { "word/document.xml": `<w:document ${W}><w:body>${body}</w:body></w:document>` },
    "docx",
  );
  assert.equal(d.blocks.length, 20000);
  assert.equal(d.truncated, true);
});

// ---- .xlsx ----

const S = `xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships"`;
const xlsx = {
  "xl/workbook.xml": `<workbook ${S}><workbookPr/><sheets><sheet name="Data" sheetId="1" r:id="rId1"/><sheet name="Two" sheetId="2" r:id="rId2"/></sheets></workbook>`,
  "xl/_rels/workbook.xml.rels": `<Relationships><Relationship Id="rId1" Target="worksheets/sheet1.xml"/><Relationship Id="rId2" Target="/xl/worksheets/sheet2.xml"/></Relationships>`,
  "xl/sharedStrings.xml": `<sst ${S}><si><t>Name</t></si><si><r><t>Rich</t></r><r><t> text</t></r><rPh><t>ignored</t></rPh></si></sst>`,
  "xl/styles.xml": `<styleSheet ${S}><numFmts><numFmt numFmtId="164" formatCode="yyyy\\-mm\\-dd hh:mm"/><numFmt numFmtId="165" formatCode="0.00&quot;d&quot;"/></numFmts><cellXfs><xf numFmtId="0"/><xf numFmtId="14"/><xf numFmtId="164"/><xf numFmtId="165"/></cellXfs></styleSheet>`,
  "xl/worksheets/sheet1.xml": `<worksheet ${S}><sheetData>
    <row r="1"><c r="A1" t="s"><v>0</v></c><c r="C1" t="s"><v>1</v></c></row>
    <row r="3"><c r="A3"><v>0.30000000000000004</v></c><c r="B3" s="1"><v>45000</v></c><c r="C3" s="2"><v>45000.5</v></c><c r="D3" t="b"><v>1</v></c><c r="E3" t="inlineStr"><is><t>inl</t></is></c><c r="F3" s="3"><v>5</v></c><c r="G3" t="e"><v>#DIV/0!</v></c></row>
  </sheetData></worksheet>`,
  "xl/worksheets/sheet2.xml": `<worksheet ${S}><sheetData><row><c><v>1</v></c><c><v>2</v></c></row></sheetData></worksheet>`,
};

test("xlsx: sheets, shared strings, dates, numbers and sparse cells", async () => {
  const d = await open(xlsx, "xlsx");
  assert.equal(d.kind, "sheets");
  assert.deepEqual(plain(d.names), ["Data", "Two"]);
  const a = await d.sheet(0);
  assert.equal(a.width, 7);
  assert.deepEqual(plain(a.rows), [
    ["Name", "", "Rich text", "", "", "", ""],
    ["", "", "", "", "", "", ""],
    ["0.3", "2023-03-15", "2023-03-15 12:00:00", "TRUE", "inl", "5", "#DIV/0!"],
  ]);
  const b = await d.sheet(1);
  assert.deepEqual(plain(b.rows), [["1", "2"]]);
  assert.deepEqual(plain((await d.sheet(5)).rows), []);
});

test("xlsx: rows past the limit are cut", async () => {
  const rows = Array.from(
    { length: 20010 },
    (_, i) => `<row r="${i + 1}"><c r="A${i + 1}"><v>${i}</v></c></row>`,
  );
  const d = await open(
    {
      ...xlsx,
      "xl/worksheets/sheet1.xml": `<worksheet ${S}><sheetData>${rows.join("")}</sheetData></worksheet>`,
    },
    "xlsx",
  );
  const s = await d.sheet(0);
  assert.equal(s.rows.length, 20000);
  assert.equal(s.truncated, true);
});

test("serialToText", () => {
  assert.equal(Office.serialToText(45000, false), "2023-03-15");
  assert.equal(Office.serialToText(0.75, false), "18:00:00");
  assert.equal(Office.serialToText(-1, false), null);
});

// ---- .pptx ----

const A = `xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" xmlns:p="http://schemas.openxmlformats.org/presentationml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships"`;
const pptx = {
  "ppt/presentation.xml": `<p:presentation ${A}><p:sldIdLst><p:sldId id="257" r:id="rId2"/><p:sldId id="256" r:id="rId1"/></p:sldIdLst></p:presentation>`,
  "ppt/_rels/presentation.xml.rels": `<Relationships><Relationship Id="rId1" Target="slides/slide1.xml"/><Relationship Id="rId2" Target="slides/slide2.xml"/></Relationships>`,
  "ppt/slides/slide1.xml": `<p:sld ${A}><p:cSld><p:spTree>
    <p:sp><p:nvSpPr><p:nvPr><p:ph type="title"/></p:nvPr></p:nvSpPr><p:txBody><a:p><a:r><a:t>Second</a:t></a:r></a:p></p:txBody></p:sp>
    <p:sp><p:txBody><a:p><a:r><a:t>point </a:t></a:r><a:fld><a:t>7</a:t></a:fld></a:p><a:p><a:pPr lvl="1"/><a:r><a:t>sub</a:t></a:r></a:p></p:txBody></p:sp>
  </p:spTree></p:cSld></p:sld>`,
  "ppt/slides/slide2.xml": `<p:sld ${A}><p:cSld><p:spTree><p:grpSp><p:graphicFrame><a:graphic><a:graphicData><a:tbl><a:tr><a:tc><p:txBody><a:p><a:r><a:t>c1</a:t></a:r></a:p></p:txBody></a:tc></a:tr></a:tbl></a:graphicData></a:graphic></p:graphicFrame></p:grpSp></p:spTree></p:cSld></p:sld>`,
};

test("pptx: slides in presentation order with titles, levels and tables", async () => {
  const d = await open(pptx, "pptx");
  assert.equal(d.kind, "slides");
  assert.deepEqual(plain(d.slides), [
    { title: "", blocks: [{ type: "table", rows: [["c1"]] }] },
    {
      title: "Second",
      blocks: [
        { type: "p", level: 0, text: "point 7" },
        { type: "p", level: 1, text: "sub" },
      ],
    },
  ]);
});

// ---- .odt and .ods ----

const O = `xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0" xmlns:text="urn:oasis:names:tc:opendocument:xmlns:text:1.0" xmlns:table="urn:oasis:names:tc:opendocument:xmlns:table:1.0" xmlns:style="urn:oasis:names:tc:opendocument:xmlns:style:1.0"`;
test("odt: headings, spans, lists and tables", async () => {
  const content = `<office:document-content ${O}>
    <office:automatic-styles><text:list-style style:name="N"><text:list-level-style-number/></text:list-style><text:list-style style:name="B"><text:list-level-style-bullet/></text:list-style></office:automatic-styles>
    <office:body><office:text>
      <text:h text:outline-level="2">Head</text:h>
      <text:p>a <text:span>b</text:span><text:s text:c="2"/>c<text:tab/>d<text:line-break/>e</text:p>
      <text:list text:style-name="N"><text:list-item><text:p>one</text:p><text:list><text:list-item><text:p>nested</text:p></text:list-item></text:list></text:list-item></text:list>
      <text:list text:style-name="B"><text:list-item><text:p>dot</text:p></text:list-item></text:list>
      <table:table><table:table-row><table:table-cell><text:p>x</text:p></table:table-cell><table:table-cell table:number-columns-repeated="2"><text:p>y</text:p></table:table-cell></table:table-row></table:table>
    </office:text></office:body></office:document-content>`;
  const d = await open({ "content.xml": content }, "odt");
  assert.deepEqual(plain(d.blocks), [
    { type: "heading", level: 2, text: "Head" },
    { type: "p", text: "a b  c\td\ne" },
    { type: "item", ordered: true, level: 0, text: "one" },
    { type: "item", ordered: true, level: 1, text: "nested" },
    { type: "item", ordered: false, level: 0, text: "dot" },
    { type: "table", rows: [["x", "y", "y"]] },
  ]);
});

test("ods: values, repeats and trailing empty rows", async () => {
  const content = `<office:document-content ${O} xmlns:calcext="x"><office:body><office:spreadsheet>
    <table:table table:name="S1">
      <table:table-row><table:table-cell office:value-type="string"><text:p>Name</text:p></table:table-cell><table:table-cell office:value-type="float" office:value="3.5"><text:p>3.5</text:p></table:table-cell><table:table-cell office:value-type="date" office:date-value="2024-01-02"/></table:table-row>
      <table:table-row table:number-rows-repeated="2"><table:table-cell table:number-columns-repeated="3" office:value-type="boolean" office:boolean-value="true"/></table:table-row>
      <table:table-row table:number-rows-repeated="1048000"><table:table-cell table:number-columns-repeated="1024"/></table:table-row>
    </table:table>
    <table:table table:name="S2"/></office:spreadsheet></office:body></office:document-content>`;
  const d = await open({ "content.xml": content }, "ods");
  assert.deepEqual(plain(d.names), ["S1", "S2"]);
  const s = await d.sheet(0);
  assert.deepEqual(plain(s.rows), [
    ["Name", "3.5", "2024-01-02"],
    ["TRUE", "TRUE", "TRUE"],
    ["TRUE", "TRUE", "TRUE"],
  ]);
  assert.equal(s.truncated, false);
  assert.deepEqual(plain((await d.sheet(1)).rows), []);
});

test("unknown extensions and the wrong kind of file are refused", async () => {
  await assert.rejects(open({ a: "b" }, "pdf"), /not supported/);
  await assert.rejects(open({ a: "b" }, "ods"), /OpenDocument/);
});

test("compareCells puts numbers first and sorts text naturally", () => {
  const sorted = ["b", "10", "", "2", "a10", "a2"].sort(Office.compareCells);
  assert.deepEqual(sorted, ["2", "10", "", "a2", "a10", "b"]);
});

test("odd list levels do not break a document", async () => {
  const body = `<w:p><w:pPr><w:numPr><w:ilvl w:val="-1"/><w:numId w:val="1"/></w:numPr></w:pPr><w:r><w:t>a</w:t></w:r></w:p><w:p><w:pPr><w:outlineLvl w:val="1.5"/></w:pPr><w:r><w:t>b</w:t></w:r></w:p>`;
  const d = await open(
    { ...docx, "word/document.xml": `<w:document ${W}><w:body>${body}</w:body></w:document>` },
    "docx",
  );
  assert.deepEqual(plain(d.blocks.map((b) => b.level)), [0, 2]);
});

test("ods: times and percentages are formatted, and the spreadsheet is cached", async () => {
  const content = `<office:document-content ${O}><office:body><office:spreadsheet><table:table table:name="S"><table:table-row><table:table-cell office:value-type="time" office:time-value="PT01H30M05S"/><table:table-cell office:value-type="percentage" office:value="0.5"/></table:table-row></table:table></office:spreadsheet></office:body></office:document-content>`;
  const d = await open({ "content.xml": content }, "ods");
  assert.deepEqual(plain((await d.sheet(0)).rows), [["01:30:05", "50%"]]);
});

test("xlsx: reading a sheet again does not use the unpacking budget again", async () => {
  const d = await open(xlsx, "xlsx");
  const first = await d.sheet(0);
  for (let i = 0; i < 50; i++) assert.equal(await d.sheet(0), first);
});

test("pptx: footer placeholders are left out", async () => {
  const files = {
    ...pptx,
    "ppt/slides/slide1.xml": `<p:sld ${A}><p:cSld><p:spTree><p:sp><p:nvSpPr><p:nvPr><p:ph type="ftr"/></p:nvPr></p:nvSpPr><p:txBody><a:p><a:r><a:t>footer</a:t></a:r></a:p></p:txBody></p:sp><p:sp><p:txBody><a:p><a:r><a:t>body</a:t></a:r></a:p></p:txBody></p:sp></p:spTree></p:cSld></p:sld>`,
  };
  const d = await open(files, "pptx");
  assert.deepEqual(plain(d.slides[1].blocks), [{ type: "p", level: 0, text: "body" }]);
});

test("docx: AlternateContent text is read once", async () => {
  const body = `<w:p><mc:AlternateContent xmlns:mc="m"><mc:Choice><w:r><w:t>box</w:t></w:r></mc:Choice><mc:Fallback><w:r><w:t>box</w:t></w:r></mc:Fallback></mc:AlternateContent></w:p>`;
  const d = await open(
    { "word/document.xml": `<w:document ${W}><w:body>${body}</w:body></w:document>` },
    "docx",
  );
  assert.equal(d.blocks[0].text, "box");
});
