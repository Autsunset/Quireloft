use cpui::{Key, Response, Shortcut, Ui};

#[derive(Default)]
pub struct CellEditor {
    open: bool,
    response: Option<Response>,
    generation: u64,
    focus_grid: bool,
    composing: bool,
}

pub enum Finish {
    Commit,
    Cancel,
    Move(i32, i32),
}

impl CellEditor {
    pub fn open(&self) -> bool {
        self.open
    }

    pub fn start(&mut self) {
        self.open = true;
        self.response = None;
        self.generation = self.generation.wrapping_add(1);
        self.composing = false;
    }

    pub fn close(&mut self) {
        self.open = false;
        self.response = None;
    }

    pub fn finish(&mut self, ui: &Ui<'_>) -> Option<Finish> {
        let response = self.response?;
        let input = ui.input();
        let step = if input.shift { -1 } else { 1 };
        let pressed = |key| ui.key_pressed_on(&response, key);
        let editing_enter = !self.composing && input.preedit.is_empty();
        let finish = if pressed(Key::Escape) && editing_enter {
            Finish::Cancel
        } else if pressed(Key::Tab) && editing_enter {
            Finish::Move(0, step)
        } else if pressed(Key::Enter)
            && editing_enter
            && !input.shortcuts.contains(&Shortcut::new(Key::Enter).alt())
        {
            Finish::Move(step, 0)
        } else if input.pressed
            && ui
                .pointer()
                .is_some_and(|(x, y)| !response.rect().contains(x, y))
        {
            Finish::Commit
        } else {
            return None;
        };
        self.close();
        self.focus_grid = !matches!(finish, Finish::Commit);
        Some(finish)
    }

    pub fn show(
        &mut self,
        ui: &mut Ui<'_>,
        value: &mut String,
        width: f32,
        rows: u32,
        label: &str,
    ) {
        let response = ui.key(self.generation, |ui| {
            ui.textarea(value)
                .w(width)
                .multiline(rows)
                .aria_label(label)
                .response()
        });
        if self.response.is_none() {
            ui.focus(&response);
        }
        self.response = Some(response);
        self.composing = !ui.input().preedit.is_empty();
    }

    pub fn focus_grid(&mut self, ui: &mut Ui<'_>, grid: &Response) {
        // CPUI advances focus for Tab after this frame's widgets have been declared.
        if self.focus_grid && !ui.input().keys.contains(&Key::Tab) {
            self.focus_grid = false;
            ui.focus(grid);
        }
    }
}

/// Opens the editor with the existing value, or a replacement from typing / the IME.
pub fn activation(ui: &Ui<'_>, grid: &Response, double_click: bool) -> Option<Option<String>> {
    if let Some(ime) = ui.ime_on(grid) {
        if !ime.pasted() && !ime.text().is_empty() {
            return Some(Some(
                crate::encoding::normalize_lines(ime.text()).into_owned(),
            ));
        }
        if !ime.preedit().is_empty() {
            return Some(Some(String::new()));
        }
    }
    (double_click || ui.key_pressed_on(grid, Key::F2) || ui.key_pressed_on(grid, Key::Enter))
        .then_some(None)
}
