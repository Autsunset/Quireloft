use super::{parse, tag, Block, Page, Publication};
use crate::package::{self, attr, child, Archive, Link, Result};
use crate::{OfficeFile, WordEdits};
use roxmltree::{Document, Node};
use serde::Serialize;
use std::collections::HashMap;
use std::ops::Range;
use std::sync::Arc;

type Links = HashMap<String, Link>;

#[derive(Clone, Serialize)]
#[serde(untagged)]
pub enum SlideFill {
    Solid(String),
    Translucent {
        color: String,
        alpha: f32,
    },
    Image {
        image: String,
    },
    Gradient {
        angle: Option<f32>,
        stops: Vec<(f32, String)>,
    },
}

#[derive(Clone, Serialize)]
pub struct SlideShape {
    pub from: usize,
    pub count: usize,
    pub rect: [i64; 4],
    pub font: f32,
    pub bold: bool,
    pub align: String,
    pub anchor: String,
    pub inset: [i64; 4],
    pub fill: Option<SlideFill>,
    pub color: Option<String>,
    pub geometry: String,
    pub crop: [i32; 4],
}

#[derive(Clone, Serialize)]
pub struct Slide {
    pub size: [u32; 2],
    shapes: Layers,
    pub background: Option<SlideFill>,
    #[serde(skip)]
    part: String,
    #[serde(skip)]
    slots: Vec<TextSlot>,
}

// The shapes defined by a template are shared by every slide using that layout.
#[derive(Clone, Default)]
struct Layers {
    master: Arc<[SlideShape]>,
    layout: Arc<[SlideShape]>,
    foreground: Vec<SlideShape>,
}

impl Layers {
    fn iter(&self) -> impl Iterator<Item = &SlideShape> {
        self.master
            .iter()
            .chain(self.layout.iter())
            .chain(&self.foreground)
    }
}

impl Serialize for Layers {
    fn serialize<S: serde::Serializer>(
        &self,
        serializer: S,
    ) -> std::result::Result<S::Ok, S::Error> {
        serializer.collect_seq(self.iter())
    }
}

#[derive(Clone)]
struct TextSlot {
    id: usize,
    block: usize,
    paragraph: Range<usize>,
}

impl Slide {
    pub fn shapes(&self) -> impl Iterator<Item = &SlideShape> {
        self.shapes.iter()
    }

    pub fn fill_images(&self) -> impl Iterator<Item = &String> {
        self.background
            .iter()
            .chain(self.shapes().filter_map(|s| s.fill.as_ref()))
            .filter_map(|fill| match fill {
                SlideFill::Image { image } => Some(image),
                _ => None,
            })
    }

    pub fn editable(&self) -> bool {
        !self.part.is_empty()
    }

    pub(super) fn legacy(count: usize) -> Self {
        Self {
            part: String::new(),
            slots: Vec::new(),
            size: [9144000, 6858000],
            background: None,
            shapes: Layers {
                foreground: vec![SlideShape {
                    from: 0,
                    count,
                    rect: [457200, 342900, 8229600, 6172200],
                    font: (300. / count.max(1) as f32).clamp(10., 24.),
                    bold: false,
                    align: "l".into(),
                    anchor: "ctr".into(),
                    inset: [0; 4],
                    fill: None,
                    color: None,
                    geometry: "rect".into(),
                    crop: [0; 4],
                }],
                ..Layers::default()
            },
        }
    }

    pub fn text_slots(&self) -> impl Iterator<Item = (usize, usize)> + '_ {
        self.slots.iter().map(|slot| (slot.id, slot.block))
    }
}

fn related<'a>(links: &'a Links, kind: &str) -> Option<&'a str> {
    links
        .values()
        .find(|link| link.kind == kind)
        .map(|link| link.target.as_str())
}

fn descendant<'a, 'i>(root: Node<'a, 'i>, name: &str) -> Option<Node<'a, 'i>> {
    root.descendants().find(|n| tag(*n) == name)
}

fn rgb(value: &str) -> Option<String> {
    (value.len() == 6 && value.bytes().all(|c| c.is_ascii_hexdigit())).then(|| value.to_owned())
}

#[derive(Default, Clone)]
struct Palette {
    colors: HashMap<String, String>,
    mapping: HashMap<String, String>,
}

impl Palette {
    fn map(&mut self, node: Node<'_, '_>) {
        for attribute in node.attributes() {
            self.mapping
                .insert(attribute.name().into(), attribute.value().into());
        }
    }

    fn color(&self, parent: Node<'_, '_>, placeholder: Option<&str>) -> Option<String> {
        let node = parent
            .children()
            .find(|n| matches!(tag(*n), "srgbClr" | "sysClr" | "schemeClr"))?;
        let value = attr(node, "val")?;
        let color = match tag(node) {
            "srgbClr" => rgb(value)?,
            "sysClr" => rgb(attr(node, "lastClr")?)?,
            _ if value == "phClr" => placeholder?.to_owned(),
            _ => {
                let key = self.mapping.get(value).map(String::as_str).unwrap_or(value);
                self.colors.get(key).cloned().or_else(|| match key {
                    "bg1" | "lt1" => Some("FFFFFF".into()),
                    "tx1" | "dk1" => Some("000000".into()),
                    _ => None,
                })?
            }
        };
        if !node.has_children() {
            return Some(color);
        }
        let mut channels = [0., 0., 0.];
        for (i, channel) in channels.iter_mut().enumerate() {
            *channel = u8::from_str_radix(&color[i * 2..i * 2 + 2], 16).ok()? as f32;
        }
        for adjust in node.children().filter(Node::is_element) {
            let Some(factor) = attr(adjust, "val").and_then(|v| v.parse::<i32>().ok()) else {
                continue;
            };
            let factor = factor as f32 / 100_000.;
            for c in &mut channels {
                *c = match tag(adjust) {
                    "tint" => 255. - (255. - *c) * factor,
                    "shade" | "lumMod" => *c * factor,
                    "lumOff" => *c + 255. * factor,
                    _ => *c,
                };
            }
        }
        let [r, g, b] = channels.map(|c| c.round() as u8);
        Some(format!("{r:02X}{g:02X}{b:02X}"))
    }

    fn fill(
        &self,
        node: Node<'_, '_>,
        links: &Links,
        placeholder: Option<&str>,
    ) -> Option<SlideFill> {
        match tag(node) {
            "solidFill" => {
                let color = self.color(node, placeholder)?;
                let alpha = descendant(node, "alpha")
                    .and_then(|v| attr(v, "val"))
                    .and_then(|v| v.parse::<u32>().ok())
                    .unwrap_or(100_000);
                Some(if alpha < 100_000 {
                    SlideFill::Translucent {
                        color,
                        alpha: alpha as f32 / 100_000.,
                    }
                } else {
                    SlideFill::Solid(color)
                })
            }
            "blipFill" => {
                let id = attr(child(node, "blip")?, "embed")?;
                Some(SlideFill::Image {
                    image: links.get(id)?.target.clone(),
                })
            }
            "gradFill" => {
                let stops: Vec<_> = child(node, "gsLst")?
                    .children()
                    .filter_map(|stop| {
                        let pos = attr(stop, "pos")?.parse::<u32>().ok()?;
                        Some((pos as f32 / 100_000., self.color(stop, placeholder)?))
                    })
                    .collect();
                let angle = child(node, "lin").map(|linear| {
                    attr(linear, "ang")
                        .and_then(|a| a.parse::<i32>().ok())
                        .unwrap_or(0) as f32
                        / 60_000.
                });
                (!stops.is_empty()).then_some(SlideFill::Gradient { angle, stops })
            }
            _ => None,
        }
    }
}

#[derive(Default)]
struct Template {
    palette: Palette,
    background: Option<SlideFill>,
    background_styles: Vec<String>,
    theme_links: Links,
    placeholders: HashMap<String, [i64; 4]>,
    master_shapes: Arc<[SlideShape]>,
    layout_shapes: Arc<[SlideShape]>,
}

impl Template {
    fn load(archive: &mut Archive, layout: &str) -> Result<Self> {
        let mut template = Template::default();
        let layout_links = package::relationships(archive, layout)?;
        if let Some(master) = related(&layout_links, "slideMaster") {
            let links = package::relationships(archive, master).unwrap_or_default();
            if let Some(theme) = related(&links, "theme") {
                // A missing optional theme should not discard the master and its images.
                if let Ok(xml) = package::xml(archive, theme) {
                    if let Ok(doc) = parse(&xml) {
                        template.theme_links =
                            package::relationships(archive, theme).unwrap_or_default();
                        template.read_theme(&doc, &xml);
                    }
                }
            }
            if let Ok(xml) = package::xml(archive, master) {
                if let Ok(doc) = parse(&xml) {
                    template.layer(doc.root_element(), &links, true);
                }
            }
        }
        let xml = package::xml(archive, layout)?;
        template.layer(parse(&xml)?.root_element(), &layout_links, false);
        Ok(template)
    }

    fn read_theme(&mut self, doc: &Document<'_>, xml: &str) {
        let root = doc.root_element();
        if let Some(scheme) = descendant(root, "clrScheme") {
            for name in scheme.children().filter(Node::is_element) {
                if let Some(color) = self.palette.color(name, None) {
                    self.palette.colors.insert(tag(name).into(), color);
                }
            }
        }
        if let Some(styles) = descendant(root, "bgFillStyleLst") {
            self.background_styles = styles
                .children()
                .filter(Node::is_element)
                .map(|n| xml[n.range()].to_owned())
                .collect();
        }
    }

    fn background(
        &self,
        root: Node<'_, '_>,
        links: &Links,
        palette: &Palette,
    ) -> Option<SlideFill> {
        let bg = child(child(root, "cSld")?, "bg")?;
        if let Some(props) = child(bg, "bgPr") {
            return props.children().find_map(|n| palette.fill(n, links, None));
        }
        let reference = child(bg, "bgRef")?;
        let color = palette.color(reference, None);
        let index = attr(reference, "idx")
            .and_then(|v| v.parse::<usize>().ok())
            .and_then(|i| i.checked_sub(1001));
        if let Some(style) = index.and_then(|i| self.background_styles.get(i)) {
            // Theme fragments inherit their DrawingML namespace from the theme root.
            let xml = format!(r#"<root xmlns:a="drawing" xmlns:r="relations">{style}</root>"#);
            if let Ok(doc) = parse(&xml) {
                if let Some(fill) = doc
                    .root_element()
                    .children()
                    .find_map(|n| palette.fill(n, &self.theme_links, color.as_deref()))
                {
                    return Some(fill);
                }
            }
        }
        color.map(SlideFill::Solid)
    }

    fn layer(&mut self, root: Node<'_, '_>, links: &Links, master: bool) {
        if let Some(mapping) = descendant(
            root,
            if master {
                "clrMap"
            } else {
                "overrideClrMapping"
            },
        ) {
            self.palette.map(mapping);
        }
        if let Some(fill) = self.background(root, links, &self.palette) {
            self.background = Some(fill);
        }
        if !shows_master(root) {
            self.master_shapes = Arc::default();
        }
        let mut decorations = Vec::new();
        for node in shapes(root) {
            if let Some(ph) = descendant(node, "ph") {
                let kind = placeholder_kind(ph);
                if let Some(bounds) = rect(node).or_else(|| self.placeholders.get(kind).copied()) {
                    let key = if master {
                        kind
                    } else {
                        attr(ph, "idx").unwrap_or("0")
                    };
                    self.placeholders.insert(key.into(), bounds);
                }
                continue;
            }
            let Some(bounds) = rect(node) else { continue };
            let mut shape = shape(node, bounds, &self.palette, links);
            if let Some(pic) = child(node, "blipFill") {
                shape.fill = self.palette.fill(pic, links, None);
            }
            if shape.fill.is_some() {
                decorations.push(shape);
            }
        }
        if master {
            self.master_shapes = decorations.into();
        } else {
            self.layout_shapes = decorations.into();
        }
    }
}

fn shows_master(root: Node<'_, '_>) -> bool {
    !matches!(attr(root, "showMasterSp"), Some("false" | "0"))
}

fn placeholder_kind<'a>(ph: Node<'a, '_>) -> &'a str {
    match attr(ph, "type").unwrap_or("obj") {
        "ctrTitle" => "title",
        "subTitle" | "obj" => "body",
        other => other,
    }
}

fn shapes<'a, 'i>(root: Node<'a, 'i>) -> impl Iterator<Item = Node<'a, 'i>> {
    root.descendants().filter(|n| {
        matches!(tag(*n), "sp" | "pic" | "graphicFrame" | "cxnSp")
            && n.parent()
                .is_some_and(|p| matches!(tag(p), "spTree" | "grpSp"))
            && !matches!(
                descendant(*n, "cNvPr").and_then(|pr| attr(pr, "hidden")),
                Some("1" | "true")
            )
    })
}

fn rect(node: Node<'_, '_>) -> Option<[i64; 4]> {
    let transform = descendant(node, "xfrm")?;
    let pair = |node, name, x, y| -> Option<[f64; 2]> {
        let p = child(node, name)?;
        Some([
            attr(p, x)?.parse::<i64>().ok()? as f64,
            attr(p, y)?.parse::<i64>().ok()? as f64,
        ])
    };
    let mut pos = pair(transform, "off", "x", "y")?;
    let mut size = pair(transform, "ext", "cx", "cy")?;
    for group in node.ancestors().filter(|p| tag(*p) == "grpSp") {
        let x = child(child(group, "grpSpPr")?, "xfrm")?;
        let offset = pair(x, "off", "x", "y")?;
        let extent = pair(x, "ext", "cx", "cy")?;
        let origin = pair(x, "chOff", "x", "y")?;
        let scale = pair(x, "chExt", "cx", "cy")?;
        for i in 0..2 {
            if scale[i] > 0. {
                let factor = extent[i] / scale[i];
                pos[i] = offset[i] + (pos[i] - origin[i]) * factor;
                size[i] *= factor;
            }
        }
    }
    (size[0] > 0. && size[1] > 0.)
        .then(|| [pos[0], pos[1], size[0], size[1]].map(|v| v.round() as i64))
}

fn shape(node: Node<'_, '_>, rect: [i64; 4], palette: &Palette, links: &Links) -> SlideShape {
    let props = child(node, "spPr");
    let run = descendant(node, "rPr").or_else(|| descendant(node, "defRPr"));
    let body = descendant(node, "bodyPr");
    let title = descendant(node, "ph").is_some_and(|ph| placeholder_kind(ph) == "title");
    let font = run
        .and_then(|r| attr(r, "sz"))
        .and_then(|v| v.parse::<u32>().ok())
        .map(|v| v as f32 / 100.)
        .unwrap_or(if title { 32. } else { 18. });
    let fill = props
        .and_then(|p| p.children().find_map(|n| palette.fill(n, links, None)))
        .or_else(|| {
            if props.is_some_and(|p| child(p, "noFill").is_some()) {
                return None;
            }
            let reference = descendant(node, "fillRef")?;
            if attr(reference, "idx") == Some("0") {
                return None;
            }
            palette.color(reference, None).map(SlideFill::Solid)
        });
    let color = run
        .and_then(|r| child(r, "solidFill"))
        .and_then(|n| palette.color(n, None))
        .or_else(|| descendant(node, "fontRef").and_then(|n| palette.color(n, None)))
        .or_else(|| {
            palette
                .mapping
                .get("tx1")
                .and_then(|key| palette.colors.get(key))
                .cloned()
        });
    SlideShape {
        from: 0,
        count: 0,
        rect,
        font,
        fill,
        color,
        bold: matches!(run.and_then(|r| attr(r, "b")), Some("1" | "true")),
        align: descendant(node, "pPr")
            .and_then(|p| attr(p, "algn"))
            .unwrap_or("l")
            .into(),
        anchor: body.and_then(|b| attr(b, "anchor")).unwrap_or("t").into(),
        inset: [
            ("lIns", 91440),
            ("tIns", 45720),
            ("rIns", 91440),
            ("bIns", 45720),
        ]
        .map(|(k, default)| {
            body.and_then(|b| attr(b, k))
                .and_then(|v| v.parse().ok())
                .unwrap_or(default)
        }),
        geometry: props
            .and_then(|p| child(p, "prstGeom"))
            .and_then(|n| attr(n, "prst"))
            .unwrap_or("rect")
            .into(),
        crop: ["l", "t", "r", "b"].map(|key| {
            descendant(node, "srcRect")
                .and_then(|n| attr(n, key))
                .and_then(|v| v.parse().ok())
                .unwrap_or(0)
        }),
    }
}

#[derive(Default)]
pub(super) struct Templates {
    layouts: HashMap<String, Template>,
    next_id: usize,
}

impl Templates {
    pub(super) fn add_page(
        &mut self,
        book: &mut Publication,
        archive: &mut Archive,
        name: (String, bool),
        doc: &Document<'_>,
        base: &str,
        links: &Links,
        size: [u32; 2],
    ) {
        let root = doc.root_element();
        let layout = related(links, "slideLayout").unwrap_or_default();
        let template = self
            .layouts
            .entry(layout.to_owned())
            .or_insert_with(|| Template::load(archive, layout).unwrap_or_default());
        let mut override_palette;
        let palette = if let Some(mapping) = descendant(root, "overrideClrMapping") {
            override_palette = template.palette.clone();
            override_palette.map(mapping);
            &override_palette
        } else {
            &template.palette
        };
        let background = template
            .background(root, links, palette)
            .or_else(|| template.background.clone());
        let mut slide = Slide {
            size,
            shapes: Layers {
                master: if shows_master(root) {
                    template.master_shapes.clone()
                } else {
                    Arc::default()
                },
                layout: template.layout_shapes.clone(),
                foreground: Vec::new(),
            },
            background,
            part: base.into(),
            slots: Vec::new(),
        };
        let mut blocks = Vec::new();
        let mut fallback_y = 0;
        for node in shapes(root) {
            let bounds = rect(node).or_else(|| {
                let ph = descendant(node, "ph")?;
                template
                    .placeholders
                    .get(attr(ph, "idx").unwrap_or("0"))
                    .or_else(|| template.placeholders.get(placeholder_kind(ph)))
                    .copied()
            });
            let from = blocks.len();
            if let Some(body) = child(node, "txBody") {
                for paragraph in body.children().filter(|p| tag(*p) == "p") {
                    let mut text = String::new();
                    for item in paragraph.descendants().filter(Node::is_element) {
                        match tag(item) {
                            "t" => text.push_str(item.text().unwrap_or_default()),
                            "br" => text.push('\n'),
                            _ => {}
                        }
                    }
                    if descendant(paragraph, "t").is_some()
                        && descendant(paragraph, "fld").is_none()
                        && descendant(paragraph, "br").is_none()
                    {
                        slide.slots.push(TextSlot {
                            id: self.next_id,
                            block: blocks.len(),
                            paragraph: paragraph.range(),
                        });
                        self.next_id += 1;
                    }
                    blocks.push(Block::Text(text));
                }
            } else {
                blocks.extend(book.blocks(node, base, links));
            }
            let count = blocks.len() - from;
            if count == 0 && bounds.is_none() {
                continue;
            }
            let bounds = bounds.unwrap_or_else(|| {
                let height = i64::from(size[1]) / 6;
                let y = fallback_y;
                fallback_y += height;
                [0, y, i64::from(size[0]), height]
            });
            let mut shape = shape(node, bounds, palette, links);
            shape.from = from;
            shape.count = count;
            slide.shapes.foreground.push(shape);
        }
        book.images.extend(slide.fill_images().cloned());
        book.pages.push(Page {
            title: name.0,
            automatic_title: name.1,
            blocks,
            slide: Some(slide),
        });
    }
}

impl OfficeFile {
    pub fn slide_page(&self, page: usize) -> Option<(&Slide, &[Block])> {
        let crate::Document::Publication(book) = &self.doc else {
            return None;
        };
        let page = book.pages.get(page)?;
        Some((page.slide.as_ref()?, &page.blocks))
    }

    // Native archives share the compressed package bytes across independent readers.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn slide_images(
        &self,
        mut ids: Vec<String>,
    ) -> impl Iterator<Item = (String, Result<Vec<u8>>)> + Send + 'static {
        ids.retain(|id| matches!(&self.doc, crate::Document::Publication(book) if book.images.contains(id)));
        let mut archive = self.archive.clone();
        ids.into_iter().map(move |id| {
            let data = package::bytes(&mut archive, &id);
            (id, data)
        })
    }

    pub fn export_slides(&mut self, edits: &WordEdits) -> Result<Vec<u8>> {
        let crate::Document::Publication(book) = &self.doc else {
            return Err("需要演示文稿。".into());
        };
        let mut changed = HashMap::new();
        let mut applied = 0;
        for page in &book.pages {
            let slide = page.slide.as_ref().ok_or("此演示文稿为只读。")?;
            let mut modified = slide
                .slots
                .iter()
                .filter_map(|slot| edits.get(&slot.id).map(|text| (slot, text)))
                .peekable();
            if modified.peek().is_none() {
                continue;
            }
            let xml = package::xml(&mut self.archive, &slide.part)?;
            let doc = parse(&xml)?;
            let mut replacements = Vec::new();
            let mut paragraphs = doc.descendants().filter(|n| tag(*n) == "p");
            for (slot, text) in modified {
                if !package::valid_xml_text(text) {
                    return Err("幻灯片文字包含无效字符。".into());
                }
                let paragraph = paragraphs
                    .find(|p| p.range() == slot.paragraph)
                    .ok_or("找不到幻灯片段落。")?;
                let Block::Text(original) = &page.blocks[slot.block] else {
                    return Err("找不到幻灯片文字。".into());
                };
                replace_text(&xml, paragraph, original, text, &mut replacements);
                applied += 1;
            }
            let output = package::splice(&xml, replacements)?;
            changed.insert(slide.part.clone(), output.into_bytes());
        }
        if applied != edits.len() {
            return Err("找不到幻灯片段落。".into());
        }
        package::replace_parts(&mut self.archive, changed, &[])
    }
}

// Keep the unchanged prefix and suffix in their original formatted runs.
fn replace_text(
    xml: &str,
    paragraph: Node<'_, '_>,
    old: &str,
    new: &str,
    edits: &mut Vec<(usize, usize, String)>,
) {
    let start = old
        .chars()
        .zip(new.chars())
        .take_while(|(x, y)| x == y)
        .map(|(x, _)| x.len_utf8())
        .sum::<usize>();
    let suffix = old[start..]
        .chars()
        .rev()
        .zip(new[start..].chars().rev())
        .take_while(|(x, y)| x == y)
        .map(|(x, _)| x.len_utf8())
        .sum::<usize>();
    let end = old.len() - suffix;
    let mut insert = Some(&new[start..new.len() - suffix]);
    let mut offset = 0;
    for node in paragraph.descendants().filter(|n| tag(*n) == "t") {
        let value = node.text().unwrap_or_default();
        let from = offset;
        offset += value.len();
        if offset < start || (offset == start && end > start) || (from >= end && insert.is_none()) {
            continue;
        }
        let mut replacement = value[..start.saturating_sub(from)].to_owned();
        replacement.push_str(insert.take().unwrap_or_default());
        replacement.push_str(&value[end.saturating_sub(from).min(value.len())..]);
        let escaped = package::escape(&replacement);
        if let Some(text) = node.first_child() {
            edits.push((text.range().start, text.range().end, escaped));
        } else {
            edits.push(package::insert_end(xml, node, escaped));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn deck() -> OfficeFile {
        let parts = [
            (
                "ppt/presentation.xml",
                r#"<presentation xmlns:r="rel"><sldIdLst><sldId r:id="a"/><sldId r:id="b"/></sldIdLst><sldSz cx="12192000" cy="6858000"/></presentation>"#,
            ),
            (
                "ppt/_rels/presentation.xml.rels",
                r#"<rels><rel Id="a" Type="slide" Target="slides/a.xml"/><rel Id="b" Type="slide" Target="slides/b.xml"/></rels>"#,
            ),
            (
                "ppt/slides/_rels/a.xml.rels",
                r#"<rels><rel Id="l" Type="slideLayout" Target="../layouts/base.xml"/></rels>"#,
            ),
            (
                "ppt/slides/_rels/b.xml.rels",
                r#"<rels><rel Id="l" Type="slideLayout" Target="../layouts/base.xml"/></rels>"#,
            ),
            (
                "ppt/layouts/_rels/base.xml.rels",
                r#"<rels><rel Id="m" Type="slideMaster" Target="../master.xml"/></rels>"#,
            ),
            (
                "ppt/_rels/master.xml.rels",
                r#"<rels><rel Id="t" Type="theme" Target="theme.xml"/><rel Id="img" Type="image" Target="media/bg.png"/></rels>"#,
            ),
            (
                "ppt/theme.xml",
                r#"<theme><clrScheme><accent1><srgbClr val="113355"/></accent1><dk1><sysClr val="windowText" lastClr="112233"/></dk1></clrScheme>
                <bgFillStyleLst><gradFill><gsLst><gs pos="0"><schemeClr val="phClr"/></gs><gs pos="100000"><schemeClr val="tx1"/></gs></gsLst><lin ang="5400000"/></gradFill></bgFillStyleLst></theme>"#,
            ),
            (
                "ppt/master.xml",
                r#"<sldMaster><cSld><bg><bgPr><blipFill><blip embed="img"/></blipFill></bgPr></bg><spTree>
                <sp><spPr><xfrm><off x="1" y="2"/><ext cx="3" cy="4"/></xfrm><solidFill><schemeClr val="accent1"/></solidFill></spPr></sp>
                <sp><ph type="title"/><spPr><xfrm><off x="5" y="6"/><ext cx="7" cy="8"/></xfrm></spPr><txBody><p><r><t>Prompt</t></r></p></txBody></sp>
                </spTree></cSld><clrMap tx1="dk1" bg1="accent1"/></sldMaster>"#,
            ),
            ("ppt/media/bg.png", "image"),
            (
                "ppt/layouts/base.xml",
                r#"<sldLayout><cSld><spTree><sp><ph type="ctrTitle" idx="8"/></sp></spTree></cSld></sldLayout>"#,
            ),
            (
                "ppt/slides/a.xml",
                r#"<sld><cSld><spTree><sp><ph idx="8"/><txBody><p><r><rPr b="1"/><t>原来</t></r><r><t>文字</t></r></p><p><r><t/></r></p></txBody></sp></spTree></cSld></sld>"#,
            ),
            (
                "ppt/slides/b.xml",
                r#"<sld showMasterSp="0"><cSld><bg><bgRef idx="1001"><schemeClr val="bg1"/></bgRef></bg><spTree>
                <grpSp><grpSpPr><xfrm><off x="30" y="10"/><ext cx="200" cy="100"/><chOff x="5" y="6"/><chExt cx="100" cy="100"/></xfrm></grpSpPr>
                <sp><spPr><xfrm><off x="10" y="8"/><ext cx="11" cy="12"/></xfrm></spPr><txBody><p><r><t>第2页</t></r></p></txBody></sp></grpSp></spTree></cSld></sld>"#,
            ),
        ];
        let bytes = package::new_package(parts.map(|(name, value)| (name, value.into()))).unwrap();
        OfficeFile::new(bytes, "pptx").unwrap()
    }

    #[test]
    fn resolves_master_media_and_placeholders_and_applies_slide_overrides() {
        let mut file = deck();
        let (first, blocks) = file.slide_page(0).unwrap();
        assert_eq!(first.fill_images().next().unwrap(), "ppt/media/bg.png");
        assert_eq!(
            first.shapes().map(|s| s.rect).collect::<Vec<_>>(),
            [[1, 2, 3, 4], [5, 6, 7, 8]]
        );
        assert_eq!(blocks.len(), 2);
        assert_eq!(file.image("ppt/media/bg.png").unwrap(), b"image");
        let (second, _) = file.slide_page(1).unwrap();
        let Some(SlideFill::Gradient { angle, stops }) = &second.background else {
            panic!("missing theme gradient")
        };
        assert_eq!(*angle, Some(90.));
        assert_eq!(stops, &[(0., "113355".into()), (1., "112233".into())]);
        assert_eq!(
            second.shapes().map(|s| s.rect).collect::<Vec<_>>(),
            [[40, 12, 22, 12]]
        );
    }

    #[test]
    fn exports_only_changed_slides_preserving_runs_and_media() {
        let mut file = deck();
        let second = package::bytes(&mut file.archive, "ppt/slides/b.xml").unwrap();
        let edits = WordEdits::from([(0, "原<&😀字".into()), (1, "填空".into())]);
        let mut saved = OfficeFile::new(file.export_slides(&edits).unwrap(), "pptx").unwrap();
        assert_eq!(
            package::bytes(&mut saved.archive, "ppt/slides/b.xml").unwrap(),
            second
        );
        assert_eq!(saved.image("ppt/media/bg.png").unwrap(), b"image");
        let xml = package::xml(&mut saved.archive, "ppt/slides/a.xml").unwrap();
        assert!(xml.contains(r#"<rPr b="1"/><t>原&lt;&amp;😀</t></r><r><t>字</t>"#));
        assert!(matches!(&saved.slide_page(0).unwrap().1[1],Block::Text(s) if s=="填空"));
        assert!(saved
            .export_slides(&WordEdits::from([(2, "\0".into())]))
            .is_err());
        assert!(saved
            .export_slides(&WordEdits::from([(99, "missing".into())]))
            .is_err());
    }
}
