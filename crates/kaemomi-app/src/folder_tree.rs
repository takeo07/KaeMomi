use std::{collections::HashSet, rc::Rc};

use gpui::{
    App, ClickEvent, Context, EventEmitter, FocusHandle, Focusable, KeyBinding, ScrollStrategy,
    SharedString, UniformListScrollHandle, Window, div, prelude::*, px, uniform_list,
};
use gpui_component::{ActiveTheme, Icon, IconName, Sizable, h_flex, scroll::ScrollableElement};
use kaemomi_core::{Archive, ArchiveTree, NodeId, display_name};

use crate::text::compare_names;

const CONTEXT: &str = "FolderTree";
/// これより深い階層は、同じ字下げのまま並べる
const MAX_INDENT: usize = 32;

gpui::actions!(folder_tree, [Previous, Next, Collapse, Expand]);

pub fn init(cx: &mut App) {
    cx.bind_keys([
        KeyBinding::new("up", Previous, Some(CONTEXT)),
        KeyBinding::new("down", Next, Some(CONTEXT)),
        KeyBinding::new("left", Collapse, Some(CONTEXT)),
        KeyBinding::new("right", Expand, Some(CONTEXT)),
    ]);
}

/// 利用者がフォルダを選んだ
pub struct FolderSelected(pub NodeId);

struct Row {
    id: NodeId,
    depth: usize,
    has_children: bool,
}

pub struct FolderTree {
    archive: Option<Rc<Archive>>,
    root_name: SharedString,
    expanded: HashSet<NodeId>,
    selected: NodeId,
    rows: Vec<Row>,
    scroll: UniformListScrollHandle,
    focus: FocusHandle,
}

impl EventEmitter<FolderSelected> for FolderTree {}

impl Focusable for FolderTree {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl FolderTree {
    pub fn new(cx: &mut Context<Self>) -> Self {
        Self {
            archive: None,
            root_name: SharedString::default(),
            expanded: HashSet::new(),
            selected: ArchiveTree::ROOT,
            rows: Vec::new(),
            scroll: UniformListScrollHandle::new(),
            focus: cx.focus_handle(),
        }
    }

    pub fn set_archive(
        &mut self,
        archive: Option<Rc<Archive>>,
        root_name: &str,
        cx: &mut Context<Self>,
    ) {
        self.archive = archive;
        self.root_name = display_name(root_name).into();
        self.expanded = HashSet::from([ArchiveTree::ROOT]);
        self.selected = ArchiveTree::ROOT;
        self.rebuild_rows();
        cx.notify();
    }

    /// 選択を移し、見える位置まで開く。[`FolderSelected`] は出さない
    pub fn reveal(&mut self, id: NodeId, cx: &mut Context<Self>) {
        let Some(archive) = &self.archive else {
            return;
        };
        self.selected = id;
        let mut parent = archive.tree.node(id).parent;
        let mut opened = false;
        while let Some(id) = parent {
            opened |= self.expanded.insert(id);
            parent = archive.tree.node(id).parent;
        }
        if opened {
            self.rebuild_rows();
        }
        if let Some(index) = self.selected_index() {
            self.scroll.scroll_to_item(index, ScrollStrategy::Nearest);
        }
        cx.notify();
    }

    fn rebuild_rows(&mut self) {
        self.rows.clear();
        let Some(archive) = &self.archive else {
            return;
        };
        let tree = &archive.tree;
        let mut stack = vec![(ArchiveTree::ROOT, 0)];
        while let Some((id, depth)) = stack.pop() {
            let children = &tree.node(id).children;
            let mut folders = children.iter().copied().filter(|&id| tree.node(id).is_dir);
            if self.expanded.contains(&id) {
                let mut folders: Vec<_> = folders.collect();
                // 後ろから取り出すので逆順に積む
                folders.sort_by(|&a, &b| compare_names(&tree.node(b).name, &tree.node(a).name));
                self.rows.push(Row {
                    id,
                    depth,
                    has_children: !folders.is_empty(),
                });
                stack.extend(folders.into_iter().map(|id| (id, depth + 1)));
            } else {
                self.rows.push(Row {
                    id,
                    depth,
                    has_children: folders.next().is_some(),
                });
            }
        }
    }

    fn selected_index(&self) -> Option<usize> {
        self.rows.iter().position(|row| row.id == self.selected)
    }

    fn select(&mut self, id: NodeId, cx: &mut Context<Self>) {
        self.reveal(id, cx);
        cx.emit(FolderSelected(id));
    }

    fn set_expanded(&mut self, id: NodeId, expanded: bool, cx: &mut Context<Self>) {
        if expanded {
            self.expanded.insert(id);
        } else {
            self.expanded.remove(&id);
        }
        self.rebuild_rows();
        // 選択中のフォルダが隠れたら、閉じたフォルダを選ぶ
        if self.selected_index().is_none() {
            self.select(id, cx);
        }
        cx.notify();
    }

    fn move_selection(&mut self, forward: bool, cx: &mut Context<Self>) {
        let Some(index) = self.selected_index() else {
            return;
        };
        let next = if forward {
            Some(index + 1)
        } else {
            index.checked_sub(1)
        };
        if let Some(row) = next.and_then(|i| self.rows.get(i)) {
            self.select(row.id, cx);
        }
    }

    fn collapse(&mut self, _: &Collapse, _: &mut Window, cx: &mut Context<Self>) {
        let Some(row) = self.selected_index().map(|i| &self.rows[i]) else {
            return;
        };
        if row.has_children && self.expanded.contains(&row.id) {
            self.set_expanded(row.id, false, cx);
        } else if let Some(archive) = &self.archive
            && let Some(parent) = archive.tree.node(row.id).parent
        {
            self.select(parent, cx);
        }
    }

    fn expand(&mut self, _: &Expand, _: &mut Window, cx: &mut Context<Self>) {
        let Some(row) = self.selected_index().map(|i| &self.rows[i]) else {
            return;
        };
        if !row.has_children {
            return;
        }
        if self.expanded.contains(&row.id) {
            self.move_selection(true, cx);
        } else {
            self.set_expanded(row.id, true, cx);
        }
    }

    fn render_row(&self, index: usize, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let row = &self.rows[index];
        let id = row.id;
        let expanded = self.expanded.contains(&id);
        let is_selected = id == self.selected;
        let name = match &self.archive {
            Some(archive) if id != ArchiveTree::ROOT => {
                display_name(&archive.tree.node(id).name).into()
            }
            _ => self.root_name.clone(),
        };
        let theme = cx.theme();
        let (selected_bg, hover_bg) = (theme.list_active, theme.list_hover);

        h_flex()
            .id(("folder", id))
            .h(px(24.))
            .w_full()
            .pl(px(4. + 14. * row.depth.min(MAX_INDENT) as f32))
            .pr_2()
            .gap_1()
            .when(is_selected, |this| this.bg(selected_bg))
            .when(!is_selected, |this| this.hover(|style| style.bg(hover_bg)))
            .on_click(cx.listener(move |this, event: &ClickEvent, window, cx| {
                this.focus.focus(window, cx);
                if event.click_count() == 2 {
                    let expanded = this.expanded.contains(&id);
                    this.set_expanded(id, !expanded, cx);
                } else {
                    this.select(id, cx);
                }
            }))
            .child(
                div()
                    .id("toggle")
                    .size_4()
                    .flex_shrink_0()
                    .when(row.has_children, |this| {
                        this.child(
                            Icon::new(if expanded {
                                IconName::ChevronDown
                            } else {
                                IconName::ChevronRight
                            })
                            .small(),
                        )
                        .on_click(cx.listener(move |this, _, _, cx| {
                            cx.stop_propagation();
                            this.set_expanded(id, !expanded, cx);
                        }))
                    }),
            )
            .child(
                Icon::new(if id == ArchiveTree::ROOT {
                    IconName::Inbox
                } else if expanded && row.has_children {
                    IconName::FolderOpen
                } else {
                    IconName::Folder
                })
                .small()
                .flex_shrink_0(),
            )
            .child(div().min_w_0().truncate().child(name))
    }
}

impl Render for FolderTree {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .id("folder-tree")
            .key_context(CONTEXT)
            .track_focus(&self.focus)
            .text_sm()
            .on_action(cx.listener(|this, _: &Previous, _, cx| this.move_selection(false, cx)))
            .on_action(cx.listener(|this, _: &Next, _, cx| this.move_selection(true, cx)))
            .on_action(cx.listener(Self::collapse))
            .on_action(cx.listener(Self::expand))
            .relative()
            .size_full()
            .child(
                uniform_list(
                    "folders",
                    self.rows.len(),
                    cx.processor(|this, range: std::ops::Range<usize>, _, cx| {
                        range
                            .map(|index| this.render_row(index, cx))
                            .collect::<Vec<_>>()
                    }),
                )
                .track_scroll(&self.scroll)
                .size_full(),
            )
            .vertical_scrollbar(&self.scroll)
    }
}
