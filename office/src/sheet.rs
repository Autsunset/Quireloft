use crate::format::{CellFormats, Format};
use crate::formula::{self, address, label, Pos, Value};
use crate::package::{self, attr, child, escape, parse, Archive, Result};
use roxmltree::Node;
use serde_json::{json, Value as Json};
use std::collections::{BTreeMap, HashMap, HashSet};

pub type Edits = BTreeMap<usize, BTreeMap<String, String>>;
#[derive(Clone, Default)]
struct Style {
    format: String,
    number_id: u32,
    font: Option<String>,
    size: Option<f64>,
    underline: bool,
    align: Option<String>,
    bold: bool,
    italic: bool,
    fill: Option<String>,
    color: Option<String>,
}
#[derive(Clone)]
struct Cell {
    value: Value,
    formula: Option<String>,
    style: usize,
    shared: bool,
}
struct Grid {
    cells: BTreeMap<Pos, Cell>,
    merges: Vec<(Pos, Pos)>,
    rows: u32,
    cols: u32,
    widths: Vec<(u32, u32, f64)>,
    heights: HashMap<u32, f64>,
    grouped_formulas: Vec<(Pos, Pos, String)>,
}
struct Sheet {
    name: String,
    path: String,
    hidden: bool,
    grid: Option<Grid>,
}
pub struct Workbook {
    pub path: String,
    sheets: Vec<Sheet>,
    shared: Vec<String>,
    styles: Vec<Style>,
    style_path: Option<String>,
    date1904: bool,
}
fn rich_text(node: Node<'_, '_>) -> String {
    node.descendants()
        .filter(|n| {
            n.is_element()
                && n.tag_name().name() == "t"
                && !n
                    .ancestors()
                    .any(|p| p.is_element() && p.tag_name().name() == "rPh")
        })
        .filter_map(|n| n.text())
        .collect()
}
fn region(s: &str) -> Option<(Pos, Pos)> {
    let (a, b) = s.split_once(':').unwrap_or((s, s));
    Some((address(a)?, address(b)?))
}
fn rgb(n: Node<'_, '_>) -> Option<String> {
    let s = attr(n, "rgb")?;
    let s = if s.len() == 8 { &s[2..] } else { s };
    (s.len() == 6 && s.bytes().all(|b| b.is_ascii_hexdigit())).then(|| format!("#{s}"))
}
fn styles(xml: &str) -> Result<Vec<Style>> {
    let doc = parse(xml)?;
    let root = doc.root_element();
    let formats: HashMap<_, _> = child(root, "numFmts")
        .into_iter()
        .flat_map(|n| n.children())
        .filter(Node::is_element)
        .filter_map(|n| Some((n.attribute("numFmtId")?, n.attribute("formatCode")?)))
        .collect();
    let fonts: Vec<_> = child(root, "fonts")
        .into_iter()
        .flat_map(|n| n.children())
        .filter(Node::is_element)
        .collect();
    let fills: Vec<_> = child(root, "fills")
        .into_iter()
        .flat_map(|n| n.children())
        .filter(Node::is_element)
        .collect();
    Ok(child(root, "cellXfs")
        .into_iter()
        .flat_map(|n| n.children())
        .filter(Node::is_element)
        .map(|n| {
            let id = n.attribute("numFmtId").unwrap_or("0");
            let format = formats.get(id).copied().unwrap_or(match id {
                "9" => "0%",
                "10" => "0.00%",
                "2" | "4" => "0.00",
                _ => "",
            });
            let format =
                if format.is_empty() && id.parse::<u32>().is_ok_and(|n| (14..=22).contains(&n)) {
                    match id {
                        "18" | "19" | "20" | "21" => "hh:mm:ss",
                        "22" => "yyyy-mm-dd hh:mm",
                        _ => "yyyy-mm-dd",
                    }
                } else {
                    format
                };
            let font = n
                .attribute("fontId")
                .and_then(|v| v.parse::<usize>().ok())
                .and_then(|i| fonts.get(i));
            let fill = n
                .attribute("fillId")
                .and_then(|v| v.parse::<usize>().ok())
                .and_then(|i| fills.get(i))
                .and_then(|f| {
                    f.descendants()
                        .find(|p| p.is_element() && p.tag_name().name() == "fgColor")
                })
                .and_then(rgb);
            Style {
                format: format.into(),
                number_id: id.parse().unwrap_or(0),
                bold: font_flag(font.copied(), "b"),
                italic: font_flag(font.copied(), "i"),
                underline: font_flag(font.copied(), "u"),
                font: font
                    .and_then(|f| child(*f, "name"))
                    .and_then(|n| n.attribute("val"))
                    .map(str::to_owned),
                size: font
                    .and_then(|f| child(*f, "sz"))
                    .and_then(|n| n.attribute("val")?.parse().ok()),
                align: child(n, "alignment")
                    .and_then(|n| n.attribute("horizontal"))
                    .map(str::to_owned),
                color: font.and_then(|f| child(*f, "color")).and_then(rgb),
                fill,
            }
        })
        .collect())
}
fn font_flag(node: Option<Node<'_, '_>>, key: &str) -> bool {
    node.and_then(|n| child(n, key))
        .is_some_and(|p| !matches!(p.attribute("val"), Some("0" | "false" | "none")))
}
impl Style {
    fn effective(&self, patch: Option<&Format>) -> Self {
        let mut out = self.clone();
        if let Some(f) = patch {
            if let Some(n) = f.number {
                out.number_id = n;
                out.format = match n {
                    2 => "0.00",
                    9 => "0%",
                    10 => "0.00%",
                    14 => "yyyy-mm-dd",
                    _ => "",
                }
                .into();
            }
            if let Some(v) = f.bold {
                out.bold = v
            }
            if let Some(v) = f.italic {
                out.italic = v
            }
            if let Some(v) = f.underline {
                out.underline = v
            }
            if let Some(v) = &f.color {
                out.color = Some(format!("#{v}"))
            }
            if let Some(v) = &f.fill {
                out.fill = Some(format!("#{v}"))
            }
            if f.size.is_some() {
                out.size = f.size
            }
            if f.font.is_some() {
                out.font.clone_from(&f.font)
            }
            if f.align.is_some() {
                out.align.clone_from(&f.align)
            }
        }
        out
    }
}
fn displayed(value: &Value, style: Option<&Style>, date1904: bool) -> String {
    let (Value::Number(n), Some(style)) = (value, style) else {
        return value.display();
    };
    let f = style.format.to_ascii_lowercase();
    if f.contains('%') {
        let digits = if f.contains(".00") { 2 } else { 0 };
        return format!("{:.*}%", digits, n * 100.);
    }
    if (f.contains('y') && f.contains('d')) || f.contains("h:") || f.contains("hh:") {
        let days = n.floor() as i64;
        if !(0..3_000_000).contains(&days) {
            return value.display();
        }
        let date = if !date1904 && days == 60 {
            "1900-02-29".into()
        } else {
            // Gregorian civil date from a Unix day number (400-year cycles).
            let z =
                days - if date1904 {
                    24107
                } else if days < 60 {
                    25568
                } else {
                    25569
                } + 719468;
            let era = z.div_euclid(146097);
            let doe = z - era * 146097;
            let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
            let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
            let mp = (5 * doy + 2) / 153;
            let day = doy - (153 * mp + 2) / 5 + 1;
            let month = mp + if mp < 10 { 3 } else { -9 };
            format!(
                "{:04}-{month:02}-{day:02}",
                yoe + era * 400 + i64::from(month <= 2)
            )
        };
        let secs = (n.fract() * 86400.).round() as u32 % 86400;
        let time = format!("{:02}:{:02}:{:02}", secs / 3600, secs / 60 % 60, secs % 60);
        return match (f.contains('y'), f.contains('h')) {
            (true, true) => format!("{date} {time}"),
            (true, false) => date,
            _ => time,
        };
    }
    if f == "0.00" {
        return format!("{n:.2}");
    }
    value.display()
}

// Translate relative A1 references in a shared formula; quoted names and text
// literals are copied as-is, including doubled quote escapes.
fn translate(formula: &str, from: Pos, to: Pos) -> String {
    let mut result = String::new();
    let chars: Vec<char> = formula.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        let ch = chars[i];
        if ch == '"' || ch == '\'' {
            let start = i;
            i += 1;
            while i < chars.len() {
                if chars[i] == ch {
                    i += 1;
                    if chars.get(i) != Some(&ch) {
                        break;
                    }
                }
                i += 1
            }
            result.extend(&chars[start..i]);
            continue;
        }
        if ch == '$' || ch.is_alphanumeric() || ch == '_' {
            let start = i;
            i += 1;
            while i < chars.len()
                && (chars[i].is_alphanumeric() || matches!(chars[i], '_' | '.' | '$'))
            {
                i += 1
            }
            let word: String = chars[start..i].iter().collect();
            if !matches!(chars.get(i), Some('!' | '(')) {
                if let Some((r, c)) = address(&word) {
                    let ca = word.starts_with('$');
                    let ra = word.trim_start_matches('$').contains('$');
                    let r = i64::from(r)
                        + if ra {
                            0
                        } else {
                            i64::from(to.0) - i64::from(from.0)
                        };
                    let c = i64::from(c)
                        + if ca {
                            0
                        } else {
                            i64::from(to.1) - i64::from(from.1)
                        };
                    if !(1..=1_048_576).contains(&r) || !(1..=16_384).contains(&c) {
                        result.push_str("#REF!");
                        continue;
                    }
                    let a = label((r as u32, c as u32));
                    let split = a.find(|x: char| x.is_ascii_digit()).unwrap();
                    if ca {
                        result.push('$')
                    }
                    result += &a[..split];
                    if ra {
                        result.push('$')
                    }
                    result += &a[split..];
                    continue;
                }
            }
            result += &word;
        } else {
            result.push(ch);
            i += 1
        }
    }
    result
}

fn read_grid(source: &str, shared: &[String]) -> Result<Grid> {
    let xml = parse(source)?;
    let root = xml.root_element();
    let data = child(root, "sheetData").ok_or("工作表缺少 sheetData。")?;
    let mut grid = Grid {
        cells: BTreeMap::new(),
        rows: 1,
        cols: 1,
        merges: Vec::new(),
        widths: Vec::new(),
        heights: HashMap::new(),
        grouped_formulas: Vec::new(),
    };
    let mut masters = HashMap::new();
    let mut dependents = Vec::new();
    let mut row_no = 0;
    for row in data
        .children()
        .filter(|n| n.is_element() && n.tag_name().name() == "row")
    {
        row_no = row
            .attribute("r")
            .and_then(|s| s.parse().ok())
            .unwrap_or(row_no + 1);
        if let Some(h) = row.attribute("ht").and_then(|s| s.parse().ok()) {
            grid.heights.insert(row_no, h);
        }
        let mut col = 0;
        for c in row
            .children()
            .filter(|n| n.is_element() && n.tag_name().name() == "c")
        {
            let pos = c
                .attribute("r")
                .and_then(address)
                .unwrap_or((row_no, col + 1));
            col = pos.1;
            grid.rows = grid.rows.max(pos.0);
            grid.cols = grid.cols.max(pos.1);
            let v = child(c, "v").and_then(|v| v.text()).unwrap_or("");
            let value = match c.attribute("t").unwrap_or("n") {
                "s" => Value::Text(
                    v.parse::<usize>()
                        .ok()
                        .and_then(|i| shared.get(i))
                        .cloned()
                        .ok_or("共享字符串引用无效。")?,
                ),
                "inlineStr" => Value::Text(child(c, "is").map(rich_text).unwrap_or_default()),
                "str" | "d" => Value::Text(v.into()),
                "b" => Value::Bool(v == "1" || v == "true"),
                "e" => Value::Error(v.into()),
                _ if v.is_empty() => Value::Blank,
                _ => v
                    .parse()
                    .ok()
                    .map(Value::Number)
                    .unwrap_or_else(|| Value::Text(v.into())),
            };
            let f = child(c, "f");
            if let Some(group) =
                f.filter(|f| matches!(f.attribute("t"), Some("array" | "dataTable")))
            {
                let (first, last) = group
                    .attribute("ref")
                    .and_then(region)
                    .unwrap_or((pos, pos));
                grid.grouped_formulas
                    .push((first, last, group.attribute("t").unwrap().into()));
            }
            let formula = f.and_then(|x| x.text()).map(String::from);
            let group = f
                .filter(|x| x.attribute("t") == Some("shared"))
                .and_then(|x| x.attribute("si"));
            if let Some(si) = group {
                if let Some(formula) = &formula {
                    masters.insert(si, (pos, formula.clone()));
                } else {
                    dependents.push((pos, si));
                }
            }
            grid.cells.insert(
                pos,
                Cell {
                    value,
                    formula,
                    shared: group.is_some(),
                    style: c.attribute("s").and_then(|s| s.parse().ok()).unwrap_or(0),
                },
            );
        }
    }
    for (pos, si) in dependents {
        if let Some((base, f)) = masters.get(si) {
            grid.cells.get_mut(&pos).unwrap().formula = Some(translate(f, *base, pos));
        }
    }
    if let Some(merges) = child(root, "mergeCells") {
        for n in merges.children().filter(Node::is_element) {
            if let Some((a, b)) = n.attribute("ref").and_then(region) {
                grid.merges.push((a, b));
                grid.rows = grid.rows.max(b.0);
                grid.cols = grid.cols.max(b.1)
            }
        }
    }
    if let Some(cols) = child(root, "cols") {
        for n in cols.children().filter(Node::is_element) {
            if let (Some(a), Some(b), Some(w)) = (
                n.attribute("min").and_then(|v| v.parse().ok()),
                n.attribute("max").and_then(|v| v.parse().ok()),
                n.attribute("width").and_then(|v| v.parse().ok()),
            ) {
                grid.widths.push((a, b, w))
            }
        }
    }
    Ok(grid)
}

#[derive(Default)]
struct Calculation {
    memo: HashMap<(usize, Pos), Option<Value>>,
    visiting: HashSet<(usize, Pos)>,
    steps: usize,
}
impl Workbook {
    pub fn open(archive: &mut Archive) -> Result<Self> {
        let path = package::main_part(archive, "xl/workbook.xml")?;
        let xml = package::xml(archive, &path)?;
        let doc = parse(&xml)?;
        let root = doc.root_element();
        let rels = package::relationships(archive, &path)?;
        let mut sheets = Vec::new();
        for n in child(root, "sheets")
            .into_iter()
            .flat_map(|n| n.children())
            .filter(Node::is_element)
        {
            let r = attr(n, "id")
                .and_then(|id| rels.get(id))
                .ok_or("工作表关系无效。")?;
            if r.kind != "worksheet" {
                continue;
            }
            sheets.push(Sheet {
                name: n.attribute("name").unwrap_or("Sheet").into(),
                path: r.target.clone(),
                hidden: matches!(n.attribute("state"), Some("hidden" | "veryHidden")),
                grid: None,
            });
        }
        if sheets.is_empty() {
            return Err("工作簿中没有可读取的工作表。".into());
        }
        let shared = if let Some(s) = rels.values().find(|s| s.kind == "sharedStrings") {
            let xml = package::xml(archive, &s.target)?;
            let d = parse(&xml)?;
            d.root_element()
                .children()
                .filter(|n| n.is_element() && n.tag_name().name() == "si")
                .map(rich_text)
                .collect()
        } else {
            vec![]
        };
        let formats = if let Some(s) = rels.values().find(|s| s.kind == "styles") {
            styles(&package::xml(archive, &s.target)?)?
        } else {
            vec![]
        };
        let date1904 = child(root, "workbookPr")
            .is_some_and(|n| matches!(n.attribute("date1904"), Some("1" | "true")));
        Ok(Self {
            path,
            sheets,
            shared,
            styles: formats,
            style_path: rels
                .values()
                .find(|s| s.kind == "styles")
                .map(|s| s.target.clone()),
            date1904,
        })
    }
    pub fn names(&self) -> Json {
        Json::Array(
            self.sheets
                .iter()
                .map(|s| json!({"name":s.name,"hidden":s.hidden}))
                .collect(),
        )
    }
    fn grid(&mut self, archive: &mut Archive, index: usize) -> Result<&Grid> {
        let sheet = self.sheets.get_mut(index).ok_or("工作表编号无效。")?;
        if sheet.grid.is_none() {
            sheet.grid = Some(read_grid(
                &package::xml(archive, &sheet.path)?,
                &self.shared,
            )?);
        }
        Ok(sheet.grid.as_ref().unwrap())
    }
    fn value(
        &mut self,
        archive: &mut Archive,
        edits: &Edits,
        sheet: usize,
        pos: Pos,
        calc: &mut Calculation,
    ) -> Option<Value> {
        if let Some(value) = calc.memo.get(&(sheet, pos)) {
            return value.clone();
        }
        if calc.steps > 250_000 || calc.visiting.len() > 60 {
            return None;
        }
        if !calc.visiting.insert((sheet, pos)) {
            return None;
        }
        calc.steps += 1;
        let entry = edits.get(&sheet).and_then(|e| e.get(&label(pos)));
        let cell = self.grid(archive, sheet).ok()?.cells.get(&pos).cloned();
        let formula = match entry {
            Some(raw) => raw.strip_prefix('='),
            None => cell.as_ref().and_then(|c| c.formula.as_deref()),
        };
        let v = if let Some(f) = formula {
            formula::calculate(f, |name, p| {
                let target = match name {
                    Some(n) => self
                        .sheets
                        .iter()
                        .position(|s| s.name.to_lowercase() == n.to_lowercase())?,
                    None => sheet,
                };
                self.value(archive, edits, target, p, calc)
            })
        } else {
            Some(
                entry
                    .map(|s| formula::entered(s))
                    .or_else(|| cell.map(|c| c.value))
                    .unwrap_or(Value::Blank),
            )
        };
        calc.visiting.remove(&(sheet, pos));
        calc.memo.insert((sheet, pos), v.clone());
        v
    }
    pub fn viewport(
        &mut self,
        archive: &mut Archive,
        edits: &Edits,
        formats: &CellFormats,
        sheet: usize,
        origin: Pos,
        extent: Pos,
    ) -> Result<Json> {
        if origin.0 == 0 || origin.1 == 0 || origin.0 > 1_048_576 || origin.1 > 16_384 {
            return Err("单元格地址超出范围。".into());
        }
        let last = (
            (origin.0 + extent.0.clamp(1, 128) - 1).min(1_048_576),
            (origin.1 + extent.1.clamp(1, 64) - 1).min(16_384),
        );
        let grid = self.grid(archive, sheet)?;
        let merges: Vec<_> = grid
            .merges
            .iter()
            .filter(|(a, b)| a.0 <= last.0 && a.1 <= last.1 && b.0 >= origin.0 && b.1 >= origin.1)
            .copied()
            .collect();
        let mut positions: Vec<_> = grid
            .cells
            .range((origin.0, 0)..=(last.0, u32::MAX))
            .filter(|(p, _)| p.1 >= origin.1 && p.1 <= last.1)
            .map(|(p, _)| *p)
            .collect();
        let (mut max_r, mut max_c) = (grid.rows, grid.cols);
        {
            for p in edits
                .get(&sheet)
                .into_iter()
                .flat_map(|e| e.keys())
                .chain(formats.get(&sheet).into_iter().flat_map(|e| e.keys()))
                .filter_map(|key| address(key))
            {
                max_r = max_r.max(p.0);
                max_c = max_c.max(p.1);
                if p.0 >= origin.0 && p.0 <= last.0 && p.1 >= origin.1 && p.1 <= last.1 {
                    positions.push(p)
                }
            }
        }
        positions.extend(merges.iter().map(|m| m.0));
        positions.sort_unstable();
        positions.dedup();
        let widths: Vec<_> = grid
            .widths
            .iter()
            .filter(|(a, b, _)| *a <= last.1 && *b >= origin.1)
            .copied()
            .collect();
        let heights: BTreeMap<_, _> = grid
            .heights
            .iter()
            .filter(|(r, _)| **r >= origin.0 && **r <= last.0)
            .collect();
        let grouped: Vec<_> = grid
            .grouped_formulas
            .iter()
            .filter(|(a, b, _)| {
                a.0 <= last.0 && a.1 <= last.1 && b.0 >= origin.0 && b.1 >= origin.1
            })
            .collect();
        let mut data = json!({"merges":merges,"formulaGroups":grouped,"rows":max_r,"cols":max_c,"widths":widths,"heights":heights,"cells":{}});
        let mut calc = Calculation::default();
        for pos in positions {
            let key = label(pos);
            let cell = self.grid(archive, sheet)?.cells.get(&pos).cloned();
            let edit = edits.get(&sheet).and_then(|e| e.get(&key));
            let f = edit
                .map(|s| s.strip_prefix('='))
                .unwrap_or_else(|| cell.as_ref().and_then(|c| c.formula.as_deref()));
            let raw = edit.cloned().unwrap_or_else(|| match (&f, &cell) {
                (Some(f), _) => format!("={f}"),
                (_, Some(c)) => c.value.display(),
                _ => String::new(),
            });
            let v = self.value(archive, edits, sheet, pos, &mut calc);
            let fallback = f.is_some() && v.is_none();
            let v = v.unwrap_or_else(|| {
                if edit.is_none() {
                    cell.as_ref()
                        .map(|c| c.value.clone())
                        .unwrap_or(Value::Blank)
                } else {
                    Value::Blank
                }
            });
            let base = self
                .styles
                .get(cell.as_ref().map_or(0, |c| c.style))
                .cloned()
                .unwrap_or_default();
            let style = base.effective(formats.get(&sheet).and_then(|e| e.get(&key)));
            let display = if fallback && v == Value::Blank {
                "待重算".into()
            } else {
                displayed(&v, Some(&style), self.date1904)
            };
            data["cells"][key] = json!({"input":raw,"display":display,"formula":f.is_some(),"cached":fallback,"pendingRecalculation":fallback && v == Value::Blank,"number":matches!(v,Value::Number(_)),
                "bold":style.bold,"italic":style.italic,"underline":style.underline,"font":style.font,"size":style.size,"fill":style.fill,"color":style.color,"align":style.align,"numberId":style.number_id});
        }
        Ok(data)
    }

    pub fn search(
        &mut self,
        archive: &mut Archive,
        edits: &Edits,
        formats: &CellFormats,
        sheet: usize,
        query: &str,
    ) -> Result<Json> {
        if query.is_empty() {
            return Ok(json!([]));
        }
        let mut positions: std::collections::BTreeSet<Pos> =
            self.grid(archive, sheet)?.cells.keys().copied().collect();
        positions.extend(
            edits
                .get(&sheet)
                .into_iter()
                .flat_map(|m| m.keys())
                .filter_map(|k| address(k)),
        );
        let mut calc = Calculation::default();
        let mut hits = Vec::new();
        for pos in positions {
            let key = label(pos);
            let cell = self.grid(archive, sheet)?.cells.get(&pos).cloned();
            let edit = edits.get(&sheet).and_then(|m| m.get(&key));
            let formula = edit
                .map(|s| s.starts_with('='))
                .unwrap_or_else(|| cell.as_ref().is_some_and(|c| c.formula.is_some()));
            let value = if edit.is_some() || formula {
                self.value(archive, edits, sheet, pos, &mut calc)
            } else {
                None
            }
            .or_else(|| {
                if edit.is_none() {
                    cell.as_ref().map(|c| c.value.clone())
                } else {
                    None
                }
            })
            .unwrap_or(Value::Blank);
            let style = self
                .styles
                .get(cell.as_ref().map_or(0, |c| c.style))
                .cloned()
                .unwrap_or_default()
                .effective(formats.get(&sheet).and_then(|m| m.get(&key)));
            let text = if formula && value == Value::Blank {
                "待重算".into()
            } else {
                displayed(&value, Some(&style), self.date1904)
            };
            let (mut previous, mut units) = (0, 0);
            let indices: Vec<_> = text
                .match_indices(query)
                .map(|(i, _)| {
                    units += text[previous..i].encode_utf16().count();
                    previous = i;
                    units
                })
                .collect();
            if !indices.is_empty() {
                hits.push((pos.0, pos.1, indices));
            }
        }
        Ok(json!(hits))
    }
    pub fn save(
        &mut self,
        archive: &mut Archive,
        changes: &Edits,
        formats: &CellFormats,
    ) -> Result<Vec<u8>> {
        let mut parts = HashMap::new();
        let mut removed = Vec::new();
        let mut calc = Calculation::default();
        if changes
            .keys()
            .chain(formats.keys())
            .any(|i| *i >= self.sheets.len())
        {
            return Err("工作表编号无效。".into());
        }
        let has_values = changes.values().any(|m| !m.is_empty());
        let mut indexed: BTreeMap<usize, BTreeMap<Pos, usize>> = BTreeMap::new();
        if formats.values().any(|m| !m.is_empty()) {
            let (path, xml) = crate::sheet_format::source(
                archive,
                &self.path,
                self.style_path.as_deref(),
                &mut parts,
            )?;
            let doc = parse(&xml)?;
            let mut styles = crate::sheet_format::Writer::new(&xml, doc.root_element());
            for (&i, cells) in formats {
                let grid = self.grid(archive, i)?;
                for (key, f) in cells {
                    let pos = address(key).ok_or("格式的单元格地址无效。")?;
                    let base = grid.cells.get(&pos).map_or(0, |c| c.style);
                    indexed
                        .entry(i)
                        .or_default()
                        .insert(pos, styles.derive(base, f)?);
                }
            }
            parts.insert(path, styles.finish()?.into_bytes());
        }
        for i in 0..self.sheets.len() {
            if !has_values && !indexed.contains_key(&i) {
                continue;
            }
            let grid = self.grid(archive, i)?;
            if let Some(edits) = changes.get(&i) {
                for key in edits.keys() {
                    let (r, c) = address(key).ok_or("单元格地址无效。")?;
                    if grid
                        .grouped_formulas
                        .iter()
                        .any(|(a, b, _)| r >= a.0 && r <= b.0 && c >= a.1 && c <= b.1)
                    {
                        return Err(format!("{key} 属于数组公式或数据表，不能单独修改。"));
                    }
                }
            }
            let mut changed: BTreeMap<Pos, (Option<String>, Value, bool)> = BTreeMap::new();
            // Refresh ordinary formula caches. Shared groups become independent
            // A1 formulas so a change to a master cannot orphan its followers.
            let formulas: Vec<_> = grid
                .cells
                .iter()
                .filter_map(|(p, c)| Some((*p, c.formula.clone()?, c.shared)))
                .collect();
            for (p, f, shared) in formulas.into_iter().filter(|_| has_values) {
                if changes.get(&i).is_some_and(|e| e.contains_key(&label(p))) {
                    continue;
                }
                let calculated = self.value(archive, changes, i, p, &mut calc);
                if calculated.is_none() && !shared {
                    continue;
                }
                let value = calculated.unwrap_or_else(|| {
                    self.sheets[i]
                        .grid
                        .as_ref()
                        .and_then(|g| g.cells.get(&p))
                        .map(|c| c.value.clone())
                        .unwrap_or(Value::Blank)
                });
                changed.insert(p, (Some(f), value, !shared));
            }
            if let Some(edits) = changes.get(&i) {
                for (a, raw) in edits {
                    let p = address(a).ok_or("单元格地址无效。")?;
                    let value = self
                        .value(archive, changes, i, p, &mut calc)
                        .unwrap_or(Value::Blank);
                    changed.insert(p, (raw.strip_prefix('=').map(String::from), value, false));
                }
            }
            let style_ids = indexed.remove(&i).unwrap_or_default();
            if !changed.is_empty() || !style_ids.is_empty() {
                let path = self.sheets[i].path.clone();
                let xml = package::xml(archive, &path)?;
                parts.insert(
                    path,
                    rewrite_sheet(&xml, &changed, &style_ids)?.into_bytes(),
                );
            }
        }
        if !has_values {
            return package::replace_parts(archive, parts, &[]);
        }
        let xml = package::xml(archive, &self.path)?;
        let doc = parse(&xml)?;
        let root = doc.root_element();
        let p = package::prefix(&xml, root);
        let props =
            format!("<{p}calcPr calcMode=\"auto\" fullCalcOnLoad=\"1\" forceFullCalc=\"1\"/>");
        let edit = if let Some(old) = child(root, "calcPr") {
            (old.range().start, old.range().end, props)
        } else if let Some(ext) = root.children().find(|n| {
            n.is_element()
                && matches!(
                    n.tag_name().name(),
                    "oleSize"
                        | "customWorkbookViews"
                        | "pivotCaches"
                        | "smartTagPr"
                        | "smartTagTypes"
                        | "webPublishing"
                        | "fileRecoveryPr"
                        | "webPublishObjects"
                        | "extLst"
                )
        }) {
            (ext.range().start, ext.range().start, props)
        } else {
            package::insert_end(&xml, root, props)
        };
        parts.insert(
            self.path.clone(),
            package::splice(&xml, vec![edit])?.into_bytes(),
        );
        let rels = package::relationships(archive, &self.path)?;
        if let Some(chain) = rels.values().find(|r| r.kind == "calcChain") {
            let (dir, file) = self.path.rsplit_once('/').unwrap_or(("", &self.path));
            let relpath = format!(
                "{}_rels/{file}.rels",
                if dir.is_empty() {
                    String::new()
                } else {
                    format!("{dir}/")
                }
            );
            for (part, selector, needle) in [
                (relpath, "Type", format!("{}/calcChain", package::REL)),
                (
                    "[Content_Types].xml".into(),
                    "PartName",
                    format!("/{}", chain.target),
                ),
            ] {
                let xml = if let Some(data) = parts.get(&part) {
                    String::from_utf8(data.clone()).map_err(|e| e.to_string())?
                } else {
                    package::xml(archive, &part)?
                };
                let doc = parse(&xml)?;
                let edits = doc
                    .root_element()
                    .children()
                    .filter(|n| n.attribute(selector) == Some(&needle))
                    .map(|n| (n.range().start, n.range().end, String::new()))
                    .collect();
                parts.insert(part, package::splice(&xml, edits)?.into_bytes());
            }
            removed.push(chain.target.clone());
        }
        package::replace_parts(archive, parts, &removed)
    }
}

pub fn value_xml(prefix: &str, v: &Value, formula: bool) -> (&'static str, String) {
    let p = prefix;
    match v {
        Value::Blank => ("", String::new()),
        Value::Text(s) if !formula => (
            "inlineStr",
            format!("<{p}is><{p}t>{}</{p}t></{p}is>", escape(s)),
        ),
        Value::Text(s) => ("str", format!("<{p}v>{}</{p}v>", escape(s))),
        Value::Bool(b) => ("b", format!("<{p}v>{}</{p}v>", u8::from(*b))),
        Value::Error(s) => ("e", format!("<{p}v>{}</{p}v>", escape(s))),
        Value::Number(n) => ("", format!("<{p}v>{n}</{p}v>")),
    }
}
type CellWrite = (Option<String>, Value, bool);
fn cell_xml(
    source: &str,
    old: Option<Node<'_, '_>>,
    prefix: &str,
    pos: Pos,
    change: (Option<&CellWrite>, Option<usize>),
) -> String {
    let (value_change, style) = change;
    let mut cell_attrs = vec![];
    if let Some(id) = style {
        cell_attrs.push(("s", Some(id.to_string())))
    }
    if old.is_none() {
        cell_attrs.push(("r", Some(label(pos))))
    }
    let Some((f, v, keep_formula)) = value_change else {
        return crate::format::wrap(
            crate::format::opening(source, old, &format!("{prefix}c"), &cell_attrs),
            &old.map(|n| crate::format::contents(source, n))
                .unwrap_or_default(),
        );
    };
    let (kind, value) = value_xml(prefix, v, f.is_some());
    let f = if *keep_formula {
        old.and_then(|c| child(c, "f"))
            .map(|n| source[n.range()].to_owned())
            .unwrap_or_default()
    } else {
        f.as_ref()
            .map(|f| format!("<{prefix}f>{}</{prefix}f>", escape(f)))
            .unwrap_or_default()
    };
    // Copy original attributes verbatim except the data type. Preserve unsupported
    // child elements (metadata/extensions), their order and namespace declarations.
    cell_attrs.push(("t", (!kind.is_empty()).then(|| kind.to_string())));
    let opening = crate::format::opening(source, old, &format!("{prefix}c"), &cell_attrs);
    let extra = old
        .into_iter()
        .flat_map(|n| n.children())
        .filter(|n| !(n.is_element() && matches!(n.tag_name().name(), "f" | "v" | "is")))
        .map(|n| &source[n.range()])
        .collect::<String>();
    format!("{opening}>{f}{value}{extra}</{prefix}c>")
}
fn rewrite_sheet(
    source: &str,
    changes: &BTreeMap<Pos, CellWrite>,
    styles: &BTreeMap<Pos, usize>,
) -> Result<String> {
    let doc = parse(source)?;
    let root = doc.root_element();
    let data = child(root, "sheetData").ok_or("工作表缺少 sheetData。")?;
    let prefix = package::prefix(source, data);
    type RowChanges<'a> = BTreeMap<u32, (Option<&'a CellWrite>, Option<usize>)>;
    let mut grouped: BTreeMap<u32, RowChanges> = BTreeMap::new();
    for &(r, c) in changes.keys().chain(styles.keys()) {
        grouped
            .entry(r)
            .or_default()
            .insert(c, (changes.get(&(r, c)), styles.get(&(r, c)).copied()));
    }
    let new_row = |r: u32, cells: RowChanges| {
        let values = cells
            .into_iter()
            .map(|(c, v)| cell_xml(source, None, &prefix, (r, c), v))
            .collect::<String>();
        format!("<{prefix}row r=\"{r}\">{values}</{prefix}row>")
    };
    let mut edits = Vec::new();
    let mut row_no = 0;
    for row in data
        .children()
        .filter(|n| n.is_element() && n.tag_name().name() == "row")
    {
        row_no = row
            .attribute("r")
            .and_then(|v| v.parse().ok())
            .unwrap_or(row_no + 1);
        while grouped.first_key_value().is_some_and(|(r, _)| *r < row_no) {
            let (r, cells) = grouped.pop_first().unwrap();
            edits.push((row.range().start, row.range().start, new_row(r, cells)));
        }
        let Some(mut cells) = grouped.remove(&row_no) else {
            continue;
        };
        let mut col = 0;
        for node in row
            .children()
            .filter(|n| n.is_element() && n.tag_name().name() == "c")
        {
            let pos = node
                .attribute("r")
                .and_then(address)
                .unwrap_or((row_no, col + 1));
            col = pos.1;
            while cells.first_key_value().is_some_and(|(c, _)| *c < col) {
                let (c, v) = cells.pop_first().unwrap();
                edits.push((
                    node.range().start,
                    node.range().start,
                    cell_xml(source, None, &prefix, (row_no, c), v),
                ));
            }
            if let Some(v) = cells.remove(&col) {
                edits.push((
                    node.range().start,
                    node.range().end,
                    cell_xml(source, Some(node), &package::prefix(source, node), pos, v),
                ));
            }
        }
        if !cells.is_empty() {
            let extra = cells
                .into_iter()
                .map(|(c, v)| cell_xml(source, None, &prefix, (row_no, c), v))
                .collect();
            let edit = if let Some(ext) = child(row, "extLst") {
                (ext.range().start, ext.range().start, extra)
            } else {
                package::insert_end(source, row, extra)
            };
            edits.push(edit);
        }
        if let Some(spans) = row.attribute_node("spans") {
            let r = spans.range();
            edits.push((r.start, r.end, String::new()));
        }
    }
    if !grouped.is_empty() {
        let extra = grouped.into_iter().map(|(r, c)| new_row(r, c)).collect();
        edits.push(package::insert_end(source, data, extra));
    }
    if let Some(a) = child(root, "dimension").and_then(|d| d.attribute_node("ref")) {
        if let Some((mut lo, mut hi)) = region(a.value()) {
            for &(r, c) in changes.keys().chain(styles.keys()) {
                lo = (lo.0.min(r), lo.1.min(c));
                hi = (hi.0.max(r), hi.1.max(c));
            }
            let range = a.range_value();
            edits.push((
                range.start,
                range.end,
                format!("{}:{}", label(lo), label(hi)),
            ));
        }
    }
    package::splice(source, edits)
}
