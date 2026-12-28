use std::{cmp::Ordering, collections::HashSet, rc::Rc};

use gpui::{App, Context, Pixels, SharedString, TextAlign, Window, div, prelude::*, px};
use gpui_component::{
    ActiveTheme, Icon, IconName, SelectionKey, Sizable,
    checkbox::Checkbox,
    h_flex,
    table::{Column, TableDelegate, TableState},
};
use kaemomi_core::{Archive, ArchiveTree, Entry, Node, NodeId, display_name, is_deceptive};

use crate::{strings, text};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Field {
    Name,
    Size,
    Kind,
    Modified,
    Packed,
    Ratio,
    Method,
    Attributes,
    Crc,
}

/// 見出しと初期の幅。チェックボックスの列は含まない
const FIELDS: [(Field, &str, f32); 9] = [
    (Field::Name, strings::COL_NAME, 250.),
    (Field::Size, strings::COL_SIZE, 95.),
    (Field::Kind, strings::COL_KIND, 120.),
    (Field::Modified, strings::COL_MODIFIED, 150.),
    (Field::Packed, strings::COL_PACKED, 95.),
    (Field::Ratio, strings::COL_RATIO, 70.),
    (Field::Method, strings::COL_METHOD, 80.),
    (Field::Attributes, strings::COL_ATTRIBUTES, 55.),
    (Field::Crc, strings::COL_CRC, 80.),
];
const CHECK_WIDTH: f32 = 36.;

/// 1つのフォルダの中身を示す一覧
pub struct FileList {
    archive: Option<Rc<Archive>>,
    dir: NodeId,
    rows: Vec<NodeId>,
    folder_count: usize,
    sort: (Field, bool),
    widths: Vec<Pixels>,
    /// 表が持つ選択状態の写し。行の描画中は表自身を参照できない
    selected: HashSet<NodeId>,
}

impl FileList {
    pub fn new() -> Self {
        let mut widths = vec![px(CHECK_WIDTH)];
        widths.extend(FIELDS.iter().map(|(_, _, width)| px(*width)));
        Self {
            archive: None,
            dir: ArchiveTree::ROOT,
            rows: Vec::new(),
            folder_count: 0,
            sort: (Field::Name, false),
            widths,
            selected: HashSet::new(),
        }
    }

    pub fn dir(&self) -> NodeId {
        self.dir
    }

    pub fn rows(&self) -> &[NodeId] {
        &self.rows
    }

    pub fn folder_count(&self) -> usize {
        self.folder_count
    }

    pub fn selected(&self) -> &HashSet<NodeId> {
        &self.selected
    }

    pub fn set_widths(&mut self, widths: Vec<Pixels>) {
        self.widths = widths;
    }

    pub fn set_selected(&mut self, rows: impl IntoIterator<Item = usize>) {
        self.selected = rows
            .into_iter()
            .filter_map(|row| self.rows.get(row).copied())
            .collect();
    }

    pub fn show(&mut self, archive: Option<Rc<Archive>>, dir: NodeId) {
        self.rows = archive
            .as_ref()
            .map(|archive| archive.tree.node(dir).children.clone())
            .unwrap_or_default();
        self.folder_count = archive.as_ref().map_or(0, |archive| {
            let is_dir = |id: &&NodeId| archive.tree.node(**id).is_dir;
            self.rows.iter().filter(is_dir).count()
        });
        self.archive = archive;
        self.dir = dir;
        self.selected.clear();
        self.apply_sort();
    }

    fn sort_by(&mut self, field: Field) {
        let (current, descending) = self.sort;
        self.sort = (field, current == field && !descending);
        self.apply_sort();
    }

    fn apply_sort(&mut self) {
        let Some(archive) = &self.archive else {
            return;
        };
        let (field, descending) = self.sort;
        let entry = |node: &Node| node.entry.map(|index| &archive.entries()[index]);
        let by_name = |&a: &NodeId, &b: &NodeId| {
            text::compare_names(&archive.tree.node(a).name, &archive.tree.node(b).name)
        };
        // 降順は全体を裏返す。フォルダは昇順で先頭、降順で末尾になる（L-02）
        match field {
            Field::Name => self.rows.sort_by(by_name),
            Field::Kind => {
                self.rows.sort_by_cached_key(|&id| {
                    let node = archive.tree.node(id);
                    (text::kind(node, entry(node)), node.name.to_lowercase())
                });
            }
            _ => self.rows.sort_by(|a, b| {
                let (x, y) = (archive.tree.node(*a), archive.tree.node(*b));
                compare(field, (x, entry(x)), (y, entry(y))).then_with(|| by_name(a, b))
            }),
        }
        self.rows.sort_by_key(|&id| !archive.tree.node(id).is_dir);
        if descending {
            self.rows.reverse();
        }
    }

    fn cell(&self, row: usize, col: usize) -> String {
        let (Some(archive), Some(&id)) = (&self.archive, self.rows.get(row)) else {
            return String::new();
        };
        let Some((field, ..)) = col.checked_sub(1).and_then(|i| FIELDS.get(i)) else {
            return String::new();
        };
        let node = archive.tree.node(id);
        let entry = node.entry.map(|index| &archive.entries()[index]);
        match field {
            Field::Name => display_name(&node.name),
            Field::Size => text::group_digits(node.size),
            Field::Kind => text::kind(node, entry),
            Field::Modified => entry
                .and_then(|e| e.modified)
                .map(text::date_time)
                .unwrap_or_default(),
            Field::Packed => node.packed_size.map(text::group_digits).unwrap_or_default(),
            Field::Ratio => text::ratio(node)
                .map(|ratio| format!("{}.{}%", ratio / 10, ratio % 10))
                .unwrap_or_default(),
            Field::Method => entry
                .filter(|_| !node.is_dir)
                .map(|e| e.method.to_string())
                .unwrap_or_default(),
            Field::Attributes => text::attributes(node, entry),
            Field::Crc => entry
                .and_then(|e| e.crc32)
                .map(|crc| format!("{crc:08X}"))
                .unwrap_or_default(),
        }
    }

    fn all_selected(&self) -> bool {
        !self.rows.is_empty() && self.selected.len() == self.rows.len()
    }
}

fn compare(field: Field, a: (&Node, Option<&Entry>), b: (&Node, Option<&Entry>)) -> Ordering {
    let ((x, a), (y, b)) = (a, b);
    match field {
        Field::Size => x.size.cmp(&y.size),
        Field::Packed => x.packed_size.cmp(&y.packed_size),
        Field::Ratio => text::ratio(x).cmp(&text::ratio(y)),
        Field::Modified => a.and_then(|e| e.modified).cmp(&b.and_then(|e| e.modified)),
        Field::Method => a.map(|e| &e.method).cmp(&b.map(|e| &e.method)),
        Field::Attributes => text::attributes(x, a).cmp(&text::attributes(y, b)),
        Field::Crc => a.and_then(|e| e.crc32).cmp(&b.and_then(|e| e.crc32)),
        // キャッシュしたキーや名前そのもので並べる
        Field::Name | Field::Kind => Ordering::Equal,
    }
}

impl TableDelegate for FileList {
    fn columns_count(&self, _: &App) -> usize {
        FIELDS.len() + 1
    }

    fn rows_count(&self, _: &App) -> usize {
        self.rows.len()
    }

    fn column(&self, col: usize, _: &App) -> Column {
        let width = self.widths[col];
        let Some((field, name, _)) = col.checked_sub(1).map(|i| FIELDS[i]) else {
            return Column::new("check", "").width(width).resizable(false);
        };
        let column = Column::new(format!("{field:?}"), name).width(width);
        match field {
            Field::Size | Field::Packed | Field::Ratio => column.text_right(),
            _ => column,
        }
    }

    fn row_key(&self, row: usize, _: &App) -> Option<SelectionKey> {
        self.rows.get(row).map(|&id| SelectionKey::from(id as u64))
    }

    fn render_th(
        &mut self,
        col: usize,
        _: &mut Window,
        cx: &mut Context<TableState<Self>>,
    ) -> impl IntoElement {
        let Some((field, name, _)) = col.checked_sub(1).map(|i| FIELDS[i]) else {
            let all = self.all_selected();
            return Checkbox::new("check-all")
                .checked(all)
                .on_change(cx.listener(move |table, _, _, cx| {
                    let count = if all { 0 } else { table.delegate().rows.len() };
                    table.set_selected_rows(0..count, cx);
                }))
                .into_any_element();
        };
        let right = self.column(col, cx).align == TextAlign::Right;
        let (sorted, descending) = self.sort;
        h_flex()
            .id(("sort", col))
            .size_full()
            .gap_1()
            .when(right, |this| this.justify_end())
            .child(name)
            .when(sorted == field, |this| {
                this.child(
                    Icon::new(if descending {
                        IconName::ChevronDown
                    } else {
                        IconName::ChevronUp
                    })
                    .xsmall(),
                )
            })
            .on_click(cx.listener(move |table, _, _, cx| {
                table.delegate_mut().sort_by(field);
                table.refresh(cx);
                cx.notify();
            }))
            .into_any_element()
    }

    fn render_td(
        &mut self,
        row: usize,
        col: usize,
        _: &mut Window,
        cx: &mut Context<TableState<Self>>,
    ) -> impl IntoElement {
        let (Some(archive), Some(&id)) = (&self.archive, self.rows.get(row)) else {
            return div().into_any_element();
        };
        if col == 0 {
            let checked = self.selected.contains(&id);
            return div()
                .id(("check-cell", row))
                .size_full()
                .flex()
                .items_center()
                // 行のクリックとして扱われると、ほかの選択が外れてしまう
                .on_click(|_, _, cx| cx.stop_propagation())
                .child(
                    Checkbox::new(("check", row))
                        .checked(checked)
                        .on_change(cx.listener(move |table, &checked: &bool, _, cx| {
                            let mut rows = table.selected_rows(cx);
                            rows.retain(|&r| r != row);
                            if checked {
                                rows.push(row);
                            }
                            table.set_selected_rows(rows, cx);
                        })),
                )
                .into_any_element();
        }
        let content: SharedString = self.cell(row, col).into();
        if col != 1 {
            return div().truncate().child(content).into_any_element();
        }
        let node = archive.tree.node(id);
        h_flex()
            .gap_1p5()
            .min_w_0()
            .child(
                Icon::new(if node.is_dir {
                    IconName::Folder
                } else {
                    IconName::File
                })
                .small()
                .flex_shrink_0(),
            )
            .child(
                div()
                    .min_w_0()
                    .truncate()
                    .when(is_deceptive(&node.name), |this| {
                        this.text_color(cx.theme().danger)
                    })
                    .child(content),
            )
            .into_any_element()
    }

    fn cell_label(&self, row: usize, col: usize, _: &App) -> Option<SharedString> {
        Some(self.cell(row, col).into())
    }

    fn render_empty(
        &mut self,
        _: &mut Window,
        cx: &mut Context<TableState<Self>>,
    ) -> impl IntoElement {
        h_flex()
            .size_full()
            .justify_center()
            .text_color(cx.theme().muted_foreground)
            .child(if self.archive.is_some() {
                strings::EMPTY_FOLDER
            } else {
                strings::DROP_HINT
            })
    }
}
