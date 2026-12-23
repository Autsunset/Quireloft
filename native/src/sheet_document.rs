use crate::cell_editor::{self, CellEditor, Finish};
use crate::document_controls::mode_button;
use crate::files::{FileVersion, SaveTarget};
use crate::grid::{CellInput, Content, Grid};
use crate::locale::{localized, tr};
use crate::session::WorkbookEdits;
use crate::text_find::Find;
use crate::workbook::{cell_label, column_label, Position, Range, RestoredBook, Workbook};
use cpui::{Color, Frame, IconName, Key, Rect, Shortcut, Ui};
use quireloft_office::Format;
use std::path::Path;
use std::sync::mpsc::{self, Receiver, TryRecvError};

pub struct SheetDocument {
    book: Workbook,
    grid: Grid,
    editor: CellEditor,
    input: String,
    original: String,
    grouped: bool,
    format: Format,
    find: Find<Position>,
    focus_find_on_reload: bool,
    loading: Option<Receiver<Result<RestoredBook, String>>>,
    load_error: String,
    switching: bool,
}

impl SheetDocument {
    pub fn open(path: &Path, extension: &str) -> Result<Self, String> {
        let book = Workbook::open(path, extension)?;
        let mut document = Self {
            book,
            grid: Grid::default(),
            editor: CellEditor::default(),
            input: String::new(),
            original: String::new(),
            grouped: false,
            format: Format::default(),
            find: Find::default(),
            focus_find_on_reload: false,
            loading: None,
            load_error: String::new(),
            switching: false,
        };
        document.load_input((1, 1))?;
        Ok(document)
    }

    pub fn dirty(&self) -> bool {
        self.input != self.original || self.book.dirty()
    }

    pub fn can_save(&self) -> bool {
        self.book.loaded()
    }

    pub fn conversion_extension(&self) -> Option<&'static str> {
        self.book.conversion_extension()
    }

    pub fn loaded(&self) -> bool {
        self.book.loaded()
    }

    pub fn release_hidden(&mut self, version: &FileVersion) -> bool {
        self.poll_reload();
        let freed = self.book.release_hidden(version);
        if freed {
            self.find.invalidate();
        }
        freed
    }

    fn poll_reload(&mut self) {
        let Some(loading) = &self.loading else { return };
        let result = match loading.try_recv() {
            Ok(result) => result,
            Err(TryRecvError::Empty) => return,
            Err(TryRecvError::Disconnected) => Err(tr("工作簿恢复任务已中断。").into()),
        };
        self.loading = None;
        match result {
            Ok(restored) => {
                self.book.install(restored);
                let switching = std::mem::take(&mut self.switching);
                if switching {
                    if let Err(error) = self.load_input(self.grid.active) {
                        self.load_error = error;
                    }
                }
                let cols = self.grid.workbook_size(self.book.dimensions).1;
                self.grid.reveal_cell(self.grid.active, cols);
            }
            Err(error) => self.load_error = error,
        }
    }

    fn reload_view(&mut self, ui: &mut Ui<'_>, version: &FileVersion) {
        let retry = ui.column().fill().center().gap(8).children(|ui| {
            if self.load_error.is_empty() {
                ui.text(tr("正在恢复工作簿…")).muted();
                false
            } else {
                ui.text(&self.load_error).muted();
                ui.button(tr("重试")).outline().clicked()
            }
        });
        if self.loading.is_none() && (self.load_error.is_empty() || retry) {
            self.start_reload(ui, version);
        }
    }

    fn start_reload(&mut self, ui: &mut Ui<'_>, version: &FileVersion) {
        let read = self.book.reload(version, self.grid.active);
        let (send, receive) = mpsc::channel();
        let wake = ui.waker();
        self.loading = Some(receive);
        self.load_error.clear();
        ui.request_repaint();
        std::thread::spawn(move || {
            if send.send(read()).is_ok() {
                wake.wake();
            }
        });
    }

    fn switch_sheet(&mut self, ui: &mut Ui<'_>, version: &FileVersion, sheet: usize) {
        self.book.switch_sheet(sheet);
        self.grid = Grid::default();
        self.editor.close();
        self.input.clear();
        self.original.clear();
        self.grouped = false;
        self.switching = true;
        self.find.invalidate();
        self.start_reload(ui, version);
    }

    pub fn draft(&self) -> WorkbookEdits {
        let mut edits = self.book.draft();
        if !self.grouped && self.input != self.original {
            edits
                .cells
                .entry(self.book.sheet)
                .or_default()
                .insert(cell_label(self.grid.active), self.input.clone());
        }
        edits
    }

    pub fn prepare_print(&self, version: FileVersion, title: String) -> crate::print::Prepare {
        self.book.prepare_print(version, title, self.draft())
    }

    pub fn restore(&mut self, edits: &WorkbookEdits) -> Result<(), String> {
        if !self.can_save() {
            return Err(tr("工作簿预览正在恢复。").into());
        }
        self.find.invalidate();
        self.book.restore(edits);
        self.load_input(self.grid.active)
    }

    fn load_input(&mut self, point: Position) -> Result<(), String> {
        let (bounds, text, grouped) = self.book.edit_target(point)?;
        self.editor.close();
        self.grid.active = bounds.first;
        self.grid.select(bounds);
        self.input.clone_from(&text);
        self.original = text;
        self.grouped = grouped;
        self.format = self.book.effective_format(bounds.first)?;
        Ok(())
    }

    fn apply_edit(&mut self) {
        self.editor.close();
        if !self.grouped && self.input != self.original {
            self.book.edit(self.grid.active, self.input.clone());
            self.original.clone_from(&self.input);
            self.find.invalidate();
        }
    }

    pub fn save(
        &mut self,
        target: SaveTarget<'_>,
        version: &mut FileVersion,
    ) -> Result<(), String> {
        self.apply_edit();
        self.find.invalidate();
        self.book.save(target, version)
    }

    fn change_format(&mut self, patch: &Format) -> Result<(), String> {
        self.apply_edit();
        self.book.format(self.grid.selection, patch)?;
        self.format = self.book.effective_format(self.grid.active)?;
        self.find.invalidate();
        Ok(())
    }

    fn history(
        &mut self,
        ui: &mut Ui<'_>,
        version: &FileVersion,
        undo: bool,
    ) -> Result<(), String> {
        if undo {
            self.apply_edit();
        } else if self.input != self.original {
            return Ok(());
        }
        let sheet = if undo {
            self.book.undo()
        } else {
            self.book.redo()
        };
        if let Some(sheet) = sheet {
            self.find.invalidate();
            if sheet != self.book.sheet {
                self.switch_sheet(ui, version, sheet);
                return Ok(());
            }
            let selection = self.grid.selection;
            self.load_input(self.grid.active)?;
            self.grid.selection = selection.union(self.grid.selection);
        }
        Ok(())
    }

    fn find_toolbar(
        &mut self,
        ui: &mut Ui<'_>,
        version: &FileVersion,
        shortcut: bool,
    ) -> Result<bool, String> {
        let direction = self
            .find
            .controls_with_label(ui, shortcut, tr("查找当前工作表"));
        let mut hit = self.find.poll();
        if let Some(forward) = direction {
            self.apply_edit();
            if self.find.needs_search() {
                hit = None;
                self.find.start(ui, forward, self.book.search_job(version));
                ui.request_repaint();
            } else {
                hit = self.find.step(forward);
            }
        }
        self.find.location_summary(ui, |hit| cell_label(hit.offset));
        let Some(hit) = hit.filter(|hit| hit.page == self.book.sheet) else {
            return Ok(false);
        };
        // The editor may have received changes while the worker was running.
        if self.input != self.original {
            self.find.invalidate();
            return Ok(false);
        }
        if let Err(error) = version.check(self.book.path()) {
            self.find.invalidate();
            return Err(error);
        }
        self.load_input(hit.offset)?;
        self.grid.reveal_cell(
            self.grid.active,
            self.grid.workbook_size(self.book.dimensions).1,
        );
        ui.request_repaint();
        Ok(true)
    }

    fn edit_toolbar(&mut self, ui: &mut Ui<'_>, version: &FileVersion) -> Result<(), String> {
        let mut patch = Format::default();
        let active = &self.format;
        let mut history = None;
        ui.flow().w_fill().px(16).py(4).gap(6).children(|ui| {
            if ui
                .button(tr("撤销"))
                .ghost()
                .small()
                .icon(IconName::Undo)
                .icon_only()
                .tooltip(tr("撤销"))
                .disabled(!self.book.can_undo() && self.input == self.original)
                .clicked()
            {
                history = Some(true);
            }
            if ui
                .button(tr("重做"))
                .ghost()
                .small()
                .icon(IconName::Redo)
                .icon_only()
                .tooltip(tr("重做"))
                .disabled(!self.book.can_redo() || self.input != self.original)
                .clicked()
            {
                history = Some(false);
            }
            let bold = active.bold.unwrap_or(false);
            let italic = active.italic.unwrap_or(false);
            let underline = active.underline.unwrap_or(false);
            if mode_button(ui, tr("加粗"), IconName::Bold, bold) {
                patch.bold = Some(!bold);
            }
            if mode_button(ui, tr("斜体"), IconName::Italic, italic) {
                patch.italic = Some(!italic);
            }
            if mode_button(ui, tr("下划线"), IconName::Underline, underline) {
                patch.underline = Some(!underline);
            }

            let prior_align = active.align.as_deref().unwrap_or("general");
            let mut align = prior_align;
            let alignments = [
                ("general", tr("自动对齐")),
                ("left", tr("左对齐")),
                ("center", tr("居中")),
                ("right", tr("右对齐")),
            ];
            if ui
                .select(&mut align, &alignments)
                .w(104)
                .aria_label(tr("单元格对齐"))
                .changed()
            {
                patch.align = Some(align.to_owned());
            }
            let mut number = active.number.unwrap_or(0);
            let numbers = [
                (0, tr("常规")),
                (2, tr("两位小数")),
                (9, tr("百分比")),
                (10, tr("百分比（两位）")),
                (14, tr("日期")),
            ];
            if ui
                .select(&mut number, &numbers)
                .w(132)
                .aria_label(tr("数字格式"))
                .changed()
            {
                patch.number = Some(number);
            }
            let mut size = active.size.unwrap_or(11.).clamp(1., 400.);
            if ui
                .number_input(&mut size, 1. ..=400.)
                .w(72)
                .step(0.5)
                .decimals(1)
                .aria_label(tr("字号（磅）"))
                .changed()
            {
                patch.size = Some((size * 2.).round() / 2.);
            }
            let mut family = active.font.as_deref().unwrap_or("");
            let mut fonts = vec![
                ("", tr("字体")),
                ("Calibri", "Calibri"),
                ("Arial", "Arial"),
                ("Times New Roman", "Times New Roman"),
                ("Consolas", "Consolas"),
                ("宋体", "宋体"),
                ("微软雅黑", "微软雅黑"),
                ("等线", "等线"),
                ("黑体", "黑体"),
                ("楷体", "楷体"),
                ("仿宋", "仿宋"),
            ];
            if !fonts.iter().any(|(name, _)| *name == family) {
                fonts.push((family, family));
            }
            if ui
                .select(&mut family, &fonts)
                .w(112)
                .aria_label(tr("单元格字体"))
                .changed()
                && !family.is_empty()
            {
                patch.font = Some(family.to_owned());
            }
            for (label, original, default, destination) in [
                (tr("字色"), &active.color, 0x000000, &mut patch.color),
                (tr("填充"), &active.fill, 0xffffff, &mut patch.fill),
            ] {
                let mut color = Color::hex(
                    original
                        .as_ref()
                        .and_then(|hex| u32::from_str_radix(hex, 16).ok())
                        .unwrap_or(default),
                );
                ui.text(label).muted();
                if ui.color_picker(&mut color).aria_label(label).changed() {
                    let [r, g, b] = [color.r, color.g, color.b]
                        .map(|component| (component * 255.).round() as u8);
                    *destination = Some(format!("{r:02X}{g:02X}{b:02X}"));
                }
            }
        });
        if let Some(undo) = history {
            self.history(ui, version, undo)?;
        } else if patch != Format::default() {
            self.change_format(&patch)?;
        }
        Ok(())
    }

    pub fn copy(&mut self, ui: &mut Ui<'_>) -> Result<String, String> {
        if !self.loaded() {
            return Err(tr("工作簿预览正在恢复。").into());
        }
        self.apply_edit();
        let range = self.grid.selection;
        ui.copy_text(self.book.copy(range)?);
        Ok(localized!(
            "已复制 {}",
            "Copied {}",
            "已複製 {}",
            range_label(range)
        ))
    }

    pub fn ui(
        &mut self,
        ui: &mut Ui<'_>,
        tag: u32,
        version: &FileVersion,
        status: &mut String,
        find_shortcut: bool,
        zoom: f32,
    ) -> Result<(), String> {
        self.poll_reload();
        self.grid.set_zoom(zoom);
        if let Some(finish) = self.editor.finish(ui) {
            match finish {
                Finish::Cancel => self.input.clone_from(&self.original),
                Finish::Commit => self.apply_edit(),
                Finish::Move(row, col) => {
                    self.apply_edit();
                    let bounds = self.book.cell_bounds(self.grid.active)?;
                    let origin = (
                        if row > 0 {
                            bounds.last.0
                        } else {
                            bounds.first.0
                        },
                        if col > 0 {
                            bounds.last.1
                        } else {
                            bounds.first.1
                        },
                    );
                    let target = self.grid.step(
                        origin,
                        (row, col),
                        self.grid.workbook_size(self.book.dimensions),
                    );
                    self.load_input(target)?;
                }
            }
            ui.request_repaint();
        }
        let mut sheet = self.book.sheet;
        let options = &self.book.visible_sheets;
        let available = (ui.available_width() - 170.0).max(0.0);
        let loading = self.loading.is_some();
        ui.row().w_fill().px(12).py(6).gap(6).children(|ui| {
            ui.text(tr("工作表")).muted();
            let mut slots = options.len();
            if options.len() as f32 * 112.0 > available {
                ui.select(&mut sheet, options)
                    .w(available.clamp(96.0, 180.0))
                    .disabled(loading);
                slots = ((available - 186.0) / 112.0) as usize;
            }
            let current = options.partition_point(|(index, _)| *index < sheet);
            let start = current.saturating_sub(slots / 2).min(options.len() - slots);
            for (index, name) in &options[start..start + slots] {
                let active = *index == sheet;
                let theme = ui.theme();
                let tab = ui.stack().w(106).h(28).rounded(5);
                let tab = if active { tab.bg(theme.selection) } else { tab };
                let clicked = tab.children(|ui| {
                    let hit = ui
                        .button("")
                        .small()
                        .ghost()
                        .w_fill()
                        .aria_label(name)
                        .tooltip(name)
                        .disabled(loading)
                        .response();
                    ui.row().w_fill().h(28).px(8).children(|ui| {
                        ui.text(name).text_sm().w_fill().truncate();
                    });
                    hit.clicked()
                });
                if clicked {
                    sheet = *index;
                }
            }
            ui.text(range_label(self.grid.selection)).muted();
        });
        if sheet != self.book.sheet {
            self.apply_edit();
            self.switch_sheet(ui, version, sheet);
        }
        if !self.loaded() {
            self.focus_find_on_reload |= find_shortcut;
            self.reload_view(ui, version);
            return Ok(());
        }
        if self.can_save() {
            self.edit_toolbar(ui, version)?;
            if !self.loaded() {
                self.reload_view(ui, version);
                return Ok(());
            }
        }
        let focus = find_shortcut || std::mem::take(&mut self.focus_find_on_reload);
        match self.find_toolbar(ui, version, focus) {
            Ok(true) => status.clear(),
            Ok(false) => {}
            Err(error) => *status = error,
        }
        let dimensions = self.grid.workbook_size(self.book.dimensions);
        let revision = self.book.revision();
        let mut grid_error = None;
        let label = localized!(
            "单元格 {} 内容或公式",
            "Cell {} value or formula",
            "單元格 {} 內容或公式",
            cell_label(self.grid.active)
        );
        let editor = if self.editor.open() {
            Some(CellInput {
                editor: &mut self.editor,
                bounds: self.book.cell_bounds(self.grid.active)?,
                value: &mut self.input,
                label: &label,
            })
        } else {
            None
        };
        let (grid, clicked, double_click) = ui.key(self.book.sheet, |ui| {
            self.grid
                .show(ui, tag, dimensions, revision, editor, |point| {
                    self.book.cell_bounds(point).unwrap_or_else(|error| {
                        grid_error.get_or_insert(error);
                        Range::between(point, point)
                    })
                })
        });
        if let Some(error) = grid_error {
            return Err(error);
        }
        if let Some(point) = clicked {
            self.apply_edit();
            self.load_input(point)?;
        }
        self.editor.focus_grid(ui, &grid);
        if !self.editor.open() {
            if let Some(replacement) = cell_editor::activation(ui, &grid, double_click) {
                if self.grouped {
                    *status = tr("该单元格属于数组公式或数据表，不能单独编辑。").into();
                } else {
                    if let Some(value) = replacement {
                        self.input = value;
                    }
                    self.editor.start();
                    self.grid.reveal_cell(self.grid.active, dimensions.1);
                    ui.request_repaint();
                }
            }
        }
        if grid.focused() && ui.key_pressed_on(&grid, Key::Copy) {
            *status = self.copy(ui)?;
        }
        if grid.focused() && self.can_save() {
            let key = Shortcut::command;
            if ui.shortcut_pressed(key('z')) {
                self.history(ui, version, true)?;
            } else if ui.shortcut_pressed(key('y')) || ui.shortcut_pressed(key('z').shift()) {
                self.history(ui, version, false)?;
            } else if let Some(pasted) = ui.ime_on(&grid).filter(|ime| ime.pasted()) {
                if !pasted.text().is_empty() {
                    let text = pasted.text().to_owned();
                    self.apply_edit();
                    let count = self.book.paste(self.grid.selection.first, &text)?;
                    let selection = self.grid.selection;
                    self.load_input(self.grid.active)?;
                    self.grid.selection = selection;
                    self.find.invalidate();
                    *status = localized!(
                        "已粘贴 {count} 个单元格。",
                        "Pasted {count} cells.",
                        "已粘貼 {count} 個單元格。"
                    );
                }
            } else if ui.key_pressed_on(&grid, Key::Delete)
                || ui.key_pressed_on(&grid, Key::Backspace)
            {
                self.apply_edit();
                let selection = self.grid.selection;
                let count = self.book.clear(selection)?;
                self.load_input(self.grid.active)?;
                self.grid.selection = selection;
                self.find.invalidate();
                *status = localized!(
                    "已清空 {count} 个单元格。",
                    "Cleared {count} cells.",
                    "已清空 {count} 個單元格。"
                );
            } else if let Some(patch) = [
                (
                    'b',
                    Format {
                        bold: Some(!self.format.bold.unwrap_or(false)),
                        ..Default::default()
                    },
                ),
                (
                    'i',
                    Format {
                        italic: Some(!self.format.italic.unwrap_or(false)),
                        ..Default::default()
                    },
                ),
                (
                    'u',
                    Format {
                        underline: Some(!self.format.underline.unwrap_or(false)),
                        ..Default::default()
                    },
                ),
            ]
            .into_iter()
            .find_map(|(letter, patch)| ui.shortcut_pressed(key(letter)).then_some(patch))
            {
                self.change_format(&patch)?;
            }
        }
        if !self.loaded() {
            return Ok(());
        }
        let limit = self.grid.left_limit(dimensions.1);
        let left = self.grid.left;
        self.grid.left = self.grid.left.min(limit);
        ui.row().w_fill().px(16).py(6).gap(10).children(|ui| {
            ui.text(localized!(
                "列 {}",
                "Column {}",
                "列 {}",
                column_label(self.grid.left)
            ))
            .w(80);
            ui.slider(&mut self.grid.left, 1..=limit)
                .disabled(limit == 1)
                .aria_label(tr("横向滚动"));
        });
        if left != self.grid.left || revision != self.book.revision() {
            ui.request_repaint();
        }
        Ok(())
    }

    pub fn paint(&mut self, frame: &mut Frame<'_>, rect: Rect) -> Result<(), String> {
        if !self.loaded() {
            return Ok(());
        }
        let visible = self
            .grid
            .visible(rect, self.grid.workbook_size(self.book.dimensions));
        self.book.populate(visible)?;
        self.grid.paint(frame, rect, visible, 0, |point| {
            let (bounds, cell) = self.book.visible_cell(point);
            (bounds, cell.map(Content::Formatted))
        });
        Ok(())
    }
}

pub fn range_label(range: Range) -> String {
    let first = cell_label(range.first);
    if range.first == range.last {
        first
    } else {
        format!("{first}:{}", cell_label(range.last))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clicking_the_second_sheet_tab_loads_its_cells() {
        struct Sheets(SheetDocument, FileVersion);
        impl cpui::App for Sheets {
            fn ui(&mut self, ui: &mut Ui<'_>) {
                self.0
                    .ui(ui, 1, &self.1, &mut String::new(), false, 1.)
                    .unwrap();
            }
        }
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../验收样本/物资清单.xlsx");
        let mut app = Sheets(
            SheetDocument::open(&path, "xlsx").unwrap(),
            FileVersion::read(&path).unwrap(),
        );
        let mut surface = cpui::Offscreen::new(900., 480., 1.).unwrap();
        let mut ctx = cpui::Context::new(cpui::Theme::light());
        for _ in 0..3 {
            ctx.frame(&mut surface, &mut app);
        }
        let bounds = ctx
            .accessibility()
            .nodes
            .iter()
            .find(|(_, node)| {
                node.role() == cpui::accesskit::Role::Button && node.label() == Some("汇总")
            })
            .and_then(|(_, node)| node.bounds())
            .expect("second worksheet tab");
        ctx.input.pointer = Some((
            ((bounds.x0 + bounds.x1) / 2.0) as f32,
            ((bounds.y0 + bounds.y1) / 2.0) as f32,
        ));
        ctx.input.pressed = true;
        ctx.input.down = true;
        ctx.frame(&mut surface, &mut app);
        ctx.input.released = true;
        ctx.input.down = false;
        ctx.frame(&mut surface, &mut app);
        assert_eq!(app.0.book.sheet, 1);
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while !app.0.loaded() && std::time::Instant::now() < deadline {
            ctx.frame(&mut surface, &mut app);
        }
        assert_eq!(app.0.input, "合计");
        assert!(!app.0.dirty());
    }
}
