import test from 'node:test'
import assert from 'node:assert/strict'
import { readFile } from 'node:fs/promises'
import { Text } from '@codemirror/state'
import { parseCsv, prepareCsv, csvBoundaries, csvDelimiter } from '../lib/csv.js'
import { decodeText, encodeDoc, encodeString, textFormat } from '../lib/text.js'
import { PageIndex } from '../lib/page-index.js'
import { TextSearch } from '../lib/engine/quireloft_text.js'
import init, { OfficeFile, encode_legacy } from '../lib/engine/quireloft_office.js'
import { unzipSync, zipSync, strFromU8, strToU8 } from 'fflate'

const sample = name => readFile(new URL(`../验收样本/${name}`, import.meta.url))
const engine = init({ module_or_path: await readFile(new URL('../lib/engine/quireloft_office_bg.wasm', import.meta.url)) })
await prepareCsv({ module_or_path: await readFile(new URL('../lib/engine/quireloft_text_bg.wasm', import.meta.url)) })

test('长行分块不切开 UTF-16 代理对、GB18030 四字节字符和 CRLF', async () => {
  await engine
  const original = '中🙂'.repeat(70000) + '\r\n最后\n'
  for (const encoding of ['utf-16le','utf-16be','gb18030']) {
    const bytes = encodeString(original, encoding, true, encode_legacy)
    const index = new PageIndex(false, encoding), pages = []
    for (let i = 0; i < bytes.length; i += 8191) pages.push(...index.push(bytes.subarray(i,i+8191)))
    pages.push(index.finish())
    assert.ok(pages.length > 2 && index.mixed)
    assert.equal(pages.map(p => decodeText(bytes.subarray(p.start,p.end),p.start===0,encoding)).join(''), original)
  }
})

test('RTF 中文及代理对，ODT 表格、OFD 文本和 XPS 字形', async () => {
  await engine
  const pack = parts => zipSync(Object.fromEntries(Object.entries(parts).map(([name,xml])=>[name,strToU8(xml)])))
  const fixtures = [
    ['rtf',strToU8(String.raw`{\rtf1\ansi{\fonttbl{\f0 bogus;}}\u20013?\u-10179?\u-8638?\par End}`),'中🙂'],
    ['odt',pack({'content.xml':'<document><body><text><h>标题</h><table><table-row><table-cell><p>表格</p></table-cell></table-row></table></text></body></document>'}),'表格'],
    ['ofd',pack({'OFD.xml':'<OFD><DocBody><DocRoot>Doc/Document.xml</DocRoot></DocBody></OFD>','Doc/Document.xml':'<Document><Pages><Page ID="1" BaseLoc="P.xml"/></Pages></Document>','Doc/P.xml':'<Page><TextObject><TextCode>发票金额</TextCode></TextObject></Page>'}),'发票金额'],
    ['xps',pack({'s.fdseq':'<FixedDocumentSequence><DocumentReference Source="Docs/doc.fdoc"/></FixedDocumentSequence>','Docs/doc.fdoc':'<FixedDocument><PageContent Source="1.fpage"/></FixedDocument>','Docs/1.fpage':'<FixedPage><Glyphs UnicodeString="打印页"/></FixedPage>'}),'打印页'],
  ]
  for(const [ext,bytes,wanted] of fixtures) {
    const doc=new OfficeFile(bytes,ext)
    try { assert.ok(doc.blocks(0,100).includes(wanted), ext); if(ext!=='rtf')assert.throws(()=>doc.export('{}'),/只读/) }
    finally {doc.free()}
  }
})

test('局部文字样式只拆选区，段落、前后文字和未改的包部件保留', async()=>{
  await engine
  const bytes=await sample('图文笔记.docx'),doc=new OfficeFile(bytes,'docx')
  try {
    const p=JSON.parse(doc.blocks(0,100)).find(p=>p.spans?.some(s=>s.text==='春天的记录'))
    const id=p.spans[0].id
    const out=doc.export(JSON.stringify({word:{[id]:'春🙂的记录'},paragraphs:{[p.pid]:'center'},
      wordFormats:{[id]:[{from:1,to:3,style:{bold:false,italic:true,color:'7262AA',size:15.5,font:'等线'}}]}}))
    const reopened=new OfficeFile(out,'docx')
    try {
      const block=JSON.parse(reopened.blocks(0,100)).find(p=>p.spans?.some(s=>s.text==='🙂'))
      assert.equal(block.style.align,'center')
      assert.equal(block.spans[0].text,'春');assert.equal(block.spans[0].style.bold,true)
      assert.equal(block.spans[1].style.bold,false);assert.equal(block.spans[1].style.size,15.5)
      assert.equal(block.spans[1].style.color,'7262AA');assert.equal(block.spans[2].text,'的记录')
    }finally{reopened.free()}
    const before=unzipSync(bytes),after=unzipSync(out)
    for(const key of Object.keys(before))if(key!=='word/document.xml')assert.deepEqual(after[key],before[key])
  }finally{doc.free()}
})

test('单独改 Excel 样式保留公式及合并，空白单元格和百分比可保存重开',async()=>{
  await engine
  for(const [name,ext] of [['物资清单.xlsx','xlsx'],['旧版清单.xls','xls']]){
    const doc=new OfficeFile(await sample(name),ext)
    try{
      const key=ext==='xlsx'?'B5':'B2',before=JSON.parse(doc.viewport(0,1,1,6,3,'{}')).cells[key]
      const changes={cellFormats:{0:{[key]:{number:9,align:'center',bold:true,fill:'F3DEAA'},G40:{font:'宋体',size:14,underline:true}}}}
      const out=doc.export(JSON.stringify(changes)),after=new OfficeFile(out,'xlsx')
      try{
        const cell=JSON.parse(after.viewport(0,1,1,6,3,'{}')).cells[key]
        assert.equal(cell.input,before.input);assert.equal(cell.formula,before.formula)
        assert.equal(cell.numberId,9);assert.equal(cell.bold,true);assert.equal(cell.fill,'#F3DEAA')
        const blank=JSON.parse(after.viewport(0,40,7,1,1,'{}')).cells.G40
        assert.equal(blank.input,'');assert.equal(blank.size,14);assert.equal(blank.underline,true)
      }finally{after.free()}
    }finally{doc.free()}
  }
})

test('CSV 改一个字段，保留 BOM、CRLF、其他字段的原始引号及行尾', async () => {
  const original = await sample('带引号的表格.csv')
  const text = decodeText(original), format = textFormat(original, text)
  const doc = Text.of(text.split('\r\n')), data = parseCsv(doc.toString())
  assert.equal(data.value(1, 0), '00123')
  assert.equal(data.value(1, 1), '茶,花')
  assert.equal(data.value(1, 2), '含有"引号"')
  assert.equal(data.value(2, 2), '第一行\n第二行')
  assert.equal(data.value(2, 3), '')
  const { from, to, insert } = data.change(1, 2, '换为 "花"\n次行')
  const bytes = encodeDoc(doc.replace(from, to, Text.of(insert.split('\n'))), format)
  assert.deepEqual(Buffer.from(bytes), Buffer.from(original.toString().replace('"含有""引号"""', '"换为 ""花""\r\n次行"')))
  assert.throws(() => parseCsv('"错误'), /闭合/)
  assert.throws(() => decodeText(Uint8Array.of(0xc0, 0xaf)), /UTF-8/)
  assert.throws(() => decodeText(Uint8Array.of(0)), /空字符/)
})

test('Rust CSV 表格保留 UTF-16 编辑位置、稀疏行和转义后搜索位置', () => {
  assert.equal(csvDelimiter('"含,逗号";B'), ';')
  assert.deepEqual(csvBoundaries('续行"\n"跨页\n', true), { records: 1, quoted: true, endsRecord: false })
  const source = '🙂;"第一\n🙂""！";\r\n短\r\n'
  const data = parseCsv(source, ';')
  assert.equal(data.rowCount, 2)
  assert.equal(data.columns, 3)
  assert.equal(data.rowSize(1), 1)
  assert.equal(data.value(0, 1), '第一\n🙂"！')
  assert.equal(data.value(0, 2), '')
  assert.deepEqual(data.change(0, 1, '正常'), { from: 3, to: source.indexOf(';\r\n'), insert: '"正常"' })
  assert.deepEqual(data.change(1, 2, ';🙂'), { from: source.length - 2, to: source.length - 2, insert: ';;";🙂"' })
  assert.equal(data.change(1, 2, ''), null)
  assert.deepEqual(data.find('🙂"').map(hit => [hit.row, hit.col, [...hit.offsets]]), [[0, 1, [3]]])
  assert.deepEqual(data.find('！').map(hit => [hit.row, hit.col, [...hit.offsets]]), [[0, 1, [6]]])

  const raw = parseCsv('a\ud800\tb', '\t')
  assert.equal(raw.value(0, 0), 'a\ud800')
  assert.deepEqual(raw.change(0, 1, 'b\ud800\t'), { from: 3, to: 4, insert: '"b\ud800\t"' })
  assert.deepEqual(raw.find('\ud800').map(hit => hit.offsets), [[1]])
  assert.throws(() => parseCsv('a,b\n"a"x,;'), /第 2 行第 1 列含有未转义/)
})

test('索引可跨读取边界，分块保持 UTF-8、CRLF 和原始行号', () => {
  const text = '行首\r\n' + '长🙂'.repeat(90000) + '\r\n' + ('a\r\nb\rc\n').repeat(24000) + '结束'
  const raw = Buffer.from(text), index = new PageIndex(), pages = []
  for (let i=0; i<raw.length; i+=16385) pages.push(...index.push(raw.subarray(i, i+16385)))
  pages.push(index.finish())
  let line = 1
  for (const p of pages) {
    assert.equal(p.firstLine, line)
    const s = decodeText(raw.subarray(p.start,p.end),p.start===0)
    line += s.match(/\r\n|\r|\n/g)?.length ?? 0
    assert.ok(p.end-p.start <= 128*1024+4)
  }
  assert.equal(index.ending, '\r\n')
  assert.equal(line, text.split(/\r\n|\r|\n/).length)
  assert.ok(pages.some(p=>p.continued))
})

test('Rust 全文搜索跨空页和 UTF-16 边界，且不重叠计数', () => {
  const query = new Uint16Array([0xd83d, 0xde42, 97, 97])
  const search = new TextSearch(query)
  try {
    assert.deepEqual([...search.push('中🙂a', 4)], [])
    assert.deepEqual([...search.push('', 0)], [])
    assert.deepEqual([...search.push('a🙂aaa', 6)], [0, 1, 2, 1])
  } finally { search.free() }
  const unit = new TextSearch(new Uint16Array([0xd83d]))
  try {
    assert.deepEqual([...unit.push('🙂', 2)], [0, 0])
    assert.deepEqual([...unit.push_units(new Uint16Array([97, 0xd83d]))], [1, 1])
  } finally { unit.free() }
  const lines = new TextSearch(new Uint16Array([10, 65]))
  try {
    assert.deepEqual([...lines.push_utf8(Buffer.from('\uFEFF🙂\r\n'), true)], [])
    assert.equal(lines.page_length, 3)
    assert.deepEqual([...lines.push_utf8(Buffer.from('A\rA'), false)], [0, 2, 1, 1])
    assert.equal(lines.page_length, 3)
  } finally { lines.free() }
})

test('Rust Word 引擎保留未改字节，修改后的正文、图像与表格可重开', async () => {
  await engine
  for (const [name, ext] of [['图文笔记.docx','docx'],['旧版笔记.doc','doc']]) {
    const bytes=await sample(name), book=new OfficeFile(bytes,ext)
    try {
      if (ext==='docx') assert.deepEqual(Buffer.from(book.export('{}')),bytes)
      const blocks=JSON.parse(book.blocks(0,100))
      const span=blocks.flatMap(b=>b.spans??[]).find(s=>s.text?.includes('春天'))
      const value='修改 & <保留>\n新行\t后续'
      const out=book.export(JSON.stringify({word:{[span.id]:value}}))
      const reopened=new OfficeFile(out,'docx')
      try {
        const content=JSON.parse(reopened.blocks(0,100))
        assert.ok(JSON.stringify(content).includes('修改 & <保留>'))
        if (ext==='docx') {
          assert.ok(content.some(b=>b.type==='table'))
          const img=content.flatMap(b=>b.spans??[]).find(s=>s.type==='image')
          assert.deepEqual(reopened.image(img.id).slice(0,4),Uint8Array.of(137,80,78,71))
        }
      } finally {reopened.free()}
    } finally {book.free()}
  }
})

test('Rust Excel 引擎往返多表、合并、新行列、跨表公式和 XLS 导入', async () => {
  await engine
  for (const [name,ext,number] of [['物资清单.xlsx','xlsx','B3'],['旧版清单.xls','xls','B2']]) {
    const bytes=await sample(name), book=new OfficeFile(bytes,ext)
    try {
      if (ext==='xlsx') assert.deepEqual(Buffer.from(book.export('{}')),bytes)
      const changes={sheets:{0:{[number]:'7',Z80:'00123'},1:{C2:"=SUM('明细'!B3:B4)+1"}}}
      const reopened=new OfficeFile(book.export(JSON.stringify(changes)),'xlsx')
      try {
        const grid=(i,r=1,c=1)=>JSON.parse(reopened.viewport(i,r,c,8,6,'{}'))
        assert.equal(grid(1).cells.B1.display,'20')
        assert.ok(grid(1).cells.B1.input.startsWith('='))
        assert.equal(grid(0,80,26).cells.Z80.display,'00123')
        assert.deepEqual(grid(0).merges[0],[[1,1],[1,3]])
        assert.equal(grid(1).cells.C2.display,ext==='xlsx'?'11':'14')
      } finally {reopened.free()}
    } finally {book.free()}
  }
})

test('大 CSV 在记录边界分块，字段内换行与超长字段不产生伪记录', () => {
  const rows=Array.from({length:8400},(_,i)=>`${i},"第一行\r\n第二行","双""引号"\r\n`)
  rows[3600]='特殊,"'+ '长'.repeat(100000)+'\r\n末尾",值\r\n'
  const bytes=Buffer.from(rows.join('')),index=new PageIndex(true),pages=[]
  for (let i=0;i<bytes.length;i+=12289) pages.push(...index.push(bytes.subarray(i,i+12289)))
  pages.push(index.finish())
  assert.ok(pages.some(p=>!p.recordStart || !p.recordEnd))
  for (const p of pages.filter(p=>p.recordStart && p.recordEnd)) {
    const chunk=decodeText(bytes.subarray(p.start,p.end),!p.start)
    const parsed=parseCsv(chunk)
    const original = parseCsv(rows[p.firstRecord - 1])
    const firstRow = table => Array.from({ length: table.rowSize(0) }, (_, col) => table.value(0, col))
    assert.deepEqual(firstRow(parsed), firstRow(original))
  }
  assert.equal(index.record,rows.length+1)
})

test('Word 页眉页脚可修改，未改的 OOXML 部件逐字节保留', async()=>{
  await engine
  const source=await sample('图文笔记.docx'), book=new OfficeFile(source,'docx')
  try {
    const margins=JSON.parse(book.info()).margins
    const header=margins.header.default.flatMap(b=>b.spans).find(s=>s.text.includes('验收'))
    assert.ok(margins.footer.default.flatMap(b=>b.spans).some(s=>s.text.includes('中文')))
    const output=unzipSync(book.export(JSON.stringify({word:{[header.id]:'新页眉，保留正文'}})))
    const original=unzipSync(source)
    assert.deepEqual(Object.keys(original).sort(),Object.keys(output).sort())
    for(const key of Object.keys(original)) {
      if(key==='word/header1.xml') assert.match(strFromU8(output[key]),/新页眉，保留正文/)
      else assert.deepEqual(output[key],original[key])
    }
    assert.throws(()=>book.export(JSON.stringify({word:{[header.id]:'a\0b'}})))
  } finally {book.free()}
})

test('UTF-16 OOXML、精确替换、共享公式展开以及文档包中的未知部件', async()=>{
  await engine
  const parts=unzipSync(await sample('物资清单.xlsx'))
  const name='xl/worksheets/sheet1.xml'
  let xml=strFromU8(parts[name]).replace('</sheetData>',
    '<row r="6"><c r="B6"><f t="shared" ref="B6:B7" si="0">A3+$B$3</f><v>0</v></c></row><row r="7"><c r="B7"><f t="shared" si="0"/><v>0</v></c></row></sheetData>')
  xml='<?xml version="1.0" encoding="UTF-16"?>'+xml.replace(/^<\?xml[^?]*\?>/,'')
  parts[name]=Buffer.concat([Buffer.from([0xff,0xfe]),Buffer.from(xml,'utf16le')])
  parts['customXml/keep.xml']=strToU8('<custom>原样保留</custom>')
  const book=new OfficeFile(zipSync(parts),'xlsx')
  try {
    const before=JSON.parse(book.viewport(0,5,1,4,4,'{}'))
    assert.equal(before.cells.B7.input,'=A4+$B$3')
    const exported=book.export(JSON.stringify({sheets:{0:{B3:'8',B6:'=4+5',C8:'  <&  '}}}))
    const out=unzipSync(exported)
    assert.equal(strFromU8(out['customXml/keep.xml']),'<custom>原样保留</custom>')
    assert.match(strFromU8(out[name]),/encoding="UTF-8"/)
    assert.ok(!strFromU8(out[name]).includes('t="shared"'))
    const reopened=new OfficeFile(exported,'xlsx')
    try {
      const grid=JSON.parse(reopened.viewport(0,5,1,5,4,'{}'))
      assert.equal(grid.cells.B6.display,'9')
      assert.equal(grid.cells.B7.input,'=A4+$B$3')
      assert.equal(grid.cells.C8.display,'  <&  ')
    } finally {reopened.free()}
  } finally {book.free()}
})

test('Excel 保留未实现函数的缓存和数组范围，写入其他单元格后可继续阅读',async()=>{
  await engine
  const parts=unzipSync(await sample('物资清单.xlsx')),key='xl/worksheets/sheet1.xml'
  parts[key]=strToU8(strFromU8(parts[key]).replace('</sheetData>',
    '<row r="8"><c r="A8"><f t="array" ref="A8:A9">MYFUNCTION(B3:B4)</f><v>88</v></c></row><row r="9"><c r="A9"><v>99</v></c></row></sheetData>'))
  const book=new OfficeFile(zipSync(parts),'xlsx')
  try {
    assert.throws(()=>book.export(JSON.stringify({sheets:{0:{A9:'5'}}})),/数组公式/)
    const saved=new OfficeFile(book.export(JSON.stringify({sheets:{0:{B3:'6'}}})),'xlsx')
    try {
      const grid=JSON.parse(saved.viewport(0,8,1,2,2,'{}'))
      assert.equal(grid.cells.A8.display,'88');assert.equal(grid.cells.A8.cached,true)
      assert.deepEqual(grid.formulaGroups,[[[8,1],[9,1],'array']])
    } finally {saved.free()}
  } finally {book.free()}
})

test('22 种菜单编码与独立的已知文件字节一致', async () => {
  await engine
  const { encodings } = await import('../lib/text.js')
  const samples = [
    ['utf-8','水','e6b0b4'],['utf-8-bom','水','efbbbfe6b0b4'],['utf-16le','水','fffe346c'],['utf-16be','水','feff6c34'],
    ['gb18030','🙂','95308532'],['gbk','汉','baba'],['big5','臺','bb4f'],['shift_jis','ア','8341'],['euc-jp','日','c6fc'],['euc-kr','한','c7d1'],
    ['windows-1252','€','80'],['macintosh','Ä','80'],['windows-1250','Ł','a3'],['windows-1251','Я','df'],['koi8-r','Я','f1'],['windows-1253','Ω','d9'],
    ['windows-1254','ğ','f0'],['windows-1255','א','e0'],['windows-1256','ش','d4'],['windows-1257','ė','eb'],['windows-1258','Đ','d0'],['windows-874','ก','a1'],
  ]
  assert.deepEqual(samples.map(([key])=>key),Object.keys(encodings))
  for(const [codec,text,hex] of samples){const bytes=Buffer.from(hex,'hex');assert.equal(decodeText(bytes,true,codec),text,codec);assert.deepEqual(Buffer.from(encodeString(text,codec,true,encode_legacy)),bytes,codec)}
  assert.throws(()=>encode_legacy('🙂','gbk'),/无法表示/)
})

test('东亚多字节和单字节编码在长行中独立分块解码',()=>{
  for(const [encoding,hex] of [['gbk','baab'],['big5','bb4f'],['shift_jis','8341b6'],['euc-jp','8fa2af8eb6c6fc'],['euc-kr','c7d1'],['windows-1252','808283']]){
    const bytes=Buffer.concat([Buffer.from('x'),Buffer.from(hex.repeat(155000),'hex'),Buffer.from('\r\nend')]);const index=new PageIndex(false,encoding),pages=[]
    for(let i=0;i<bytes.length;i+=1021)pages.push(...index.push(bytes.subarray(i,i+1021)))
    pages.push(index.finish());assert.ok(pages.length>1)
    assert.ok(pages.every(p=>p.end-p.start<=131076))
    assert.equal(pages.map((p,i)=>decodeText(bytes.subarray(p.start,p.end),i===0,encoding)).join(''),decodeText(bytes,true,encoding),encoding)
  }
})

test('PDF 跨文件交错排序后保留页面文字和尺寸，读取失败可继续合并', async () => {
  const { default: load, PdfDocument, PdfMerge } = await import('../lib/engine/quireloft_pdf.js')
  await load({module_or_path: await readFile(new URL('../lib/engine/quireloft_pdf_bg.wasm',import.meta.url))})
  const bytes = await sample('图文笔记.pdf'), source = new PdfDocument(bytes), merge = new PdfMerge()
  assert.equal(source.open(''),2)
  assert.equal(merge.add(bytes),2)
  assert.throws(()=>merge.add(Uint8Array.of(0)))
  assert.equal(merge.add(bytes),2)
  const output = new PdfDocument(merge.save(Uint32Array.of(3,0,2)))
  assert.equal(output.open(''),3)
  for (const [index,original] of [1,0,0].entries()) {
    assert.deepEqual(output.page_size(index), source.page_size(original))
    assert.equal(output.text_positions(index), source.text_positions(original))
  }
  output.free(); source.free(); merge.free()
})

test('PDF 多页拼版和小册子的纸面顺序、空白补位与翻面',async()=>{
  const {printSides}=await import('../lib/pdf-imposition.js')
  const sizes=Array.from({length:9},()=>[360,200]),pages=sizes.map((_,i)=>i)
  const base={pages,mode:'multiple',rows:2,cols:2,paper:'a4',direction:'landscape',margin:4,rotate:true,center:true}
  const slots=(config)=>printSides(sizes,{...base,...config}).map(side=>{
    const slots=[];for(const cell of side.cells)slots[cell.slot]=cell.page+1
    return slots
  })
  assert.deepEqual(slots({order:'rows'}),[[1,2,3,4],[5,6,7,8],[9]])
  assert.deepEqual(slots({order:'rows-rtl'})[0],[2,1,4,3])
  assert.deepEqual(slots({order:'columns'})[0],[1,3,2,4])
  assert.deepEqual(slots({order:'columns-rtl'})[0],[3,1,4,2])
  const booklet={mode:'booklet',rows:1,cols:2,binding:'left',subset:'both'}
  const padded=(cfg)=>slots({...booklet,...cfg}).map(pair=>[pair[0]??null,pair[1]??null])
  const expected=[[null,1],[2,null],[null,3],[4,9],[8,5],[6,7]]
  assert.deepEqual(padded({}),expected)
  assert.deepEqual(padded({binding:'right'}),expected.map(([a,b])=>[b,a]))
  assert.deepEqual(padded({subset:'backs'}),expected.filter((_,i)=>i%2===1))
  assert.deepEqual(padded({subset:'fronts'}),expected.filter((_,i)=>i%2===0))
  assert.deepEqual(padded({pages:[8]}),[[null,9],[null,null]])
  assert.deepEqual(padded({pages:[7,2,0,8]}),[[9,8],[3,1]])
})
