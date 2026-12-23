//! Zoidium editor layouts (Clipmaker 3, CM3 Centered, Video Editor 2, VE2 Centered,
//! VE2 Centered 2) and the sidebar tab arrangement shared by the left and right sidebars.

use std::collections::BTreeSet;

use super::panels::SideTab;

/// Zoidium editor layout (Settings → Editor layout).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum EditorLayout {
    /// Sidebar on the left, viewport over the timeline on the right (Panzoid Clipmaker 3).
    #[default]
    Clipmaker,
    /// Clipmaker 3 with a second sidebar on the right of the viewport.
    ClipmakerCentered,
    /// Sidebar and viewport on top, full-width timeline below (Panzoid Video Editor 2).
    VideoEditor,
    /// Video Editor 2 with a second sidebar on the right of the viewport.
    VideoEditorCentered,
    /// Video Editor 2 with a full-height right sidebar.
    VideoEditorCentered2,
}

impl EditorLayout {
    pub const ALL: [Self; 5] = [
        Self::Clipmaker,
        Self::ClipmakerCentered,
        Self::VideoEditor,
        Self::VideoEditorCentered,
        Self::VideoEditorCentered2,
    ];

    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Clipmaker => "Clipmaker 3",
            Self::ClipmakerCentered => "CM3 Centered",
            Self::VideoEditor => "Video Editor 2",
            Self::VideoEditorCentered => "VE2 Centered",
            Self::VideoEditorCentered2 => "VE2 Centered 2",
        }
    }

    /// Stable preferences key.
    #[must_use]
    pub const fn key(self) -> &'static str {
        match self {
            Self::Clipmaker => "clipmaker",
            Self::ClipmakerCentered => "clipmaker-centered",
            Self::VideoEditor => "video-editor",
            Self::VideoEditorCentered => "video-editor-centered",
            Self::VideoEditorCentered2 => "video-editor-centered-2",
        }
    }

    #[must_use]
    pub const fn description(self) -> &'static str {
        match self {
            Self::Clipmaker => "Sidebar on the left; viewport above the timeline.",
            Self::ClipmakerCentered => {
                "Viewport in the middle with a second sidebar on the right. \
                 Right-click a sidebar tab to move it between sidebars."
            }
            Self::VideoEditor => "Sidebar beside the viewport; full-width timeline at the bottom.",
            Self::VideoEditorCentered => {
                "Full-width timeline with the viewport between two sidebars. \
                 Right-click a sidebar tab to move it between sidebars."
            }
            Self::VideoEditorCentered2 => {
                "Full-height right sidebar; the timeline spans the left sidebar and viewport. \
                 Right-click a sidebar tab to move it between sidebars."
            }
        }
    }

    /// Parses a saved key or label.
    #[must_use]
    pub fn from_saved(value: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|layout| layout.key() == value || layout.label() == value)
    }

    /// Whether the layout shows the right sidebar.
    #[must_use]
    pub const fn has_right_sidebar(self) -> bool {
        matches!(
            self,
            Self::ClipmakerCentered | Self::VideoEditorCentered | Self::VideoEditorCentered2
        )
    }

    /// Whether the timeline sits below the sidebar (Video Editor 2 family).
    #[must_use]
    #[cfg(test)]
    pub const fn is_video_editor(self) -> bool {
        matches!(
            self,
            Self::VideoEditor | Self::VideoEditorCentered | Self::VideoEditorCentered2
        )
    }
}

/// One of the two workspace sidebars.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum SidebarSide {
    #[default]
    Left,
    Right,
}

impl SidebarSide {
    #[must_use]
    pub const fn index(self) -> usize {
        match self {
            Self::Left => 0,
            Self::Right => 1,
        }
    }

    #[must_use]
    pub const fn other(self) -> Self {
        match self {
            Self::Left => Self::Right,
            Self::Right => Self::Left,
        }
    }

    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Left => "left",
            Self::Right => "right",
        }
    }
}

/// A sidebar-tab context-menu move.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TabMove {
    Top,
    Up,
    Down,
    Bottom,
}

/// Parses a [`SideTab`] from its title.
#[must_use]
pub fn side_tab_from_title(title: &str) -> Option<SideTab> {
    SideTab::ALL.into_iter().find(|tab| tab.title() == title)
}

/// Sidebar tab arrangement: one user order for all tabs plus the set of tabs placed in the
/// right sidebar. Layouts without a right sidebar show every tab on the left in this order.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct SidebarTabs {
    order: Vec<SideTab>,
    right: BTreeSet<usize>,
}

impl Default for SidebarTabs {
    fn default() -> Self {
        Self {
            order: SideTab::ALL.to_vec(),
            right: Self::DEFAULT_RIGHT
                .iter()
                .map(|tab| tab_index(*tab))
                .collect(),
        }
    }
}

fn tab_index(tab: SideTab) -> usize {
    SideTab::ALL
        .iter()
        .position(|t| *t == tab)
        .unwrap_or_default()
}

impl SidebarTabs {
    /// Tabs Zoidium places in the right sidebar by default.
    pub const DEFAULT_RIGHT: [SideTab; 2] = [SideTab::Objects, SideTab::Effects];

    /// Builds an arrangement from saved tab titles (unknown titles are ignored, missing tabs
    /// are appended in the default order). An empty `right` falls back to the default.
    #[must_use]
    pub fn from_saved(order: &[String], right: &[String]) -> Self {
        let mut tabs = Self::default();
        let mut seen = Vec::new();
        for tab in order.iter().filter_map(|t| side_tab_from_title(t)) {
            if !seen.contains(&tab) {
                seen.push(tab);
            }
        }
        for tab in SideTab::ALL {
            if !seen.contains(&tab) {
                seen.push(tab);
            }
        }
        tabs.order = seen;
        let right: BTreeSet<usize> = right
            .iter()
            .filter_map(|t| side_tab_from_title(t))
            .map(tab_index)
            .collect();
        if !right.is_empty() && right.len() < SideTab::ALL.len() {
            tabs.right = right;
        }
        tabs
    }

    /// Tab titles in the saved order.
    #[must_use]
    pub fn order_titles(&self) -> Vec<String> {
        self.order.iter().map(|t| t.title().to_owned()).collect()
    }

    /// Titles of the tabs placed in the right sidebar.
    #[must_use]
    pub fn right_titles(&self) -> Vec<String> {
        self.order
            .iter()
            .filter(|t| self.right.contains(&tab_index(**t)))
            .map(|t| t.title().to_owned())
            .collect()
    }

    /// The side `tab` is shown in for `layout`.
    #[must_use]
    pub fn side_of(&self, tab: SideTab, layout: EditorLayout) -> SidebarSide {
        if layout.has_right_sidebar() && self.right.contains(&tab_index(tab)) {
            SidebarSide::Right
        } else {
            SidebarSide::Left
        }
    }

    /// Tabs shown in `side` for `layout` (hiding `Assets` when the asset manager is off).
    #[must_use]
    pub fn tabs(
        &self,
        side: SidebarSide,
        layout: EditorLayout,
        assets_enabled: bool,
    ) -> Vec<SideTab> {
        self.order
            .iter()
            .copied()
            .filter(|tab| assets_enabled || *tab != SideTab::Assets)
            .filter(|tab| self.side_of(*tab, layout) == side)
            .collect()
    }

    /// Whether `mv` would change the position of `tab` in its sidebar.
    #[must_use]
    pub fn can_move(
        &self,
        tab: SideTab,
        mv: TabMove,
        layout: EditorLayout,
        assets_enabled: bool,
    ) -> bool {
        let side = self.side_of(tab, layout);
        let tabs = self.tabs(side, layout, assets_enabled);
        let Some(pos) = tabs.iter().position(|t| *t == tab) else {
            return false;
        };
        match mv {
            TabMove::Top | TabMove::Up => pos > 0,
            TabMove::Down | TabMove::Bottom => pos + 1 < tabs.len(),
        }
    }

    /// Moves `tab` within its sidebar.
    pub fn move_tab(
        &mut self,
        tab: SideTab,
        mv: TabMove,
        layout: EditorLayout,
        assets_enabled: bool,
    ) {
        if !self.can_move(tab, mv, layout, assets_enabled) {
            return;
        }
        let side = self.side_of(tab, layout);
        let tabs = self.tabs(side, layout, assets_enabled);
        let pos = tabs.iter().position(|t| *t == tab).unwrap_or_default();
        let anchor = match mv {
            TabMove::Top => tabs[0],
            TabMove::Up => tabs[pos - 1],
            TabMove::Down => tabs[pos + 1],
            TabMove::Bottom => tabs[tabs.len() - 1],
        };
        let Some(from) = self.order.iter().position(|t| *t == tab) else {
            return;
        };
        self.order.remove(from);
        let anchor_pos = self
            .order
            .iter()
            .position(|t| *t == anchor)
            .unwrap_or_default();
        let insert_at = match mv {
            TabMove::Top | TabMove::Up => anchor_pos,
            TabMove::Down | TabMove::Bottom => anchor_pos + 1,
        };
        self.order.insert(insert_at.min(self.order.len()), tab);
    }

    /// Whether `tab` can move to the other sidebar (each sidebar keeps at least one tab).
    #[must_use]
    pub fn can_transfer(&self, tab: SideTab, layout: EditorLayout, assets_enabled: bool) -> bool {
        layout.has_right_sidebar()
            && self
                .tabs(self.side_of(tab, layout), layout, assets_enabled)
                .len()
                > 1
    }

    /// Moves `tab` to the bottom of the other sidebar.
    pub fn transfer(&mut self, tab: SideTab, layout: EditorLayout, assets_enabled: bool) {
        if !self.can_transfer(tab, layout, assets_enabled) {
            return;
        }
        let target = self.side_of(tab, layout).other();
        let idx = tab_index(tab);
        match target {
            SidebarSide::Right => {
                self.right.insert(idx);
            }
            SidebarSide::Left => {
                self.right.remove(&idx);
            }
        }
        // Append after the last tab already in the target sidebar.
        let target_tabs = self.tabs(target, layout, true);
        if let Some(last) = target_tabs.iter().copied().rfind(|t| *t != tab)
            && let Some(from) = self.order.iter().position(|t| *t == tab)
        {
            self.order.remove(from);
            let at = self
                .order
                .iter()
                .position(|t| *t == last)
                .unwrap_or_default()
                + 1;
            self.order.insert(at.min(self.order.len()), tab);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn layouts_round_trip_and_flags() {
        for layout in EditorLayout::ALL {
            assert_eq!(EditorLayout::from_saved(layout.key()), Some(layout));
            assert_eq!(EditorLayout::from_saved(layout.label()), Some(layout));
        }
        assert!(!EditorLayout::Clipmaker.has_right_sidebar());
        assert!(EditorLayout::VideoEditorCentered2.has_right_sidebar());
        assert!(EditorLayout::VideoEditor.is_video_editor());
        assert!(!EditorLayout::ClipmakerCentered.is_video_editor());
    }

    #[test]
    fn default_arrangement_puts_objects_and_effects_right_only_when_centered() {
        let tabs = SidebarTabs::default();
        let single = tabs.tabs(SidebarSide::Left, EditorLayout::Clipmaker, true);
        assert_eq!(single, SideTab::ALL.to_vec());
        assert!(
            tabs.tabs(SidebarSide::Right, EditorLayout::Clipmaker, true)
                .is_empty()
        );
        let right = tabs.tabs(SidebarSide::Right, EditorLayout::ClipmakerCentered, true);
        assert_eq!(right, vec![SideTab::Objects, SideTab::Effects]);
        let left = tabs.tabs(SidebarSide::Left, EditorLayout::ClipmakerCentered, false);
        assert!(!left.contains(&SideTab::Objects));
        assert!(!left.contains(&SideTab::Assets));
    }

    #[test]
    fn move_within_sidebar() {
        let mut tabs = SidebarTabs::default();
        let layout = EditorLayout::ClipmakerCentered;
        tabs.move_tab(SideTab::Effects, TabMove::Top, layout, true);
        assert_eq!(
            tabs.tabs(SidebarSide::Right, layout, true),
            vec![SideTab::Effects, SideTab::Objects]
        );
        assert!(!tabs.can_move(SideTab::Effects, TabMove::Up, layout, true));
        tabs.move_tab(SideTab::Settings, TabMove::Top, layout, true);
        assert_eq!(
            tabs.tabs(SidebarSide::Left, layout, true)[0],
            SideTab::Settings
        );
        tabs.move_tab(SideTab::Settings, TabMove::Down, layout, true);
        assert_eq!(
            tabs.tabs(SidebarSide::Left, layout, true)[1],
            SideTab::Settings
        );
        tabs.move_tab(SideTab::Media, TabMove::Bottom, layout, true);
        assert_eq!(
            tabs.tabs(SidebarSide::Left, layout, true).last(),
            Some(&SideTab::Media)
        );
    }

    #[test]
    fn transfer_keeps_one_tab_per_side_and_round_trips() {
        let mut tabs = SidebarTabs::default();
        let layout = EditorLayout::VideoEditorCentered;
        assert!(!tabs.can_transfer(SideTab::Media, EditorLayout::Clipmaker, true));
        tabs.transfer(SideTab::Media, layout, true);
        assert_eq!(
            tabs.tabs(SidebarSide::Right, layout, true),
            vec![SideTab::Objects, SideTab::Effects, SideTab::Media]
        );
        tabs.transfer(SideTab::Objects, layout, true);
        tabs.transfer(SideTab::Effects, layout, true);
        assert!(!tabs.can_transfer(SideTab::Media, layout, true));

        let saved = SidebarTabs::from_saved(&tabs.order_titles(), &tabs.right_titles());
        assert_eq!(saved, tabs);
        let fallback = SidebarTabs::from_saved(&["Bogus".to_owned()], &[]);
        assert_eq!(fallback, SidebarTabs::default());
    }
}
