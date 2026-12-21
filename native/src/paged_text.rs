use crate::code_editor::EditorMode;
use crate::document_controls::{encoding_menu, ending_menu, mode_button, EncodingAction};
use crate::editor_find::{
    merge_edits, replaced, Action, Edit, EditorFind, EditorView, Hit, Open, Pattern, Position,
    Results,
};
use crate::encoding::{normalize_lines, Encoding};
use crate::files::{FileVersion, SaveTarget};
use crate::locale::{localized, tr};
use crate::source_code::SourceCode;
use crate::text_document::Ending;
use cpui::{IconName, Shortcut, Ui};
use quireloft_text::LineIndex;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::sync::Arc;

pub type Edits = BTreeMap<usize, String>;

#[derive(Clone, Serialize, Deserialize)]
pub struct PagedDraft {
    pub pages: Edits,
    pub source_encoding: Encoding,
    target_encoding: Option<Encoding>,
    target_ending: Option<Ending>,
}

struct Page {
    start: u64,
    end: u64,
    line: u64,
    record: u64,
    record_boundary: bool,
    starts_line: bool,
}

pub struct PagedText {
    pages: Arc<[Page]>,
    edits: Edits,
    index: usize,
    pub text: String,
    original: String,
    encoding: Encoding,
    bom: usize,
    pub newline: String,
    csv: bool,
    tools: crate::text_tools::TextTools,
    find: EditorFind,
    find_task: Option<FindTask>,
    replacement: Option<PageChanges>,
    editor_focused: bool,
    target_encoding: Option<Encoding>,
    target_ending: Option<Ending>,
    read_error: Option<String>,
    read_only: bool,
    reload: Option<Receiver<Result<Box<Self>, String>>>,
    generation: u64,
    code: Option<SourceCode>,
    focus_editor: bool,
}

impl PagedText {
    #[cfg(test)]
    fn open(path: &Path) -> Result<Self, String> {
        Self::open_as(path, None)
    }

    pub fn open_as(path: &Path, encoding: Option<Encoding>) -> Result<Self, String> {
        Self::open_file(path, false, encoding)
    }

    pub fn open_csv(path: &Path, encoding: Option<Encoding>) -> Result<Self, String> {
        Self::open_file(path, true, encoding)
    }

    fn open_file(path: &Path, csv: bool, explicit: Option<Encoding>) -> Result<Self, String> {
        let mut file = File::open(path).map_err(|e| e.to_string())?;
        let mut chunk = vec![0; 256 * 1024];
        let mut index = LineIndex::new(csv, Encoding::Utf8.index_name());
        let mut pages = Vec::new();
        let (encoding, bom) = if let Some(encoding) = explicit {
            let mut header = Vec::with_capacity(3);
            (&mut file)
                .take(3)
                .read_to_end(&mut header)
                .map_err(|e| e.to_string())?;
            file.rewind().map_err(|e| e.to_string())?;
            (encoding, encoding.bom_len(&header))
        } else {
            Encoding::detect_stream(&mut file, &mut chunk, |bytes| {
                append_pages(&mut pages, &index.push(bytes));
            })
            .map_err(|e| e.to_string())?
        };
        if explicit.is_some() || encoding != Encoding::Utf8 {
            index = LineIndex::new(csv, encoding.index_name());
            pages.clear();
            loop {
                let len = file.read(&mut chunk).map_err(|e| e.to_string())?;
                if len == 0 {
                    break;
                }
                append_pages(&mut pages, &index.push(&chunk[..len]));
            }
        }
        append_pages(&mut pages, &index.finish());
        let mut document = Self {
            pages: pages.into(),
            edits: BTreeMap::new(),
            index: 0,
            text: String::new(),
            original: String::new(),
            encoding,
            bom,
            newline: index.ending(),
            csv,
            tools: Default::default(),
            find: EditorFind::default(),
            find_task: None,
            replacement: None,
            editor_focused: false,
            target_encoding: None,
            target_ending: None,
            read_error: None,
            read_only: false,
            reload: None,
            generation: 0,
            code: (!csv).then(|| SourceCode::for_path(path)).flatten(),
            focus_editor: false,
        };
        document.focus_code();
        if let Err(error) = document.load_page(path, 0) {
            if csv {
                return Err(error);
            }
            document.read_error = Some(error);
        }
        Ok(document)
    }

    fn read_page(&self, path: &Path, index: usize) -> Result<String, String> {
        let page = self.pages.get(index).ok_or(tr("文本页超出范围。"))?;
        let mut file = File::open(path).map_err(|e| e.to_string())?;
        self.decode_page(&mut file, page, index)
    }

    fn decode_page(&self, file: &mut File, page: &Page, index: usize) -> Result<String, String> {
        let text = decode_page(file, page, index, self.encoding, self.bom, &mut Vec::new())?;
        if self.csv {
            Ok(text)
        } else {
            Ok(normalize_lines(&text).into_owned())
        }
    }

    fn load_page(&mut self, path: &Path, index: usize) -> Result<(), String> {
        let original = self.read_page(path, index)?;
        self.text
            .clone_from(self.edits.get(&index).unwrap_or(&original));
        self.original = original;
        self.index = index;
        self.find.selection = None;
        self.read_error = None;
        Ok(())
    }

    fn apply(&mut self) {
        if self.text == self.original {
            self.edits.remove(&self.index);
        } else if self.edits.get(&self.index) != Some(&self.text) {
            self.edits.insert(self.index, self.text.clone());
        }
    }

    pub fn dirty(&self) -> bool {
        self.edits.keys().any(|&page| page != self.index)
            || self.text != self.original
            || self.target_encoding.is_some()
            || self.target_ending.is_some()
    }

    pub fn can_save(&self) -> bool {
        self.read_error.is_none() && self.reload.is_none() && !self.read_only
    }

    pub fn view_controls(&mut self, ui: &mut Ui<'_>) {
        if self.read_error.is_some() || self.reload.is_some() {
            return;
        }
        if mode_button(
            ui,
            if self.read_only {
                tr("编辑模式")
            } else {
                tr("只读模式")
            },
            if self.read_only {
                IconName::Edit
            } else {
                IconName::Eye
            },
            self.read_only,
        ) {
            self.read_only = !self.read_only;
            self.focus_editor = !self.read_only;
            ui.request_repaint();
        }
    }

    pub fn source_encoding(&self) -> Encoding {
        self.encoding
    }

    pub fn formatted_draft(&self) -> PagedDraft {
        PagedDraft {
            pages: self.draft(),
            source_encoding: self.encoding,
            target_encoding: self.target_encoding,
            target_ending: self.target_ending,
        }
    }

    pub fn restore_format(&mut self, path: &Path, draft: &PagedDraft) -> Result<(), String> {
        self.restore(path, &draft.pages)?;
        self.target_encoding = draft.target_encoding;
        self.target_ending = draft.target_ending;
        Ok(())
    }

    pub fn current_page(&self) -> usize {
        self.index
    }

    pub fn page_count(&self) -> usize {
        self.pages.len()
    }

    pub fn complete_lines(&self, text: &str) -> (std::ops::Range<usize>, bool) {
        let mut first = self.index;
        while first > 0 && self.edits.get(&(first - 1)).is_some_and(|s| s.is_empty()) {
            first -= 1;
        }
        let starts_line = first
            .checked_sub(1)
            .and_then(|i| self.edits.get(&i))
            .map_or(self.pages[first].starts_line, |s| s.ends_with(['\n', '\r']));
        let more = self.index + 1 < self.pages.len();
        let start = if starts_line {
            0
        } else {
            text.find('\n').map_or(text.len(), |at| at + 1)
        };
        let end = if more {
            text.rfind('\n').map_or(0, |at| at + 1)
        } else {
            text.len()
        };
        (start..end, more)
    }

    pub fn current_record(&self) -> Option<u64> {
        let page = &self.pages[self.index];
        page.record_boundary.then_some(page.record)
    }

    pub fn restore_page(&mut self, path: &Path, index: usize) -> Result<(), String> {
        self.load_page(path, index.min(self.pages.len() - 1))
    }

    pub fn navigate(
        &mut self,
        path: &Path,
        version: &FileVersion,
        index: usize,
    ) -> Result<(), String> {
        self.apply();
        version.check(path)?;
        self.load_page(path, index)
    }

    pub fn draft(&self) -> Edits {
        let mut edits = self.edits.clone();
        if self.text != self.original {
            edits.insert(self.index, self.text.clone());
        } else {
            edits.remove(&self.index);
        }
        edits
    }

    pub fn restore(&mut self, path: &Path, edits: &Edits) -> Result<(), String> {
        if edits.keys().any(|&index| index >= self.pages.len()) {
            return Err(tr("分页草稿的位置超出范围。").into());
        }
        let original = self.read_page(path, self.index)?;
        self.text
            .clone_from(edits.get(&self.index).unwrap_or(&original));
        self.original = original;
        self.read_error = None;
        self.edits.clone_from(edits);
        self.invalidate_find();
        self.replacement = None;
        Ok(())
    }

    pub fn save(
        &mut self,
        target: SaveTarget<'_>,
        version: &mut FileVersion,
    ) -> Result<(), String> {
        if !self.can_save() {
            return Err(tr("当前分块无法保存。请先选择可读取的编码。").into());
        }
        self.apply();
        if !self.dirty() {
            if target.destination.is_some() {
                target.copy_source(version)?;
            }
            return Ok(());
        }
        let encoding = self.target_encoding.unwrap_or(self.encoding);
        let converting = self.target_encoding.is_some() || self.target_ending.is_some();
        let bom = if converting {
            if self.target_encoding.is_some() {
                encoding.encode_raw("", true)?.len()
            } else {
                self.bom
            }
        } else {
            self.bom
        };
        let source_version = version.clone();
        let (pages, index, original, newline) = target.write_with(version, |file| {
            source_version
                .check(target.source)
                .map_err(io::Error::other)?;
            let mut source = File::open(target.source)?;
            let mut output = IndexedOutput {
                file,
                index: LineIndex::new(self.csv, encoding.index_name()),
                pages: Vec::new(),
                bytes: 0,
            };
            let anchor = if converting {
                self.rewrite_pages(&mut source, &mut output, encoding, bom)?
            } else {
                self.copy_edited_pages(&mut source, &mut output)?
            };
            append_pages(&mut output.pages, &output.index.finish());
            let index = output
                .pages
                .partition_point(|page| page.start <= anchor)
                .saturating_sub(1);
            // When the current page becomes very short, its old start may fall
            // inside the preceding output page.
            let original = decode_page(
                output.file,
                &output.pages[index],
                index,
                encoding,
                bom,
                &mut Vec::new(),
            )
            .map_err(io::Error::other)?;
            let original = if self.csv {
                original
            } else {
                normalize_lines(&original).into_owned()
            };
            let newline = self
                .target_ending
                .map_or_else(|| output.index.ending(), |ending| ending.bytes().into());
            source_version
                .check(target.source)
                .map_err(io::Error::other)?;
            Ok((output.pages, index, original, newline))
        })?;
        self.pages = pages.into();
        self.index = index;
        self.edits.clear();
        self.text.clone_from(&original);
        self.original = original;
        self.newline = newline;
        self.encoding = encoding;
        self.bom = bom;
        self.target_encoding = None;
        self.target_ending = None;
        self.invalidate_find();
        self.replacement = None;
        self.generation = self.generation.wrapping_add(1);
        Ok(())
    }

    fn copy_edited_pages(
        &self,
        source: &mut File,
        output: &mut IndexedOutput<'_>,
    ) -> io::Result<u64> {
        let mut anchor = self.pages[self.index].start;
        let mut at = 0;
        for (&index, text) in &self.edits {
            let page = &self.pages[index];
            let expected = page.start - at;
            if io::copy(&mut (&mut *source).take(expected), output)? != expected {
                return Err(io::ErrorKind::UnexpectedEof.into());
            }
            let first_bom = index == 0 && self.bom > 0;
            let bytes = if self.csv {
                self.encoding.encode_raw(text, first_bom)
            } else {
                self.encoding.encode(text, &self.newline, first_bom)
            }
            .map_err(io::Error::other)?;
            output.write_all(&bytes)?;
            if index < self.index {
                anchor = anchor - (page.end - page.start) + bytes.len() as u64;
            }
            source.seek(SeekFrom::Start(page.end))?;
            at = page.end;
        }
        io::copy(source, output)?;
        Ok(anchor)
    }

    fn rewrite_pages(
        &self,
        source: &mut File,
        output: &mut IndexedOutput<'_>,
        encoding: Encoding,
        bom: usize,
    ) -> io::Result<u64> {
        let mut buffer = Vec::new();
        let mut anchor = 0;
        for (index, page) in self.pages.iter().enumerate() {
            if index == self.index {
                anchor = output.bytes;
            }
            let decoded;
            let text = if let Some(edited) = self.edits.get(&index) {
                edited
            } else {
                decoded = decode_page(source, page, index, self.encoding, self.bom, &mut buffer)
                    .map_err(|error| block_error(index, error))?;
                &decoded
            };
            let first_bom = index == 0 && bom > 0;
            let ending = self.target_ending.map(Ending::bytes).or_else(|| {
                (!self.csv && self.edits.contains_key(&index)).then_some(self.newline.as_str())
            });
            let bytes = if let Some(ending) = ending {
                encoding.encode(text, ending, first_bom)
            } else {
                encoding.encode_raw(text, first_bom)
            }
            .map_err(|error| block_error(index, error))?;
            output.write_all(&bytes)?;
        }
        Ok(anchor)
    }

    pub fn status_controls(
        &mut self,
        ui: &mut Ui<'_>,
        path: &Path,
        version: &FileVersion,
        saving: bool,
    ) {
        self.status_controls_with_pending(ui, path, version, saving, false);
    }

    pub fn release_hidden_preview(&mut self) -> bool {
        self.code.as_mut().is_some_and(SourceCode::release_hidden)
    }

    pub fn focus_code(&mut self) {
        self.focus_editor |= self.code.is_some();
    }

    pub fn status_controls_with_pending(
        &mut self,
        ui: &mut Ui<'_>,
        path: &Path,
        version: &FileVersion,
        saving: bool,
        pending: bool,
    ) {
        if !self.csv && self.read_error.is_none() && self.reload.is_none() {
            self.tools.button(ui, true);
        }
        let current = Ending::detect(&self.newline);
        if let Some(ending) = ending_menu(
            ui,
            current,
            self.target_ending,
            true,
            self.can_save() && !saving,
        ) {
            self.target_ending = ending;
            ui.request_repaint();
        }
        match encoding_menu(
            ui,
            self.encoding,
            self.target_encoding.unwrap_or(self.encoding),
            !saving && !pending && !self.dirty() && self.reload.is_none(),
            self.can_save() && !saving,
        ) {
            Some(EncodingAction::Read(encoding)) => {
                self.re_read_encoding(ui, path, version, encoding);
                ui.request_repaint();
            }
            Some(EncodingAction::Save(encoding)) => {
                self.target_encoding = (encoding != self.encoding).then_some(encoding);
                ui.request_repaint();
            }
            None => {}
        }
    }

    pub fn show(
        &mut self,
        ui: &mut Ui<'_>,
        path: &Path,
        version: &FileVersion,
        status: &mut String,
        open: Open,
        focused: bool,
        zoom: f32,
    ) {
        if let Some(result) = self.poll_encoding() {
            *status = result.err().unwrap_or_default();
        }
        if self.reload.is_some() {
            ui.column().fill().center().children(|ui| {
                ui.text(tr("正在按选定编码重新分块…")).muted();
            });
            return;
        }
        if let Some(error) = &self.read_error {
            ui.column().fill().p(16).gap(8).children(|ui| {
                ui.text(error).muted();
            });
            return;
        }
        let mut page = self.index + 1;
        ui.row().w_fill().px(16).py(8).gap(8).children(|ui| {
            if ui
                .button(tr("上一段"))
                .outline()
                .disabled(page == 1)
                .clicked()
            {
                page -= 1;
            }
            if ui
                .button(tr("下一段"))
                .outline()
                .disabled(page == self.pages.len())
                .clicked()
            {
                page += 1;
            }
            ui.text(localized!(
                "第 {} 行",
                "Line {}",
                "第 {} 行",
                self.pages[self.index].line
            ))
            .muted();
            ui.number_input(&mut page, 1..=self.pages.len())
                .w(96)
                .aria_label(tr("文本块"));
            ui.text(format!("/ {}", self.pages.len())).muted();
        });
        if page != self.index + 1 {
            if let Err(error) = self.navigate(path, version, page - 1) {
                *status = error;
            }
        }
        let replacing = self.find_task.is_some() && self.find.results.is_some();
        let command = if !self.csv && !replacing {
            self.tools
                .controls(ui, focused, false, &mut self.focus_editor)
        } else {
            None
        };
        let action = self.find.controls(ui, open, focused, &self.text, replacing);
        if action == Some(Action::Close) {
            self.focus_editor = true;
        }
        let undo = ui.input().keys.contains(&cpui::Key::Undo)
            || ui.input().shortcuts.contains(&Shortcut::command('z'));
        let redo = ui.input().keys.contains(&cpui::Key::Redo)
            || ui.input().shortcuts.contains(&Shortcut::command('y'))
            || ui
                .input()
                .shortcuts
                .contains(&Shortcut::command('z').shift());
        let anchor = self.find.anchor.unwrap_or_else(|| {
            Position(
                self.index,
                self.find.selection.as_ref().map_or(0, |range| range.start),
            )
        });
        let step_hit = if let Some(Action::Step(forward)) = action {
            self.find
                .step_from_selection(forward, self.index, self.text.len())
        } else {
            None
        };
        let mut hit = self.poll_find(path, version, anchor, ui).or(step_hit);
        if self.find.open {
            if self.find_task.is_none() {
                if let Some(pattern) = &self.find.pattern {
                    if self.find.results.is_none() {
                        let pattern = pattern.clone();
                        let job = self.search_job(path, version);
                        self.start_find(ui, move |cancel| {
                            job.run(&pattern, cancel).map(FindOutcome::Matches)
                        });
                    } else if matches!(action, Some(Action::ReplaceOne | Action::ReplaceAll)) {
                        if let Some(current) = self.find.current_hit() {
                            let target = (action == Some(Action::ReplaceOne)).then_some(current);
                            if target.is_some()
                                && (current.start.0 != self.index
                                    || self.find.selection.as_ref()
                                        != Some(&current.on_page(self.index, self.text.len())))
                            {
                                hit = self.find.step_from_selection(
                                    true,
                                    self.index,
                                    self.text.len(),
                                );
                            } else {
                                let pattern = pattern.clone();
                                let job = self.search_job(path, version);
                                let replacement = self.find.replacement.clone();
                                self.start_find(ui, move |cancel| {
                                    job.replace(&pattern, &replacement, target, cancel)
                                        .map(FindOutcome::Replaced)
                                });
                            }
                        }
                    }
                }
            }
        }
        if let Some(hit) = hit.filter(|hit| hit.start.0 != self.index) {
            if let Err(error) = self.navigate(path, version, hit.start.0) {
                self.invalidate_find();
                *status = error;
            } else {
                ui.request_repaint();
            }
        }
        let mut search = EditorView {
            reveal: hit
                .filter(|hit| hit.start.0 == self.index)
                .map(|hit| hit.on_page(self.index, self.text.len())),
            highlights: if self.code.is_some() {
                self.find.highlights(self.index, self.text.len())
            } else {
                Default::default()
            },
            ..EditorView::default()
        };
        if let Some(command) = command {
            let (scope, more) = self.complete_lines(&self.text);
            command.apply(
                &self.text,
                self.find.selection.clone().unwrap_or_default(),
                scope,
                more,
                &mut search,
            );
        }
        let code_mode = if self.can_save() {
            EditorMode::Editable
        } else {
            EditorMode::ReadOnly
        };
        let changed = ui.key((self.generation, self.index), |ui| {
            if let Some(code) = &mut self.code {
                code.show_with_mode(
                    ui,
                    &mut self.text,
                    self.generation,
                    self.index,
                    self.pages[self.index].line,
                    zoom,
                    &mut search,
                    &mut self.focus_editor,
                    code_mode,
                )
            } else {
                crate::text_document::edit_with_find(
                    ui,
                    &mut self.text,
                    &mut self.focus_editor,
                    zoom,
                    &mut search,
                )
            }
        });
        self.tools.editor = search.editor;
        self.editor_focused = search.focused;
        self.find.selection = search.selection;
        if changed {
            self.replacement = None;
            self.invalidate_find();
            ui.request_repaint();
        } else if self.editor_focused
            && focused
            && self
                .replacement
                .as_ref()
                .is_some_and(|edit| (undo && edit.applied) || (redo && !edit.applied))
        {
            let mut changes = self.replacement.take().unwrap();
            self.swap_pages(&mut changes);
            self.replacement = Some(changes);
            self.invalidate_find();
            ui.request_repaint();
        }
    }

    fn invalidate_find(&mut self) {
        self.find.invalidate();
        self.find_task = None;
    }

    fn start_find(
        &mut self,
        ui: &mut Ui<'_>,
        run: impl FnOnce(&AtomicBool) -> Result<FindOutcome, String> + Send + 'static,
    ) {
        let (send, receive) = mpsc::channel();
        let cancel = Arc::new(AtomicBool::new(false));
        let worker_cancel = cancel.clone();
        let wake = ui.waker();
        std::thread::spawn(move || {
            let result = run(&worker_cancel);
            if send.send(result).is_ok() {
                wake.wake();
            }
        });
        self.find_task = Some(FindTask {
            cancel,
            receive,
            revision: self.find.revision,
        });
        ui.request_repaint();
    }

    fn poll_find(
        &mut self,
        path: &Path,
        version: &FileVersion,
        anchor: Position,
        ui: &mut Ui<'_>,
    ) -> Option<Hit> {
        let task = self.find_task.as_ref()?;
        if task.revision != self.find.revision {
            self.find_task = None;
            return None;
        }
        let result = match task.receive.try_recv() {
            Ok(result) => result,
            Err(TryRecvError::Empty) => return None,
            Err(TryRecvError::Disconnected) => Err(tr("查找任务中断。").into()),
        };
        self.find_task = None;
        ui.request_repaint();
        match result {
            Ok(FindOutcome::Matches(results)) => {
                self.find.anchor = None;
                self.find.set_results(results, anchor)
            }
            Ok(FindOutcome::Replaced(mut changes)) => {
                if let Err(error) = version.check(path) {
                    self.find.message = error;
                    return None;
                }
                let next = changes.next;
                if !changes.pages.is_empty() {
                    self.swap_pages(&mut changes);
                    self.find.invalidate();
                    self.find.message = replaced(changes.count);
                    self.find.anchor = next;
                    self.replacement = Some(changes);
                    None
                } else {
                    next.and_then(|at| self.find.step(true, at))
                }
            }
            Err(error) => {
                if self.find.results.is_none() {
                    self.find.results = Some(Results::default());
                }
                self.find.message = error;
                None
            }
        }
    }

    fn swap_pages(&mut self, changes: &mut PageChanges) {
        self.apply();
        for (&page, stored) in &mut changes.pages {
            let previous = self.edits.remove(&page);
            if let Some(value) = stored.take() {
                self.edits.insert(page, value);
            }
            *stored = previous;
        }
        self.text
            .clone_from(self.edits.get(&self.index).unwrap_or(&self.original));
        changes.applied = !changes.applied;
        self.generation = self.generation.wrapping_add(1);
        self.focus_editor = self.editor_focused;
    }

    pub fn reloading(&self) -> bool {
        self.reload.is_some()
    }

    pub fn poll_encoding(&mut self) -> Option<Result<(), String>> {
        let result = match self.reload.as_ref()?.try_recv() {
            Ok(result) => result,
            Err(TryRecvError::Empty) => return None,
            Err(TryRecvError::Disconnected) => Err(tr("编码重读任务已中断。").into()),
        };
        self.reload = None;
        Some(result.map(|mut document| {
            document.generation = self.generation.wrapping_add(1);
            *self = *document;
        }))
    }

    fn re_read_encoding(
        &mut self,
        ui: &Ui<'_>,
        path: &Path,
        version: &FileVersion,
        encoding: Encoding,
    ) {
        let (send, receive) = mpsc::channel();
        let anchor = self.pages[self.index].start;
        let csv = self.csv;
        let path = path.to_owned();
        let version = version.clone();
        let wake = ui.waker();
        self.reload = Some(receive);
        self.invalidate_find();
        std::thread::spawn(move || {
            let result = (|| {
                version.check(&path)?;
                let mut document = Self::open_file(&path, csv, Some(encoding))?;
                if let Some(error) = document.read_error.take() {
                    return Err(error);
                }
                let page = document
                    .pages
                    .partition_point(|page| page.start <= anchor)
                    .saturating_sub(1);
                if page != 0 {
                    document.load_page(&path, page)?;
                }
                version.check(&path)?;
                Ok(Box::new(document))
            })();
            if send.send(result).is_ok() {
                wake.wake();
            }
        });
    }

    fn search_job(&self, path: &Path, version: &FileVersion) -> SearchJob {
        SearchJob {
            path: path.to_path_buf(),
            version: version.clone(),
            pages: self.pages.clone(),
            encoding: self.encoding,
            bom: self.bom,
            edits: self.draft(),
        }
    }
}

struct IndexedOutput<'a> {
    file: &'a mut File,
    index: LineIndex,
    pages: Vec<Page>,
    bytes: u64,
}

impl Write for IndexedOutput<'_> {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        let count = self.file.write(bytes)?;
        self.bytes += count as u64;
        append_pages(&mut self.pages, &self.index.push(&bytes[..count]));
        Ok(count)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.file.flush()
    }
}

struct SearchJob {
    path: PathBuf,
    version: FileVersion,
    pages: Arc<[Page]>,
    encoding: Encoding,
    bom: usize,
    edits: Edits,
}

struct FindTask {
    cancel: Arc<AtomicBool>,
    receive: Receiver<Result<FindOutcome, String>>,
    revision: u64,
}

impl Drop for FindTask {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Relaxed);
    }
}

enum FindOutcome {
    Matches(Results),
    Replaced(PageChanges),
}

#[derive(Default)]
struct PageChanges {
    pages: BTreeMap<usize, Option<String>>,
    count: usize,
    next: Option<Position>,
    applied: bool,
}

struct SearchBlock<'a> {
    first: usize,
    starts: &'a [usize],
    text: &'a str,
    scan: std::ops::Range<usize>,
    last: bool,
}

impl SearchBlock<'_> {
    fn position(&self, offset: usize, end: bool) -> Position {
        let page = self
            .starts
            .partition_point(|&start| start < offset || (!end && start == offset))
            .saturating_sub(1);
        Position(self.first + page, offset - self.starts[page])
    }

    fn hit(&self, range: &std::ops::Range<usize>) -> Hit {
        let start = self.position(range.start, false);
        let end = if range.is_empty() {
            start
        } else {
            self.position(range.end, true)
        };
        Hit { start, end }
    }

    fn subjects(&self, query: &Pattern) -> impl Iterator<Item = (usize, &str)> {
        let mut start = self.scan.start;
        let mut remaining = Some(&self.text[self.scan.clone()]);
        let whole = query.literal_single_line;
        std::iter::from_fn(move || {
            let text = remaining.take()?;
            let offset = start;
            if whole {
                return Some((offset, text));
            }
            if let Some((line, rest)) = text.split_once('\n') {
                remaining = Some(rest);
                start += line.len() + 1;
                Some((offset, line))
            } else {
                (!text.is_empty() || self.last).then_some((offset, text))
            }
        })
    }
}

impl SearchJob {
    fn scan(
        &self,
        cancel: &AtomicBool,
        mut visit: impl FnMut(SearchBlock<'_>) -> bool,
    ) -> Result<(), String> {
        self.version.check(&self.path)?;
        let mut file = File::open(&self.path).map_err(|e| e.to_string())?;
        let mut buffer = Vec::new();
        let mut text = String::new();
        let mut starts = Vec::new();
        let mut first = 0;
        let mut scan_from = 0;
        for (i, page) in self.pages.iter().enumerate() {
            if cancel.load(Ordering::Relaxed) {
                break;
            }
            let decoded;
            let page_text = if let Some(edited) = self.edits.get(&i) {
                edited.as_str()
            } else {
                read_bytes(
                    &mut file,
                    page,
                    if i == 0 { self.bom } else { 0 },
                    &mut buffer,
                )
                .map_err(|error| error.to_string())?;
                decoded = self.encoding.decode_view(&buffer)?;
                decoded.as_ref()
            };
            let page_text = normalize_lines(page_text);
            let last = i + 1 == self.pages.len();
            if starts.is_empty() && (last || page_text.ends_with('\n')) {
                if !visit(SearchBlock {
                    first: i,
                    starts: &[0],
                    text: &page_text,
                    scan: 0..page_text.len(),
                    last,
                }) {
                    break;
                }
                first = i + 1;
                continue;
            }
            let page_start = text.len();
            starts.push(page_start);
            text.push_str(&page_text);
            let end = if last {
                text.len()
            } else if let Some(newline) = page_text.rfind('\n') {
                page_start + newline + 1
            } else {
                // Keep an incomplete logical line until its next physical page arrives.
                continue;
            };
            if !visit(SearchBlock {
                first,
                starts: &starts,
                text: &text,
                scan: scan_from..end,
                last,
            }) {
                break;
            }
            text.drain(..page_start);
            starts.clear();
            first = i;
            if end == page_start + page_text.len() && !page_text.is_empty() {
                text.clear();
                first += 1;
                scan_from = 0;
            } else {
                starts.push(0);
                scan_from = end - page_start;
            }
        }
        self.version.check(&self.path)
    }

    fn run(&self, query: &Pattern, cancel: &AtomicBool) -> Result<Results, String> {
        let mut results = Results::default();
        self.scan(cancel, |block| {
            for (at, line) in block.subjects(query) {
                if cancel.load(Ordering::Relaxed) {
                    return false;
                }
                for range in query.ranges(line) {
                    let hit = block.hit(&(at + range.start..at + range.end));
                    if !results.push(hit.start, hit.end) {
                        return false;
                    }
                }
            }
            true
        })?;
        Ok(results)
    }

    fn replace(
        &self,
        query: &Pattern,
        replacement: &str,
        target: Option<Hit>,
        cancel: &AtomicBool,
    ) -> Result<PageChanges, String> {
        let mut changes = PageChanges::default();
        let mut edits = BTreeMap::<usize, Vec<Edit>>::new();
        self.scan(cancel, |block| {
            if target.is_some_and(|hit| hit.start.0 >= block.first + block.starts.len()) {
                return true;
            }
            for (at, line) in block.subjects(query) {
                if cancel.load(Ordering::Relaxed) {
                    return false;
                }
                for (range, value) in query.replacements(line, replacement) {
                    if cancel.load(Ordering::Relaxed) {
                        return false;
                    }
                    let hit = block.hit(&(at + range.start..at + range.end));
                    if target.is_some_and(|target| target != hit) {
                        continue;
                    }
                    changes.count += 1;
                    if target.is_some() {
                        let next = hit.start.1 + value.len() + usize::from(range.is_empty());
                        changes.next = Some(Position(hit.start.0, next));
                    }
                    let mut value = Some(value);
                    for page in hit.start.0..=hit.end.0 {
                        let relative = page - block.first;
                        let start = block.starts[relative];
                        let end = block
                            .starts
                            .get(relative + 1)
                            .copied()
                            .unwrap_or(block.text.len());
                        edits.entry(page).or_default().push(Edit {
                            range: hit.on_page(page, end - start),
                            value: value.take().unwrap_or_default(),
                        });
                    }
                    if target.is_some() {
                        return false;
                    }
                }
            }
            true
        })?;
        let mut file = File::open(&self.path).map_err(|e| e.to_string())?;
        let mut buffer = Vec::new();
        for (page, edits) in edits {
            if cancel.load(Ordering::Relaxed) {
                break;
            }
            let original = decode_page(
                &mut file,
                &self.pages[page],
                page,
                self.encoding,
                self.bom,
                &mut buffer,
            )?;
            let original = normalize_lines(&original);
            let current = self
                .edits
                .get(&page)
                .map_or(original.as_ref(), String::as_str);
            if let Some(edit) = merge_edits(current, edits.into_iter()) {
                let mut updated = current.to_owned();
                updated.replace_range(edit.range, &edit.value);
                changes
                    .pages
                    .insert(page, (updated != original).then_some(updated));
            }
        }
        self.version.check(&self.path)?;
        Ok(changes)
    }
}

fn read_bytes(file: &mut File, page: &Page, bom: usize, bytes: &mut Vec<u8>) -> io::Result<()> {
    let start = page.start + bom as u64;
    let len = page
        .end
        .checked_sub(start)
        .ok_or(io::ErrorKind::UnexpectedEof)?;
    file.seek(SeekFrom::Start(start))?;
    bytes.resize(len as usize, 0);
    file.read_exact(bytes)
}

fn decode_page(
    file: &mut File,
    page: &Page,
    index: usize,
    encoding: Encoding,
    bom: usize,
    buffer: &mut Vec<u8>,
) -> Result<String, String> {
    read_bytes(file, page, if index == 0 { bom } else { 0 }, buffer)
        .map_err(|error| error.to_string())?;
    encoding.decode(buffer)
}

fn block_error(index: usize, error: String) -> io::Error {
    io::Error::other(localized!(
        "第 {} 段 · {error}",
        "Section {} · {error}",
        "第 {} 段 · {error}",
        index + 1
    ))
}

fn append_pages(pages: &mut Vec<Page>, data: &[f64]) {
    pages.extend(data.chunks_exact(5).map(|part| Page {
        start: part[0] as u64,
        end: part[1] as u64,
        line: part[2] as u64,
        record: part[3] as u64,
        starts_line: part[4] as u8 & 1 == 0,
        record_boundary: (part[4] as u8 & 6) == 6,
    }));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn editing_a_page_preserves_bom_and_unedited_ranges() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("大文本.txt");
        let suffix = "记录😀\r\n".repeat(200_000);
        let bytes = format!("\u{feff}原文\r\n{suffix}");
        std::fs::write(&path, &bytes).unwrap();
        let mut version = FileVersion::read(&path).unwrap();
        let mut doc = PagedText::open(&path).unwrap();
        assert!(doc.pages.len() > 5);
        doc.text = doc.text.replacen("原文", "已经编辑", 1);
        doc.save(SaveTarget::in_place(&path), &mut version).unwrap();
        assert_eq!(
            std::fs::read_to_string(path).unwrap(),
            format!("\u{feff}已经编辑\r\n{suffix}")
        );
        assert!(!doc.dirty());
    }

    #[test]
    fn save_as_streams_edits_and_keeps_source_unchanged() {
        let dir = tempfile::tempdir().unwrap();
        let source = dir.path().join("日志.txt");
        let destination = dir.path().join("副本.txt");
        let tail = "文本😀\r\n".repeat(240_000);
        let original = format!("\u{feff}原文\r\n{tail}");
        std::fs::write(&source, &original).unwrap();
        let mut version = FileVersion::read(&source).unwrap();
        let mut doc = PagedText::open(&source).unwrap();
        assert!(doc.page_count() > 2);
        doc.text = doc.text.replacen("原文", "本次修改", 1);
        doc.save(
            SaveTarget {
                source: &source,
                destination: Some(&destination),
            },
            &mut version,
        )
        .unwrap();
        assert_eq!(std::fs::read_to_string(&source).unwrap(), original);
        assert_eq!(
            std::fs::read_to_string(&destination).unwrap(),
            format!("\u{feff}本次修改\r\n{tail}")
        );
        assert!(!doc.dirty());
        doc.text = doc.text.replacen("本次修改", "再次编辑", 1);
        doc.save(SaveTarget::in_place(&destination), &mut version)
            .unwrap();
        assert_eq!(
            std::fs::read_to_string(destination).unwrap(),
            format!("\u{feff}再次编辑\r\n{tail}")
        );
    }

    #[test]
    fn keeps_the_edited_page_in_view_when_earlier_edits_shift_its_offset() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("大文本.txt");
        let original = "原始行\n".repeat(40_000);
        std::fs::write(&path, &original).unwrap();
        let mut version = FileVersion::read(&path).unwrap();
        let mut doc = PagedText::open(&path).unwrap();
        doc.text.insert_str(0, &"新增行\n".repeat(30_000));
        doc.navigate(&path, &version, 2).unwrap();
        doc.text.insert_str(0, "当前段\n");
        doc.save(SaveTarget::in_place(&path), &mut version).unwrap();
        assert!(doc.text.contains("当前段"));
        assert!(doc.current_page() > 2);
        assert!(!doc.dirty());
        assert!(version.check(&path).is_ok());
        assert_eq!(
            std::fs::read_to_string(path)
                .unwrap()
                .matches("当前段")
                .count(),
            1
        );
    }

    #[test]
    fn rejects_a_replacement_that_cannot_be_decoded_as_text() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("文档.txt");
        let original = "有效内容\n".repeat(10_000);
        std::fs::write(&path, &original).unwrap();
        let mut version = FileVersion::read(&path).unwrap();
        let mut doc = PagedText::open(&path).unwrap();
        doc.text.insert(0, '\0');
        assert!(doc.save(SaveTarget::in_place(&path), &mut version).is_err());
        assert!(doc.dirty());
        assert_eq!(std::fs::read_to_string(path).unwrap(), original);
    }

    #[test]
    fn converts_a_legacy_document_in_blocks_with_pending_edits() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("legacy.log");
        let block = "café\r\nentrée\r\n".repeat(230_000);
        std::fs::write(
            &path,
            Encoding::Windows1252.encode_raw(&block, false).unwrap(),
        )
        .unwrap();
        let mut version = FileVersion::read(&path).unwrap();
        let mut doc = PagedText::open_as(&path, Some(Encoding::Windows1252)).unwrap();
        assert!(doc.page_count() > 10);
        doc.text = doc.text.replacen("café", "新行", 1);
        doc.target_encoding = Some(Encoding::Utf16Le);
        doc.target_ending = Some(Ending::Lf);
        let draft: PagedDraft =
            serde_json::from_slice(&serde_json::to_vec(&doc.formatted_draft()).unwrap()).unwrap();
        let mut doc = PagedText::open_as(&path, Some(draft.source_encoding)).unwrap();
        doc.restore_format(&path, &draft).unwrap();
        doc.save(SaveTarget::in_place(&path), &mut version).unwrap();
        let bytes = std::fs::read(&path).unwrap();
        assert_eq!(&bytes[..2], &[0xff, 0xfe]);
        assert_eq!(
            Encoding::Utf16Le.read(&bytes).unwrap(),
            block.replace("\r\n", "\n").replacen("café", "新行", 1)
        );
        assert_eq!(doc.source_encoding(), Encoding::Utf16Le);
        assert!(!doc.dirty());
    }

    #[test]
    fn conversion_failure_in_a_later_block_keeps_the_original() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("late.log");
        let bytes = format!("{}终点\n", "ASCII row\n".repeat(90_000));
        std::fs::write(&path, &bytes).unwrap();
        let mut version = FileVersion::read(&path).unwrap();
        let mut doc = PagedText::open(&path).unwrap();
        doc.target_encoding = Some(Encoding::Windows1252);
        let section = doc.page_count().to_string();
        let error = doc
            .save(SaveTarget::in_place(&path), &mut version)
            .unwrap_err();
        assert!(error.split_once(" · ").unwrap().0.contains(&section));
        assert!(doc.dirty());
        assert_eq!(std::fs::read_to_string(path).unwrap(), bytes);
    }

    #[test]
    fn utf16_re_read_without_bom_keeps_it_absent_for_plain_edits() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("无签名.txt");
        let original = "甲乙\r\n".repeat(30_000);
        std::fs::write(
            &path,
            Encoding::Utf16Le.encode_raw(&original, false).unwrap(),
        )
        .unwrap();
        let mut version = FileVersion::read(&path).unwrap();
        let mut doc = PagedText::open_as(&path, Some(Encoding::Utf16Le)).unwrap();
        doc.text.insert(0, '新');
        doc.save(SaveTarget::in_place(&path), &mut version).unwrap();
        let bytes = std::fs::read(path).unwrap();
        assert!(!bytes.starts_with(&[0xff, 0xfe]));
        assert_eq!(
            Encoding::Utf16Le.decode(&bytes).unwrap(),
            format!("新{original}")
        );
    }

    #[test]
    fn detects_gb18030_after_an_ascii_prefix_and_preserves_other_pages() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("旧编码.txt");
        let prefix = "x".repeat(300_000);
        let original = format!("{prefix}\r\n中文𠮷\r\n尾行\n");
        let expected = format!("{prefix}\r\n中文𠮷\r\n尾段\r\n");
        let bytes = Encoding::Gb18030.encode_raw(&original, false).unwrap();
        std::fs::write(&path, bytes).unwrap();
        let mut version = FileVersion::read(&path).unwrap();
        let mut doc = PagedText::open(&path).unwrap();
        assert_eq!(doc.encoding, Encoding::Gb18030);
        let last = doc.page_count() - 1;
        doc.navigate(&path, &version, last).unwrap();
        assert!(doc.text.ends_with("中文𠮷\n尾行\n"));
        doc.text = doc.text.replace("尾行", "尾段");
        doc.save(SaveTarget::in_place(&path), &mut version).unwrap();
        assert_eq!(
            std::fs::read(&path).unwrap(),
            Encoding::Gb18030.encode_raw(&expected, false).unwrap()
        );
    }

    #[test]
    fn page_search_keeps_line_semantics_and_matches_normalized_offsets() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("查找.txt");
        let row = "猫 alpha ALPHA_beta\r\n";
        let rows = 9000;
        std::fs::write(&path, format!("\u{feff}{}", row.repeat(rows))).unwrap();
        let doc = PagedText::open(&path).unwrap();
        let version = FileVersion::read(&path).unwrap();
        let job = doc.search_job(&path, &version);
        let cancel = AtomicBool::new(false);
        let literal = Pattern::new("alpha", false, true, false).unwrap();
        let regex = Pattern::new("alpha", false, true, true).unwrap();
        let hits = job.run(&literal, &cancel).unwrap().hits;
        assert_eq!(hits.len(), rows);
        assert_eq!(hits, job.run(&regex, &cancel).unwrap().hits);
        assert_eq!(hits[0].start, Position(0, "猫 ".len()));
        assert!(hits.last().unwrap().start.0 > 0);
        for query in ["beta\n猫", r"beta\s猫"] {
            let pattern = Pattern::new(query, true, false, query.contains('\\')).unwrap();
            assert!(job.run(&pattern, &cancel).unwrap().hits.is_empty());
        }
        let empty = Pattern::new("^$", true, false, true).unwrap();
        assert_eq!(job.run(&empty, &cancel).unwrap().hits.len(), 1);
        let change = job.replace(&literal, "雪", None, &cancel).unwrap();
        assert_eq!(change.count, rows);
        let replaced = change.pages.values().flatten().cloned().collect::<String>();
        assert_eq!(replaced, "猫 雪 ALPHA_beta\n".repeat(rows));
    }

    #[test]
    fn search_crosses_a_page_boundary_and_includes_pending_edits() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("分块.txt");
        let bytes = format!("{}匹配😀END", "x".repeat(128 * 1024 - "匹".len()));
        std::fs::write(&path, bytes).unwrap();
        let version = FileVersion::read(&path).unwrap();
        let mut doc = PagedText::open(&path).unwrap();
        assert_eq!(doc.page_count(), 2);
        doc.navigate(&path, &version, 1).unwrap();
        doc.text = doc.text.replace("END", "已编辑");
        let cancel = AtomicBool::new(false);
        let job = doc.search_job(&path, &version);
        let literal = |query| Pattern::new(query, true, false, false).unwrap();
        let result = job.run(&literal("匹配😀已编辑"), &cancel).unwrap();
        assert_eq!(result.hits[0].start, Position(0, 128 * 1024 - "匹".len()));
        let mut change = job
            .replace(&literal("匹配😀已编辑"), "替换", None, &cancel)
            .unwrap();
        assert_eq!(change.count, 1);
        doc.swap_pages(&mut change);
        assert_eq!(doc.text, "");
        assert!(doc.edits[&0].ends_with("替换"));
        doc.swap_pages(&mut change);
        assert_eq!(doc.text, "配😀已编辑");
        assert!(job.run(&literal("END"), &cancel).unwrap().hits.is_empty());
        std::fs::write(&path, "").unwrap();
        assert!(job.run(&literal("匹配"), &cancel).is_err());
    }
}
