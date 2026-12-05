use cpui::{Color, CursorIcon, Easing, Key, Place, Rect, Response, Ui};
use std::collections::HashMap;
use std::ops::Range;
use std::time::Duration;

use crate::workspace::{Side, Workspace};

pub const TAB_WIDTH: f32 = 174.;
pub const TAB_GAP: f32 = 4.;
pub const TAB_PADDING: f32 = 6.;
const TAB_STEP: f32 = TAB_WIDTH + TAB_GAP;
const SLIDE_TIME: f32 = 0.15;
const TAB_FADE: f32 = 24.0;

pub fn tab_span(count: usize) -> f32 {
    (count as f32 * TAB_STEP - TAB_GAP).max(0.)
}

pub fn visible_tabs(count: usize, offset: f32, width: f32) -> Range<usize> {
    // The extra slots cover a tab sliding into view and let the scrollbar move
    // through a few slots before CPUI supplies the next layout.
    let start = (offset / TAB_STEP) as usize;
    let end = ((offset + width) / TAB_STEP).ceil() as usize;
    start.saturating_sub(3).min(count)..end.saturating_add(3).min(count)
}

pub fn reveal_tab(slot: usize, offset: f32, width: f32) -> f32 {
    let left = slot as f32 * TAB_STEP;
    let right = left + TAB_WIDTH + 2. * TAB_PADDING;
    offset.max(right - width).min(left)
}

pub fn tab_fade(ui: &mut Ui<'_>, color: Color, overflow: f32, right: bool) {
    let strength = (overflow / TAB_FADE).clamp(0.0, 1.0);
    if strength == 0.0 {
        return;
    }
    let fade = ui.column().w(TAB_FADE).h(34).self_center();
    let fade = if right {
        fade.justify_self_end()
    } else {
        fade.justify_self_start()
    };
    fade.children(|ui| {
        ui.canvas(TAB_FADE, 34).paint(|painter| {
            for step in 0..24 {
                let alpha = strength * (1.0 - step as f32 / TAB_FADE).powi(2);
                let x = if right {
                    TAB_FADE - 1.0 - step as f32
                } else {
                    step as f32
                };
                painter.rect(Rect::new(x, 0.0, 1.0, 34.0), color.alpha(alpha));
            }
        });
    });
}

#[derive(Default)]
pub struct Docking {
    drag: Option<Drag>,
    slides: HashMap<usize, Slide>,
    next_scroll: Duration,
    strip: Rect,
    first_tab: f32,
    tab_count: usize,
    pub panes: Vec<(usize, Rect)>,
}

struct Drag {
    tab: usize,
    origin: (f32, f32),
    whole_pane: bool,
    moved: bool,
    grab_x: f32,
    grab_y: f32,
    origin_slot: Option<usize>,
    slot: Option<usize>,
}

struct Slide {
    from: f32,
    start: Duration,
}

pub enum DropResult {
    Reorder,
    Dock,
}

impl Slide {
    fn offset(&self, now: Duration) -> f32 {
        let time = now.saturating_sub(self.start).as_secs_f32() / SLIDE_TIME;
        self.from * (1. - Easing::CubicBezier(0.23, 1., 0.32, 1.).at(time))
    }
}

impl Docking {
    pub fn begin(&mut self, ui: &mut Ui<'_>, response: &Response, tab: usize, whole_pane: bool) {
        ui.grab(response);
        if ui.input().pressed && response.pressed() {
            if let Some(origin) = ui.pointer() {
                let bounds = response.rect();
                self.drag = Some(Drag {
                    tab,
                    origin,
                    whole_pane,
                    moved: false,
                    grab_x: (origin.0 - bounds.x).clamp(0., TAB_WIDTH),
                    grab_y: (origin.1 - bounds.y).clamp(0., 30.),
                    origin_slot: None,
                    slot: None,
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
        self.slides.clear();
    }

    pub fn tab_offset(&mut self, ui: &mut Ui<'_>, index: usize) -> f32 {
        let now = ui.elapsed();
        let offset = self
            .slides
            .get(&index)
            .map_or(0., |slide| slide.offset(now));
        if offset.abs() > 0.5 {
            ui.request_repaint();
            offset
        } else {
            self.slides.remove(&index);
            0.
        }
    }

    pub fn layout_tabs(&mut self, strip: Rect, offset: f32, count: usize, now: Duration) {
        self.strip = strip;
        self.first_tab = strip.x + TAB_PADDING - offset;
        self.tab_count = count;
        self.slides
            .retain(|_, slide| now.saturating_sub(slide.start).as_secs_f32() < SLIDE_TIME);
    }

    pub fn dragged_in_strip(&self, ui: &Ui<'_>) -> Option<usize> {
        let drag = self.drag.as_ref()?;
        let (x, y) = ui.pointer()?;
        (!drag.whole_pane && self.moving(ui) && self.strip.contains(x, y)).then_some(drag.tab)
    }

    pub fn drag_card(&self, ui: &Ui<'_>) -> Option<(usize, f32, f32, bool)> {
        let drag = self
            .drag
            .as_ref()
            .filter(|drag| drag.moved && !drag.whole_pane)?;
        let (x, y) = ui.pointer()?;
        let in_strip = self.strip.contains(x, y);
        let left = if in_strip {
            self.tab_left(drag, x)
        } else {
            x - drag.grab_x
        };
        let top = if in_strip {
            self.strip.y + 3.
        } else {
            y - drag.grab_y
        };
        let (w, h) = ui.window_size();
        Some((
            drag.tab,
            left.clamp(0., (w - TAB_WIDTH).max(0.)),
            top.clamp(0., (h - 30.).max(0.)),
            in_strip,
        ))
    }

    fn tab_left(&self, drag: &Drag, x: f32) -> f32 {
        let start = self.strip.x;
        let end = self.first_tab + tab_span(self.tab_count);
        (x - drag.grab_x).clamp(start, (end.min(self.strip.right()) - TAB_WIDTH).max(start))
    }

    pub fn scroll_tabs(&mut self, ui: &mut Ui<'_>, scroll: &Response) {
        let now = ui.elapsed();
        if self.dragged_in_strip(ui).is_none() || !ui.input().down || now < self.next_scroll {
            return;
        }
        let (x, _) = ui.pointer().unwrap();
        let offset = ui.scroll_offset(scroll);
        let right = self.first_tab + tab_span(self.tab_count) + TAB_PADDING;
        let edge = 28.;
        let delta = if x < self.strip.x + edge {
            -12. * (self.strip.x + edge - x) / edge
        } else {
            12. * ((x + edge - self.strip.right()) / edge).max(0.)
        };
        if (delta < 0. && offset > 0.) || (delta > 0. && right > self.strip.right() + 0.5) {
            let step = Duration::from_millis(16);
            self.next_scroll = now + step;
            ui.set_scroll_offset(scroll, offset + delta);
            ui.request_repaint_after(step);
        }
    }

    pub fn finish(
        &mut self,
        ui: &mut Ui<'_>,
        workspace: &mut Workspace,
        reduce_motion: bool,
    ) -> Option<DropResult> {
        let moving = self.moving(ui);
        let Some(mut drag) = self.drag.take() else {
            return None;
        };
        let reduce_motion = reduce_motion || ui.theme().motion <= 0.;
        if ui.input().cancel || ui.input().keys.contains(&Key::Escape) {
            self.preview_order(
                &workspace.tabs,
                &mut drag,
                None,
                ui.elapsed(),
                reduce_motion,
            );
            ui.request_repaint();
            return None;
        }
        drag.moved = moving;
        let point = ui.pointer().filter(|_| moving);
        let before = drag.slot;
        self.preview_order(
            &workspace.tabs,
            &mut drag,
            point,
            ui.elapsed(),
            reduce_motion,
        );
        if drag.slot != before {
            ui.request_repaint();
        }
        let destination = point.and_then(|(x, y)| self.pane_destination(workspace, &drag, x, y));
        if ui.input().released {
            if let (Some(slot), Some(origin)) = (drag.slot, drag.origin_slot) {
                let before = workspace
                    .tabs
                    .get(slot + usize::from(slot >= origin))
                    .copied();
                if !reduce_motion {
                    let (x, _) = point.unwrap();
                    self.slides.insert(
                        drag.tab,
                        Slide {
                            from: self.tab_left(&drag, x)
                                - (self.first_tab + slot as f32 * TAB_STEP),
                            start: ui.elapsed(),
                        },
                    );
                }
                workspace.reorder_tab(drag.tab, before);
                return Some(DropResult::Reorder);
            }
            if let Some((target, side, rect)) = destination {
                workspace.dock(drag.tab, target, side, rect, drag.whole_pane);
                return Some(DropResult::Dock);
            }
        } else if ui.input().down {
            if moving {
                ui.set_cursor(CursorIcon::Grabbing);
            }
            if let Some((_, side, rect)) = destination {
                let rect = side.preview(rect).inset(3.0, 3.0);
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
        None
    }

    fn preview_order(
        &mut self,
        tabs: &[usize],
        drag: &mut Drag,
        pointer: Option<(f32, f32)>,
        now: Duration,
        reduce_motion: bool,
    ) {
        if drag.whole_pane || !drag.moved {
            return;
        }
        let Some(origin) = drag
            .origin_slot
            .or_else(|| tabs.iter().position(|&index| index == drag.tab))
        else {
            return;
        };
        drag.origin_slot = Some(origin);
        let old = drag.slot.unwrap_or(origin);
        let target = pointer
            .filter(|&(x, y)| self.strip.contains(x, y))
            .map(|(x, _)| {
                let left = self.tab_left(drag, x);
                ((left - self.first_tab) / TAB_STEP)
                    .round()
                    .clamp(0., (tabs.len() - 1) as f32) as usize
            });
        let new = target.unwrap_or(origin);
        if old != new && !reduce_motion {
            for slot in old.min(new)..=old.max(new) {
                let index = tabs[slot];
                if index == drag.tab {
                    continue;
                }
                let movement =
                    (vacate(slot, origin, old) - vacate(slot, origin, new)) as f32 * TAB_STEP;
                if movement != 0. {
                    let carried = self
                        .slides
                        .get(&index)
                        .map_or(0., |slide| slide.offset(now));
                    self.slides.insert(
                        index,
                        Slide {
                            from: carried + movement,
                            start: now,
                        },
                    );
                }
            }
        }
        drag.slot = target;
    }

    pub fn tab_destination_offset(&self, slot: usize) -> f32 {
        let Some(drag) = self.drag.as_ref() else {
            return 0.;
        };
        let Some(target) = drag.slot else { return 0. };
        let Some(origin) = drag.origin_slot else {
            return 0.;
        };
        vacate(slot, origin, target) as f32 * TAB_STEP
    }

    fn pane_destination(
        &self,
        workspace: &Workspace,
        drag: &Drag,
        x: f32,
        y: f32,
    ) -> Option<(usize, Side, Rect)> {
        let &(target, rect) = self.panes.iter().find(|(_, rect)| rect.contains(x, y))?;
        let side = Side::at(rect, x, y);
        workspace
            .can_dock(drag.tab, target, side, drag.whole_pane)
            .then_some((target, side, rect))
    }
}

fn vacate(slot: usize, origin: usize, target: usize) -> i32 {
    if (origin + 1..=target).contains(&slot) {
        -1
    } else if (target..origin).contains(&slot) {
        1
    } else {
        0
    }
}
