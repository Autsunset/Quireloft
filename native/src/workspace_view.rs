use cpui::{CursorIcon, Key, Place, Rect, Response, Ui};

use crate::workspace::{Side, Workspace};

#[derive(Default)]
pub struct Docking {
    drag: Option<Drag>,
    pub strip: Rect,
    pub tabs: Vec<(usize, Rect)>,
    pub panes: Vec<(usize, Rect)>,
}

struct Drag {
    tab: usize,
    origin: (f32, f32),
    whole_pane: bool,
    moved: bool,
}

enum Destination {
    Tab(Option<usize>),
    Pane(usize, Side, Rect),
}

impl Docking {
    pub fn begin(&mut self, ui: &mut Ui<'_>, response: &Response, tab: usize, whole_pane: bool) {
        ui.grab(response);
        if ui.input().pressed && response.pressed() {
            if let Some(origin) = ui.pointer() {
                self.drag = Some(Drag {
                    tab,
                    origin,
                    whole_pane,
                    moved: false,
                });
            }
        }
    }

    pub fn moving(&self, ui: &Ui<'_>) -> bool {
        self.drag.as_ref().is_some_and(|drag| {
            drag.moved
                || ui
                    .pointer()
                    .is_some_and(|(x, y)| (x - drag.origin.0).hypot(y - drag.origin.1) >= 8.0)
        })
    }

    pub fn cancelled(&mut self) {
        self.drag = None;
    }

    pub fn finish(&mut self, ui: &mut Ui<'_>, workspace: &mut Workspace) -> bool {
        let moving = self.moving(ui);
        let Some(mut drag) = self.drag.take() else {
            return false;
        };
        if ui.input().cancel || ui.key_pressed(Key::Escape) {
            return false;
        }
        drag.moved = moving;
        let destination = ui
            .pointer()
            .filter(|_| moving)
            .and_then(|(x, y)| self.destination(workspace, &drag, x, y));
        if ui.input().released {
            if let Some((destination, _)) = destination {
                match destination {
                    Destination::Tab(before) => workspace.reorder_tab(drag.tab, before),
                    Destination::Pane(target, side, rect) => {
                        workspace.dock(drag.tab, target, side, rect, drag.whole_pane);
                    }
                }
                return true;
            }
        } else if ui.input().down {
            if moving {
                ui.set_cursor(CursorIcon::Grabbing);
            }
            if let Some((_, rect)) = destination {
                let theme = ui.theme();
                ui.overlay(Place::At(rect.x, rect.y))
                    .w(rect.w)
                    .h(rect.h)
                    .rounded(6)
                    .bg(theme.accent.alpha(0.14))
                    .border(2, theme.accent)
                    .children(|_| {});
            }
            self.drag = Some(drag);
        }
        false
    }

    fn destination(
        &self,
        workspace: &Workspace,
        drag: &Drag,
        x: f32,
        y: f32,
    ) -> Option<(Destination, Rect)> {
        let strip = self.strip;
        if !drag.whole_pane && strip.contains(x, y) {
            let before = self
                .tabs
                .iter()
                .find(|(tab, bounds)| *tab != drag.tab && x < bounds.x + bounds.w / 2.0);
            let pos = before
                .map(|(_, bounds)| bounds.x)
                .or_else(|| self.tabs.last().map(|(_, bounds)| bounds.x + bounds.w))
                .unwrap_or(strip.x);
            let line = Rect::new(
                pos.clamp(strip.x, (strip.x + strip.w - 3.0).max(strip.x)),
                strip.y + 4.0,
                3.0,
                strip.h - 8.0,
            );
            return Some((Destination::Tab(before.map(|&(tab, _)| tab)), line));
        }
        let &(target, rect) = self.panes.iter().find(|(_, rect)| rect.contains(x, y))?;
        let side = Side::at(rect, x, y);
        workspace
            .can_dock(drag.tab, target, side, drag.whole_pane)
            .then(|| {
                (
                    Destination::Pane(target, side, rect),
                    side.preview(rect).inset(3.0, 3.0),
                )
            })
    }
}
