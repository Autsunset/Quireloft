use cpui::Rect;
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Axis {
    Horizontal,
    Vertical,
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Pane<T> {
    Tabs {
        tabs: Vec<T>,
        active: T,
    },
    Split {
        axis: Axis,
        size: f32,
        first: Box<Pane<T>>,
        second: Box<Pane<T>>,
    },
}

impl<T: PartialEq> Pane<T> {
    fn contains(&self, tab: &T) -> bool {
        match self {
            Self::Tabs { tabs, .. } => tabs.contains(tab),
            Self::Split { first, second, .. } => first.contains(tab) || second.contains(tab),
        }
    }

    fn map<U: Clone>(self, map: &mut impl FnMut(T) -> Option<U>) -> Option<Pane<U>> {
        match self {
            Self::Tabs { tabs, active } => {
                let mut picked = None;
                let tabs = tabs
                    .into_iter()
                    .filter_map(|tab| {
                        let selected = tab == active;
                        let mapped = map(tab)?;
                        if selected {
                            picked = Some(mapped.clone());
                        }
                        Some(mapped)
                    })
                    .collect::<Vec<_>>();
                let active = picked.or_else(|| tabs.first().cloned())?;
                Some(Pane::Tabs { tabs, active })
            }
            Self::Split {
                axis,
                size,
                first,
                second,
            } => Pane::join(axis, size, first.map(map), second.map(map)),
        }
    }
}

impl<T> Pane<T> {
    fn join(axis: Axis, size: f32, first: Option<Self>, second: Option<Self>) -> Option<Self> {
        match (first, second) {
            (Some(first), Some(second)) => Some(Self::split(axis, size, first, second)),
            (first, second) => first.or(second),
        }
    }

    fn split(axis: Axis, size: f32, first: Self, second: Self) -> Self {
        Self::Split {
            axis,
            size: if size.is_finite() { size.max(0.0) } else { 0.0 },
            first: Box::new(first),
            second: Box::new(second),
        }
    }
}

impl Pane<usize> {
    fn single(tab: usize) -> Self {
        Self::Tabs {
            tabs: vec![tab],
            active: tab,
        }
    }

    fn leaf_mut(&mut self, tab: usize) -> Option<(&mut Vec<usize>, &mut usize)> {
        match self {
            Self::Tabs { tabs, active } => tabs.contains(&tab).then_some((tabs, active)),
            Self::Split { first, second, .. } => {
                first.leaf_mut(tab).or_else(|| second.leaf_mut(tab))
            }
        }
    }

    fn edit(self, tab: usize, edit: impl FnOnce(Self) -> Option<Self>) -> Option<Self> {
        match self {
            Self::Tabs { ref tabs, .. } if tabs.contains(&tab) => edit(self),
            Self::Tabs { .. } => Some(self),
            Self::Split {
                axis,
                size,
                first,
                second,
            } => {
                if first.contains(&tab) {
                    Self::join(axis, size, first.edit(tab, edit), Some(*second))
                } else {
                    Self::join(axis, size, Some(*first), second.edit(tab, edit))
                }
            }
        }
    }

    fn first_active(&self) -> usize {
        match self {
            Self::Tabs { active, .. } => *active,
            Self::Split { first, .. } => first.first_active(),
        }
    }

    fn active_tabs(&self, tabs: &mut Vec<usize>) {
        match self {
            Self::Tabs { active, .. } => tabs.push(*active),
            Self::Split { first, second, .. } => {
                first.active_tabs(tabs);
                second.active_tabs(tabs);
            }
        }
    }

    fn adjacent(&self, tab: usize) -> Option<usize> {
        match self {
            Self::Tabs { .. } => None,
            Self::Split { first, second, .. } => {
                let (pane, other) = if first.contains(&tab) {
                    (first, second)
                } else {
                    (second, first)
                };
                pane.adjacent(tab).or_else(|| Some(other.first_active()))
            }
        }
    }

    fn swap(&mut self, source: usize, target: usize, a: &Self, b: &Self) {
        match self {
            Self::Tabs { tabs, .. } if tabs.contains(&source) => *self = b.clone(),
            Self::Tabs { tabs, .. } if tabs.contains(&target) => *self = a.clone(),
            Self::Tabs { .. } => {}
            Self::Split { first, second, .. } => {
                first.swap(source, target, a, b);
                second.swap(source, target, a, b);
            }
        }
    }

    fn leaf(&self, tab: usize) -> Option<&Self> {
        match self {
            Self::Tabs { tabs, .. } => tabs.contains(&tab).then_some(self),
            Self::Split { first, second, .. } => first.leaf(tab).or_else(|| second.leaf(tab)),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    Left,
    Right,
    Top,
    Bottom,
    Center,
}

impl Side {
    pub fn at(rect: Rect, x: f32, y: f32) -> Self {
        let x = (x - rect.x) / rect.w;
        let y = (y - rect.y) / rect.h;
        [
            (x, Self::Left),
            (1.0 - x, Self::Right),
            (y, Self::Top),
            (1.0 - y, Self::Bottom),
        ]
        .into_iter()
        .filter(|(distance, _)| *distance < 0.30)
        .min_by(|(a, _), (b, _)| a.total_cmp(b))
        .map_or(Self::Center, |(_, side)| side)
    }

    pub fn preview(self, rect: Rect) -> Rect {
        let Rect { x, y, w, h, .. } = rect;
        match self {
            Self::Left => Rect::new(x, y, w / 2.0, h),
            Self::Right => Rect::new(x + w / 2.0, y, w / 2.0, h),
            Self::Top => Rect::new(x, y, w, h / 2.0),
            Self::Bottom => Rect::new(x, y + h / 2.0, w, h / 2.0),
            Self::Center => rect,
        }
    }

    fn split(self, target: Pane<usize>, pane: Pane<usize>, rect: Rect) -> Pane<usize> {
        match self {
            Self::Left => Pane::split(Axis::Horizontal, rect.w / 2.0, pane, target),
            Self::Right => Pane::split(Axis::Horizontal, rect.w / 2.0, target, pane),
            Self::Top => Pane::split(Axis::Vertical, rect.h / 2.0, pane, target),
            Self::Bottom => Pane::split(Axis::Vertical, rect.h / 2.0, target, pane),
            Self::Center => unreachable!("A center drop does not split a pane"),
        }
    }
}

#[derive(Default)]
pub struct Workspace {
    pub tabs: Vec<usize>,
    pub root: Option<Pane<usize>>,
    pub active: Option<usize>,
    pub zoomed: bool,
}

impl Workspace {
    pub fn add(&mut self, tab: usize) {
        self.tabs.push(tab);
        if let Some((tabs, active)) = self
            .active
            .and_then(|tab| self.root.as_mut()?.leaf_mut(tab))
        {
            tabs.push(tab);
            *active = tab;
        } else {
            self.root = Some(Pane::single(tab));
        }
        self.active = Some(tab);
    }

    pub fn select(&mut self, tab: usize) {
        if let Some((_, active)) = self.root.as_mut().and_then(|root| root.leaf_mut(tab)) {
            self.zoomed &= self.active == Some(*active);
            *active = tab;
            self.active = Some(tab);
        }
    }

    pub fn visible(&self) -> Vec<usize> {
        let mut tabs = Vec::new();
        if self.zoomed {
            tabs.extend(self.active);
        } else if let Some(root) = &self.root {
            root.active_tabs(&mut tabs);
        }
        tabs
    }

    pub fn split_candidate(&self, current: usize) -> Option<usize> {
        let Pane::Tabs { tabs, .. } = self.root.as_ref()?.leaf(current)? else {
            return None;
        };
        tabs.iter().copied().find(|&tab| tab != current)
    }

    fn detach(&mut self, tab: usize) {
        self.root = self.root.take().and_then(|root| {
            root.edit(tab, |pane| {
                let Pane::Tabs {
                    mut tabs,
                    mut active,
                } = pane
                else {
                    unreachable!()
                };
                let at = tabs.iter().position(|&other| other == tab).unwrap();
                tabs.remove(at);
                if active == tab {
                    active = *tabs.get(at.min(tabs.len().saturating_sub(1)))?;
                    if self.active == Some(tab) {
                        self.active = Some(active);
                    }
                }
                Some(Pane::Tabs { tabs, active })
            })
        });
        if self.active == Some(tab) {
            self.active = self.root.as_ref().map(Pane::first_active);
            self.zoomed = false;
        }
    }

    pub fn close_tab(&mut self, tab: usize) {
        self.detach(tab);
        self.tabs.retain(|&other| other != tab);
        let adjust = |id: usize| id - usize::from(id > tab);
        self.tabs.iter_mut().for_each(|id| *id = adjust(*id));
        self.active = self.active.map(adjust);
        self.root = self
            .root
            .take()
            .and_then(|root| root.map(&mut |id| Some(adjust(id))));
        self.zoomed &= matches!(self.root, Some(Pane::Split { .. }));
    }

    pub fn close_pane(&mut self, tab: usize) {
        let Some(target) = self.root.as_ref().and_then(|root| root.adjacent(tab)) else {
            return;
        };
        let mut removed = None;
        self.root = self.root.take().and_then(|root| {
            root.edit(tab, |pane| {
                removed = Some(pane);
                None
            })
        });
        if let (Some(Pane::Tabs { tabs, .. }), Some((destination, _))) = (
            removed,
            self.root.as_mut().and_then(|root| root.leaf_mut(target)),
        ) {
            destination.extend(tabs);
        }
        self.zoomed = false;
        self.select(target);
    }

    pub fn reorder_tab(&mut self, tab: usize, before: Option<usize>) {
        self.tabs.retain(|&other| other != tab);
        let at = before.and_then(|next| self.tabs.iter().position(|&id| id == next));
        self.tabs.insert(at.unwrap_or(self.tabs.len()), tab);
    }

    pub fn can_dock(&self, tab: usize, target: usize, side: Side, whole_pane: bool) -> bool {
        let Some(root) = self.root.as_ref() else {
            return false;
        };
        let Some(Pane::Tabs { tabs, .. }) = root.leaf(target) else {
            return false;
        };
        // A whole-pane drag cannot be dropped back into the same leaf. Doing so
        // would detach that leaf before looking up its target and destroy it.
        if whole_pane && tabs.contains(&tab) {
            return false;
        }
        !tabs.contains(&tab) || (!whole_pane && tabs.len() > 1 && side != Side::Center)
    }

    pub fn dock(&mut self, tab: usize, target: usize, side: Side, rect: Rect, whole_pane: bool) {
        if !self.can_dock(tab, target, side, whole_pane) {
            return;
        }
        self.zoomed = false;
        // A dragged tab can be the active tab of its destination pane. Anchor
        // the split to a tab that will stay there after detaching it.
        let root = self.root.as_mut().unwrap();
        let (tabs, _) = root.leaf_mut(target).unwrap();
        let target = *tabs.iter().find(|&&id| id != tab).unwrap();
        if whole_pane {
            let source = root.leaf(tab).unwrap().clone();
            if side == Side::Center {
                let destination = root.leaf(target).unwrap().clone();
                root.swap(tab, target, &source, &destination);
            } else {
                self.root = self
                    .root
                    .take()
                    .and_then(|root| root.edit(tab, |_| None))
                    .and_then(|root| {
                        root.edit(target, |pane| Some(side.split(pane, source, rect)))
                    });
            }
        } else {
            self.detach(tab);
            self.root = self.root.take().and_then(|root| {
                root.edit(target, |mut pane| {
                    if side == Side::Center {
                        if let Pane::Tabs { tabs, .. } = &mut pane {
                            tabs.push(tab);
                        }
                        Some(pane)
                    } else {
                        Some(side.split(pane, Pane::single(tab), rect))
                    }
                })
            });
        }
        self.select(tab);
    }

    pub fn snapshot<T: Clone>(&self, mut get: impl FnMut(usize) -> T) -> Option<Pane<T>> {
        self.root.as_ref()?.clone().map(&mut |id| Some(get(id)))
    }

    pub fn restore<T: PartialEq>(
        &mut self,
        tree: Option<Pane<T>>,
        active: Option<usize>,
        legacy_right: Option<usize>,
        legacy_width: f32,
        legacy_focus_right: bool,
        mut index: impl FnMut(T) -> Option<usize>,
    ) {
        let from_tree = tree.is_some();
        self.active = active.or(self.active);
        if let Some(tree) = tree {
            let mut seen = vec![false; self.tabs.len()];
            if let Some(mut tree) = tree.map(&mut |path| {
                let id = index(path)?;
                (!std::mem::replace(&mut seen[id], true)).then_some(id)
            }) {
                let home = self
                    .active
                    .filter(|id| tree.contains(id))
                    .unwrap_or_else(|| tree.first_active());
                let (tabs, _) = tree.leaf_mut(home).unwrap();
                tabs.extend(self.tabs.iter().copied().filter(|&id| !seen[id]));
                self.root = Some(tree);
            }
        }
        if let Some(tab) = self.active {
            self.select(tab);
            if !from_tree {
                if let Some(right) = legacy_right.filter(|&right| right != tab) {
                    self.dock(
                        right,
                        tab,
                        Side::Right,
                        Rect::new(0.0, 0.0, legacy_width * 2.0, 0.0),
                        false,
                    );
                    self.select(if legacy_focus_right { right } else { tab });
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn docks_in_both_directions_and_merges_without_closing_tabs() {
        let mut workspace = Workspace::default();
        for id in 0..4 {
            workspace.add(id);
        }
        let bounds = Rect::new(0.0, 0.0, 800.0, 600.0);
        workspace.dock(2, 3, Side::Right, bounds, false);
        workspace.dock(1, 2, Side::Bottom, bounds, false);
        assert_eq!(workspace.visible(), [3, 2, 1]);
        workspace.dock(1, 3, Side::Center, bounds, true);
        assert_eq!(workspace.visible(), [1, 2, 3]);
        workspace.close_pane(2);
        assert_eq!(workspace.visible(), [1, 3]);
        assert_eq!(workspace.tabs, [0, 1, 2, 3]);
        workspace.select(2);
        workspace.close_tab(0);
        assert_eq!(workspace.active, Some(1));
        assert_eq!(workspace.visible(), [0, 1]);
    }

    #[test]
    fn docks_a_tab_on_each_edge() {
        let bounds = Rect::new(0.0, 0.0, 800.0, 600.0);
        for (side, expected) in [
            (Side::Left, [0, 1]),
            (Side::Right, [1, 0]),
            (Side::Top, [0, 1]),
            (Side::Bottom, [1, 0]),
        ] {
            let mut workspace = Workspace::default();
            workspace.add(0);
            workspace.add(1);
            workspace.dock(0, 1, side, bounds, false);
            assert_eq!(workspace.visible(), expected, "failed to dock on {side:?}");
        }
    }

    #[test]
    fn rejects_docking_a_whole_pane_into_itself() {
        let bounds = Rect::new(0.0, 0.0, 800.0, 600.0);
        let mut workspace = Workspace {
            tabs: vec![0, 1],
            root: Some(Pane::Split {
                axis: Axis::Horizontal,
                size: 400.0,
                first: Box::new(Pane::single(0)),
                second: Box::new(Pane::single(1)),
            }),
            active: Some(0),
            zoomed: false,
        };
        assert!(!workspace.can_dock(0, 0, Side::Right, true));
        workspace.dock(0, 0, Side::Right, bounds, true);
        assert_eq!(workspace.visible(), [0, 1]);
        assert!(workspace.can_dock(1, 0, Side::Left, true));
    }

    #[test]
    fn restores_nested_panes_and_skips_missing_tabs() {
        let mut old = Workspace::default();
        for id in 0..3 {
            old.add(id);
        }
        let bounds = Rect::new(0.0, 0.0, 800.0, 600.0);
        old.dock(1, 2, Side::Left, bounds, false);
        old.dock(2, 1, Side::Bottom, bounds, false);
        let tree = old.snapshot(|id| ["a", "b", "c"][id]);
        let mut restored = Workspace::default();
        restored.add(0);
        restored.add(1);
        restored.restore(tree, Some(1), None, 0.0, false, |path| match path {
            "b" => Some(0),
            "c" => Some(1),
            _ => None,
        });
        assert_eq!(restored.visible(), [0, 1]);
        assert_eq!(restored.active, Some(1));
    }
}
