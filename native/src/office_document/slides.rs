use super::*;
use cpui::{ColorStop, GradientShape, Rect};
use quireloft_office::{PublicationBlock as Source, Slide, SlideFill, SlideShape, WordEdits};

#[derive(Default)]
pub(super) struct View {
    pub(super) editing: bool,
    viewport: (f32, f32),
    start: Option<usize>,
    presenting: bool,
    loading: Option<ImageTask>,
    missing: Vec<String>,
}

struct ImageTask {
    result: Receiver<Images>,
    cancel: std::sync::Arc<AtomicBool>,
}

impl Drop for ImageTask {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Relaxed);
    }
}

impl View {
    pub(super) fn loading_images(&self) -> bool {
        self.loading.is_some()
    }

    pub(super) fn cancel_images(&mut self) {
        self.loading = None;
        self.missing.clear();
    }
}

pub(super) fn blocks(slide: &Slide, source: &[Source], edits: &WordEdits) -> Vec<Block> {
    let mut blocks: Vec<_> = source
        .iter()
        .map(|block| match block {
            Source::Text(text) | Source::Heading(text) => Block::Text(text.clone()),
            Source::Image(id) => Block::Image(id.clone(), tr("文档图片").into(), None),
            Source::Row(cells) => Block::Text(cells.join("    ")),
        })
        .collect();
    for (id, index) in slide.text_slots() {
        if let Some(text) = edits.get(&id) {
            blocks[index] = Block::Text(text.clone());
        }
    }
    // Keep fills in the same per-page image cache as pictures, after the indexed blocks.
    for image in slide.fill_images() {
        blocks.push(Block::Image(image.clone(), String::new(), None));
    }
    blocks
}

impl OfficeDocument {
    pub(super) fn navigate(&mut self, page: usize) -> Result<(), String> {
        if !self.has_slides() {
            return self.load_page(page);
        }
        if self.page == page {
            return Ok(());
        }
        let blocks = self.publication_page(page)?;
        let mut reused = HashMap::new();
        let mut missing = Vec::new();
        for block in &blocks {
            if let Block::Image(id, ..) = block {
                if let Some(image) = self.images.remove(id) {
                    reused.insert(id.clone(), image);
                } else if !reused.contains_key(id) {
                    missing.push(id.clone());
                }
            }
        }
        missing.sort_unstable();
        missing.dedup();
        if let Some(task) = &self.slides.loading {
            task.cancel.store(true, Ordering::Relaxed);
        }
        self.slides.missing = missing;
        self.blocks = blocks;
        self.images = reused;
        self.page = page;
        Ok(())
    }

    // One decode batch per viewer. Rapid page turns replace the pending list, so
    // outstanding work is bounded by one in-flight image and the current slide.
    fn slide_images(&mut self, ui: &Ui<'_>) {
        if let Some(task) = &self.slides.loading {
            match task.result.try_recv() {
                Err(TryRecvError::Empty) => return,
                Ok(images) if !task.cancel.load(Ordering::Relaxed) => self.images.extend(images),
                _ => {}
            }
            self.slides.loading = None;
        }
        if self.slides.missing.is_empty() {
            return;
        }
        let Some(file) = &self.file else { return };
        let mut jobs = file.slide_images(std::mem::take(&mut self.slides.missing));
        let (send, result) = mpsc::channel();
        let cancel = std::sync::Arc::new(AtomicBool::new(false));
        self.slides.loading = Some(ImageTask {
            result,
            cancel: cancel.clone(),
        });
        let wake = ui.waker();
        std::thread::spawn(move || {
            let mut images = HashMap::new();
            while !cancel.load(Ordering::Relaxed) {
                let Some((id, data)) = jobs.next() else { break };
                images.insert(id, data.ok().and_then(page_image));
            }
            if send.send(images).is_ok() {
                wake.wake();
            }
        });
    }

    pub(super) fn slide(&self) -> Option<&Slide> {
        self.file
            .as_ref()?
            .slide_page(self.page)
            .map(|(slide, _)| slide)
    }

    pub(super) fn has_slides(&self) -> bool {
        self.slide().is_some()
    }

    pub(super) fn editable_slides(&self) -> bool {
        self.slide().is_some_and(Slide::editable)
    }

    pub(super) fn slide_controls(&mut self, ui: &mut Ui<'_>) {
        if self.editable_slides()
            && mode_button(
                ui,
                tr("编辑幻灯片文字"),
                IconName::Edit,
                self.slides.editing,
            )
        {
            self.slides.editing = !self.slides.editing;
            ui.request_repaint();
        }
        if ui
            .button(tr("放映"))
            .small()
            .icon(IconName::Play)
            .tooltip(tr("从当前页放映 (Shift+F5) · 从头放映 (F5) · 退出 (Esc)"))
            .clicked()
        {
            self.slides.start = Some(self.page);
            ui.request_repaint();
        }
    }

    pub(super) fn slide_keys(&mut self, ui: &mut Ui<'_>) -> usize {
        if ui.key_pressed(Key::F5) {
            self.slides.start = Some(if ui.input().shift { self.page } else { 0 });
            ui.request_repaint();
        }
        if self.slides.editing {
            self.page
        } else {
            self.slide_destination(ui, false).min(self.pages - 1)
        }
    }

    pub(super) fn slide_preview(&mut self, ui: &mut Ui<'_>, zoom: f32, reveal: bool) {
        self.slide_images(ui);
        ui.row().fill().children(|ui| {
            let panel = (ui.available_width() * 0.32).clamp(170., 360.);
            let (w, h) = self.slides.viewport;
            let (_, viewport) = ui
                .column()
                .fill()
                .overflow_hidden()
                .children_with_response(|ui| {
                    ui.scroll()
                        .both_axes()
                        .fill()
                        .items_center()
                        .justify_center()
                        .children(|ui| {
                            if let Some(slide) = self.slide().filter(|_| w > 0. && h > 0.) {
                                let (width, height) =
                                    fit(slide, (w - 32.).max(1.), (h - 32.).max(1.), zoom);
                                let mark = self
                                    .find
                                    .current_hit()
                                    .filter(|hit| hit.page == self.page)
                                    .map(|hit| Mark {
                                        block: hit.offset.block,
                                        offset: hit.offset.byte,
                                        query: self.find.query(),
                                        reveal,
                                    });
                                draw(ui, slide, &self.blocks, &self.images, width, height, mark);
                            }
                        });
                });
            let size = (viewport.rect().w, viewport.rect().h);
            if size != self.slides.viewport {
                self.slides.viewport = size;
                ui.request_repaint();
            }
            if self.slides.editing {
                self.slide_editor(ui, panel);
            }
        });
    }

    fn slide_editor(&mut self, ui: &mut Ui<'_>, width: f32) {
        let Some((slide, source)) = self
            .file
            .as_ref()
            .and_then(|file| file.slide_page(self.page))
        else {
            return;
        };
        ui.key(("slide-editor", self.page), |ui| {
            let surface = ui.theme().surface;
            ui.column()
                .w(width)
                .h_fill()
                .p(10)
                .gap(8)
                .bg(surface)
                .children(|ui| {
                    ui.row().w_fill().items_center().children(|ui| {
                        ui.text(tr("编辑幻灯片文字")).w_fill().font_semibold();
                        if ui.button(tr("完成")).small().ghost().clicked() {
                            self.slides.editing = false;
                            ui.request_repaint();
                        }
                    });
                    ui.scroll().fill().gap(8).children(|ui| {
                        if slide.text_slots().next().is_none() {
                            ui.text(tr("本页没有可编辑的文字")).muted();
                        }
                        for (id, index) in slide.text_slots() {
                            let Source::Text(original) = &source[index] else {
                                continue;
                            };
                            let Block::Text(text) = &mut self.blocks[index] else {
                                continue;
                            };
                            let rows = text.lines().count().clamp(2, 5) as u32;
                            let label = localized!("段落 {}", "Paragraph {}", "段落 {}", index + 1);
                            let changed = ui.key(id, |ui| {
                                ui.textarea(text)
                                    .w_fill()
                                    .multiline(rows)
                                    .aria_label(&label)
                                    .changed()
                            });
                            if changed {
                                if text == original {
                                    self.edits.text.remove(&id);
                                } else {
                                    self.edits.text.insert(id, text.clone());
                                }
                                self.find.invalidate();
                                ui.request_repaint();
                            }
                        }
                    });
                });
        });
    }

    fn slide_destination(&self, ui: &Ui<'_>, presenting: bool) -> usize {
        let pressed = |key| {
            if presenting {
                ui.input().keys.contains(&key)
            } else {
                ui.key_pressed(key)
            }
        };
        if pressed(Key::Home) {
            0
        } else if pressed(Key::End) {
            self.pages - 1
        } else if pressed(Key::PageUp)
            || pressed(Key::Left)
            || pressed(Key::Up)
            || (presenting && pressed(Key::Backspace))
        {
            self.page.saturating_sub(1)
        } else if pressed(Key::PageDown)
            || pressed(Key::Right)
            || pressed(Key::Down)
            || (presenting && (pressed(Key::Space) || pressed(Key::Enter) || ui.input().pressed))
        {
            self.page + 1
        } else {
            self.page
        }
    }

    pub fn slideshow(&mut self, ui: &mut Ui<'_>) -> bool {
        let page = if let Some(start) = self.slides.start.take() {
            self.slides.presenting = true;
            ui.set_fullscreen(true);
            start
        } else if self.slides.presenting {
            self.slide_destination(ui, true)
        } else {
            return false;
        };
        let exit = page >= self.pages || ui.input().keys.contains(&Key::Escape);
        if !exit {
            self.error = self.navigate(page).err().unwrap_or_default();
        }
        if exit || !self.error.is_empty() {
            self.slides.presenting = false;
            ui.set_fullscreen(false);
            ui.request_repaint();
            return true;
        }
        self.slide_images(ui);
        ui.column()
            .fill()
            .center()
            .bg(Color::hex(0))
            .children(|ui| {
                if let Some(slide) = self.slide() {
                    let (w, h) = ui.window_size();
                    let (width, height) = fit(slide, w, h, 1.);
                    draw(ui, slide, &self.blocks, &self.images, width, height, None);
                }
            });
        true
    }
}

fn fit(slide: &Slide, w: f32, h: f32, zoom: f32) -> (f32, f32) {
    let [sw, sh] = slide.size.map(|n| n as f32);
    let scale = (w / sw).min(h / sh) * zoom;
    (sw * scale, sh * scale)
}

type Images = HashMap<String, Option<PageImage>>;

pub(super) fn draw(
    ui: &mut Ui<'_>,
    slide: &Slide,
    blocks: &[Block],
    images: &Images,
    width: f32,
    height: f32,
    mark: Option<Mark<'_>>,
) {
    let scale = width / slide.size[0] as f32;
    let mut text_index = 0;
    ui.stack()
        .w(width)
        .h(height)
        .bg(Color::hex(0xffffff))
        .overflow_hidden()
        .children(|ui| {
            if let Some(background) = &slide.background {
                fill(ui, background, images, width, height, 0.);
            }
            for shape in slide.shapes() {
                let [x, y, w, h] = shape.rect.map(|v| v as f32 * scale);
                let content = &blocks[shape.from..shape.from + shape.count];
                ui.stack()
                    .w(w)
                    .h(h)
                    .self_start()
                    .justify_self_start()
                    .offset(x, y)
                    .children(|ui| {
                        if let Some(background) = &shape.fill {
                            let radius = match shape.geometry.as_str() {
                                "ellipse" => w.min(h) / 2.,
                                "roundRect" => w.min(h) / 6.,
                                _ => 0.,
                            };
                            fill(ui, background, images, w, h, radius);
                        }
                        for block in content {
                            if let Block::Image(id, ..) = block {
                                image(ui, images, id, w, h, shape.crop);
                            }
                        }
                        if content.iter().any(|b| matches!(b, Block::Text(_))) {
                            let [left, top, right, bottom] = shape.inset.map(|v| v as f32 * scale);
                            let line_width = (w - left - right).max(1.);
                            let container = ui
                                .column()
                                .w(line_width)
                                .min_h((h - top - bottom).max(1.))
                                .offset(left, top)
                                .self_start()
                                .justify_self_start();
                            let container = match shape.anchor.as_str() {
                                "ctr" => container.justify_center(),
                                "b" => container.justify_end(),
                                _ => container,
                            };
                            container.children(|ui| {
                                for block in content {
                                    if let Block::Text(text) = block {
                                        let hit = mark.filter(|m| m.block == text_index);
                                        text_index += 1;
                                        paragraph(ui, shape, text, line_width, scale, hit);
                                    }
                                }
                            });
                        }
                    });
            }
        });
}

fn paragraph(
    ui: &mut Ui<'_>,
    shape: &SlideShape,
    text: &str,
    width: f32,
    scale: f32,
    mark: Option<Mark<'_>>,
) {
    let mut font = Font::ui((shape.font * 12700. * scale).clamp(1., 540.));
    if shape.bold {
        font = font.bold();
    }
    let runs = [word_editor::Run {
        text,
        position: None,
        font,
        color: shape
            .color
            .as_deref()
            .and_then(parse_color)
            .unwrap_or(Color::hex(0)),
        underline: false,
        strike: false,
    }];
    let align = match shape.align.as_str() {
        "ctr" => word_editor::Alignment::Center,
        "r" => word_editor::Alignment::Right,
        "just" => word_editor::Alignment::Justify,
        _ => word_editor::Alignment::Left,
    };
    let fonts = ui.font_system().clone();
    let layout = word_editor::Paragraph::new(&fonts, &runs, width, align);
    let canvas = ui
        .canvas(width, layout.height)
        .aria_label(text)
        .paint(|painter| {
            layout.paint(
                painter,
                &fonts,
                |_, _| None,
                mark.map(|m| m.offset..m.offset + m.query.len()),
            );
        });
    if mark.is_some_and(|m| m.reveal) {
        ui.scroll_into_view(&canvas);
    }
}

fn fill(ui: &mut Ui<'_>, fill: &SlideFill, images: &Images, w: f32, h: f32, radius: f32) {
    let rect = Rect::new(0., 0., w, h);
    match fill {
        SlideFill::Solid(color) => {
            if let Some(color) = parse_color(color) {
                ui.canvas(w, h).paint(|p| p.rounded(rect, radius, color));
            }
        }
        SlideFill::Translucent { color, alpha } => {
            if let Some(color) = parse_color(color) {
                ui.canvas(w, h)
                    .paint(|p| p.rounded(rect, radius, color.alpha(*alpha)));
            }
        }
        SlideFill::Gradient { angle, stops } => {
            let stops: Vec<_> = stops
                .iter()
                .filter_map(|(at, color)| Some(ColorStop::new(parse_color(color)?, *at)))
                .collect();
            let shape = angle.map_or(GradientShape::Radial, |deg| {
                GradientShape::Linear(deg + 90.)
            });
            ui.canvas(w, h)
                .paint(|p| p.fill_gradient(rect, radius, shape, &stops));
        }
        SlideFill::Image { image: id } => image(ui, images, id, w, h, [0; 4]),
    }
}

fn image(ui: &mut Ui<'_>, images: &Images, id: &str, w: f32, h: f32, crop: [i32; 4]) {
    let Some(Some(image)) = images.get(id) else {
        return;
    };
    let [l, t, r, b] = crop.map(|v| v as f32 / 100_000.);
    let width = w / (1. - l - r).clamp(0.05, 20.);
    let height = h / (1. - t - b).clamp(0.05, 20.);
    ui.stack().w(w).h(h).overflow_hidden().children(|ui| {
        ui.stack()
            .w(width)
            .h(height)
            .offset(-l * width, -t * height)
            .self_start()
            .justify_self_start()
            .children(|ui| {
                ui.image(&image.bitmap)
                    .size(width, height)
                    .alt(tr("文档图片"));
            });
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Viewer(OfficeDocument, PathBuf, FileVersion);
    impl cpui::App for Viewer {
        fn ui(&mut self, ui: &mut Ui<'_>) {
            if !self.0.slideshow(ui) {
                ui.column().fill().children(|ui| {
                    ui.row().w_fill().children(|ui| self.0.view_controls(ui));
                    self.0.show(ui, &self.1, &self.2, false, 1., true);
                });
            }
        }
    }

    fn presentation(path: &Path, count: usize) -> Viewer {
        use image::ImageEncoder;
        use std::io::Write;
        let mut zip = zip::ZipWriter::new(fs::File::create(path).unwrap());
        let mut add = |name: &str, value: &[u8]| {
            zip.start_file(name, zip::write::SimpleFileOptions::default())
                .unwrap();
            zip.write_all(value).unwrap();
        };
        let mut png = Vec::new();
        image::codecs::png::PngEncoder::new(&mut png)
            .write_image(&[0x14, 0x52, 0x9e], 1, 1, image::ExtendedColorType::Rgb8)
            .unwrap();
        add("ppt/media/bg.png", &png);
        let mut ids = String::new();
        let mut links = String::new();
        for index in 0..count {
            ids.push_str(&format!(r#"<sldId r:id="id{index}"/>"#));
            links.push_str(&format!(
                r#"<rel Id="id{index}" Type="slide" Target="slides/{index}.xml"/>"#
            ));
            let bg = if index + 1 == count {
                r#"<solidFill><srgbClr val="AABBCC"/></solidFill>"#
            } else {
                r#"<blipFill><blip embed="img"/></blipFill>"#
            };
            add(&format!("ppt/slides/{index}.xml"),format!(r#"<sld><cSld><bg><bgPr>{bg}</bgPr></bg><spTree><sp><spPr><xfrm><off x="0" y="0"/><ext cx="3000000" cy="800000"/></xfrm></spPr><txBody><p><r><t>Slide {index}</t></r></p></txBody></sp></spTree></cSld></sld>"#).as_bytes());
            add(
                &format!("ppt/slides/_rels/{index}.xml.rels"),
                br#"<rels><rel Id="img" Type="image" Target="../media/bg.png"/></rels>"#,
            );
        }
        add(
            "ppt/presentation.xml",
            format!(r#"<presentation xmlns:r="rel"><sldIdLst>{ids}</sldIdLst></presentation>"#)
                .as_bytes(),
        );
        add(
            "ppt/_rels/presentation.xml.rels",
            format!("<rels>{links}</rels>").as_bytes(),
        );
        zip.finish().unwrap();
        Viewer(
            OfficeDocument::open(path, "pptx").unwrap(),
            path.to_owned(),
            FileVersion::read(path).unwrap(),
        )
    }

    #[test]
    fn preview_and_slideshow_use_background_and_reuse_shared_images() {
        let dir = tempfile::tempdir().unwrap();
        let mut app = presentation(&dir.path().join("deck.pptx"), 3);
        let mut surface = cpui::Offscreen::new(640., 480., 1.).unwrap();
        let mut ctx = cpui::Context::new(cpui::Theme::light());
        let center =
            |surface: &cpui::Offscreen| surface.snapshot().pixels[240 * 640 + 320] & 0xffffff;
        for _ in 0..4 {
            ctx.frame(&mut surface, &mut app);
        }
        assert_eq!(center(&surface), 0x14529e);
        ctx.input.keys.push(Key::F5);
        let start = ctx.frame(&mut surface, &mut app).fullscreen;
        let next = ctx.frame(&mut surface, &mut app).fullscreen;
        assert_eq!(start.or(next), Some(true));
        ctx.input.keys.push(Key::Space);
        ctx.frame(&mut surface, &mut app);
        assert_eq!(app.0.current_page(), 1);
        assert!(app.0.slides.loading.is_none());
        assert_eq!(center(&surface), 0x14529e);
        ctx.input.keys.push(Key::Right);
        ctx.frame(&mut surface, &mut app);
        assert!(app.0.images.is_empty());
        assert_eq!(center(&surface), 0xaabbcc);
        ctx.input.keys.push(Key::Escape);
        assert_eq!(ctx.frame(&mut surface, &mut app).fullscreen, Some(false));
        assert_eq!(app.0.current_page(), 2);
        ctx.input.keys.push(Key::Left);
        ctx.frame(&mut surface, &mut app);
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(3);
        while app.0.slides.loading.is_some() {
            assert!(std::time::Instant::now() < deadline);
            ctx.frame(&mut surface, &mut app);
        }
        assert_eq!(center(&surface), 0x14529e);
    }

    #[test]
    fn slide_drafts_follow_pages_and_save_to_a_copy() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("deck.pptx");
        let Viewer(mut doc, _, mut version) = presentation(&path, 3);
        assert!(doc.can_save());
        let mut draft = WordChanges::default();
        draft.text.insert(1, "更新 & 保存 <>".into());
        doc.restore(&draft).unwrap();
        let result = doc.scan("更新", &AtomicBool::new(false)).unwrap();
        assert_eq!(Find::default().accept(Ok(result), true).unwrap().page, 1);
        doc.restore_page(1).unwrap();
        let copy = dir.path().join("copy.pptx");
        doc.save(
            SaveTarget {
                source: &path,
                destination: Some(&copy),
            },
            &mut version,
        )
        .unwrap();
        assert!(!doc.dirty());
        assert_eq!(doc.current_page(), 1);
        for (file, expected) in [(copy, "更新 & 保存 <>"), (path, "Slide 1")] {
            let mut saved = OfficeDocument::open(&file, "pptx").unwrap();
            saved.restore_page(1).unwrap();
            assert!(matches!(&saved.blocks[0],Block::Text(t) if t==expected));
        }
    }

    #[test]
    fn typing_in_the_slide_panel_updates_the_preview_and_draft() {
        let dir = tempfile::tempdir().unwrap();
        let mut app = presentation(&dir.path().join("deck.pptx"), 2);
        app.0.slides.editing = true;
        let mut surface = cpui::Offscreen::new(800., 480., 1.).unwrap();
        let mut ctx = cpui::Context::new(cpui::Theme::light());
        for _ in 0..4 {
            ctx.frame(&mut surface, &mut app);
        }
        ctx.input.pointer = Some((655., 125.));
        ctx.input.pressed = true;
        ctx.input.down = true;
        ctx.frame(&mut surface, &mut app);
        ctx.input.released = true;
        ctx.input.down = false;
        ctx.frame(&mut surface, &mut app);
        ctx.input.keys.push(Key::SelectAll);
        ctx.frame(&mut surface, &mut app);
        ctx.input.text.push_str("修改");
        ctx.frame(&mut surface, &mut app);
        assert!(app.0.dirty());
        assert_eq!(app.0.draft().text.get(&0).unwrap(), "修改");
        assert!(matches!(&app.0.blocks[0],Block::Text(s) if s=="修改"));
    }
}
