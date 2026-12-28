use std::{
    path::{Path, PathBuf},
    rc::Rc,
    sync::Arc,
    time::Duration,
};

use gpui::{
    App, Context, Entity, ExternalPaths, FocusHandle, Focusable, KeyBinding, Menu, MenuItem,
    PathPromptOptions, SharedString, Subscription, Task, Window, div, prelude::*, px,
};
use gpui_component::{
    ActiveTheme, Disableable, GlobalState, Icon, IconName, SelectionChange, Sizable, WindowExt,
    button::{Button, ButtonVariants},
    h_flex,
    menu::AppMenuBar,
    resizable::{h_resizable, resizable_panel},
    separator::Separator,
    spinner::Spinner,
    status_bar::StatusBar,
    table::{DataTable, TableEvent, TableState},
    v_flex,
};
use kaemomi_core::{
    Archive, ArchiveTree, Error, JobContext, NodeId, OpenOptions, Registry, display_name,
};

use crate::{
    file_list::FileList,
    folder_tree::{FolderSelected, FolderTree},
    strings, text,
};

const CONTEXT: &str = "MainWindow";
const LIST_CONTEXT: &str = "FileList";

gpui::actions!(
    kaemomi,
    [
        Open,
        Close,
        Quit,
        SelectAll,
        GoUp,
        OpenSelected,
        Refresh,
        ToggleTree,
        CancelJob,
        About
    ]
);

pub fn init(cx: &mut App) {
    cx.bind_keys([
        KeyBinding::new("ctrl-o", Open, Some(CONTEXT)),
        KeyBinding::new("ctrl-a", SelectAll, Some(CONTEXT)),
        KeyBinding::new("f5", Refresh, Some(CONTEXT)),
        KeyBinding::new("backspace", GoUp, Some(CONTEXT)),
        KeyBinding::new("escape", CancelJob, Some(CONTEXT)),
        KeyBinding::new("enter", OpenSelected, Some(LIST_CONTEXT)),
    ]);
    let menus = [
        Menu::new(strings::MENU_FILE).items([
            MenuItem::action(strings::OPEN, Open),
            MenuItem::action(strings::CLOSE, Close),
            MenuItem::separator(),
            MenuItem::action(strings::QUIT, Quit),
        ]),
        Menu::new(strings::MENU_EDIT).items([MenuItem::action(strings::SELECT_ALL, SelectAll)]),
        Menu::new(strings::MENU_VIEW).items([
            MenuItem::action(strings::GO_UP, GoUp),
            MenuItem::action(strings::REFRESH, Refresh),
            MenuItem::separator(),
            MenuItem::action(strings::TOGGLE_TREE, ToggleTree),
        ]),
        Menu::new(strings::MENU_HELP).items([MenuItem::action(strings::ABOUT, About)]),
    ];
    GlobalState::global_mut(cx).set_app_menus(menus.map(Menu::owned).into());
}

struct Opened {
    path: PathBuf,
    archive: Rc<Archive>,
}

struct Loading {
    name: String,
    ctx: JobContext,
    _tasks: [Task<()>; 2],
}

impl Drop for Loading {
    fn drop(&mut self) {
        self.ctx.cancel();
    }
}

pub struct MainWindow {
    registry: Arc<Registry>,
    opened: Option<Opened>,
    loading: Option<Loading>,
    show_tree: bool,
    menu_bar: Entity<AppMenuBar>,
    tree: Entity<FolderTree>,
    table: Entity<TableState<FileList>>,
    focus: FocusHandle,
    _subscriptions: Vec<Subscription>,
}

impl Focusable for MainWindow {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl MainWindow {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let tree = cx.new(FolderTree::new);
        let table = cx.new(|cx| {
            TableState::new(FileList::new(), window, cx)
                .multiple(true)
                .col_selectable(false)
                .col_movable(false)
                .loop_selection(false)
        });
        let selection = table.read(cx).selection_events().clone();
        let subscriptions = vec![
            cx.subscribe(&tree, |this, _, event: &FolderSelected, cx| {
                this.show_dir(event.0, cx);
            }),
            cx.subscribe(&selection, |this, _, _: &SelectionChange, cx| {
                this.table.update(cx, |table, cx| {
                    let rows = table.selected_rows(cx);
                    table.delegate_mut().set_selected(rows);
                    cx.notify();
                });
                cx.notify();
            }),
            cx.subscribe(&table, |this, _, event: &TableEvent, cx| match event {
                TableEvent::DoubleClickedRow(row) => this.open_row(*row, cx),
                TableEvent::ColumnWidthsChanged(widths) => this.table.update(cx, |table, _| {
                    table.delegate_mut().set_widths(widths.clone());
                }),
                _ => {}
            }),
        ];
        let this = Self {
            registry: Arc::new(Registry::standard()),
            opened: None,
            loading: None,
            show_tree: true,
            menu_bar: AppMenuBar::new(cx),
            tree,
            table,
            focus: cx.focus_handle(),
            _subscriptions: subscriptions,
        };
        this.focus.focus(window, cx);
        this.update_title(window);
        this
    }

    /// 書庫を別スレッドで開く。それまで開いていた書庫は、成功するまで残す
    pub fn open(&mut self, path: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        let ctx = JobContext::new();
        let work = cx.background_spawn({
            let (registry, path, ctx) = (self.registry.clone(), path.clone(), ctx.clone());
            async move { registry.open(&path, &OpenOptions::default(), &ctx) }
        });
        let name = display_name(&file_name(&path));
        let finish = cx.spawn_in(window, async move |this, cx| {
            let result = work.await;
            this.update_in(cx, |this, window, cx| this.finish(path, result, window, cx))
                .ok();
        });
        let progress = cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(200))
                    .await;
                if this.update(cx, |_, cx| cx.notify()).is_err() {
                    break;
                }
            }
        });
        // 前の読み込みは、ここで破棄されて中断する
        self.loading = Some(Loading {
            name,
            ctx,
            _tasks: [finish, progress],
        });
        cx.notify();
    }

    fn finish(
        &mut self,
        path: PathBuf,
        result: kaemomi_core::Result<Archive>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.loading = None;
        match result {
            Ok(archive) => {
                // 同じ書庫を読み直したときは、見ていたフォルダに戻る
                let current: Vec<String> = match &self.opened {
                    Some(opened) if opened.path == path => {
                        let dir = self.table.read(cx).delegate().dir();
                        let names = opened.archive.tree.path(dir);
                        names.into_iter().map(str::to_owned).collect()
                    }
                    _ => Vec::new(),
                };
                let dir = archive.tree.find_dir(&current);
                self.set_opened(
                    Some(Opened {
                        path,
                        archive: Rc::new(archive),
                    }),
                    dir,
                    window,
                    cx,
                );
                self.table.focus_handle(cx).focus(window, cx);
            }
            Err(Error::Cancelled) => {}
            Err(error) => {
                let detail = format!(
                    "{}\n{}",
                    display_name(&path.to_string_lossy()),
                    strings::error(&error)
                );
                show_message(strings::CANNOT_OPEN, detail, window, cx);
            }
        }
        cx.notify();
    }

    fn set_opened(
        &mut self,
        opened: Option<Opened>,
        dir: NodeId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let archive = opened.as_ref().map(|opened| opened.archive.clone());
        let name = opened.as_ref().map(|opened| file_name(&opened.path));
        self.opened = opened;
        self.tree.update(cx, |tree, cx| {
            tree.set_archive(archive, &name.unwrap_or_default(), cx);
        });
        self.navigate(dir, cx);
        self.update_title(window);
    }

    fn update_title(&self, window: &mut Window) {
        let title = match &self.opened {
            Some(opened) => format!(
                "{} [{}]",
                display_name(&opened.path.to_string_lossy()),
                opened.archive.format.name
            ),
            None => strings::UNTITLED.to_owned(),
        };
        window.set_window_title(&format!("{title} - {}", strings::APP_NAME));
    }

    /// 一覧とツリーの両方を `dir` に移す
    fn navigate(&mut self, dir: NodeId, cx: &mut Context<Self>) {
        self.tree.update(cx, |tree, cx| tree.reveal(dir, cx));
        self.show_dir(dir, cx);
    }

    fn show_dir(&mut self, dir: NodeId, cx: &mut Context<Self>) {
        let archive = self.opened.as_ref().map(|opened| opened.archive.clone());
        self.table.update(cx, |table, cx| {
            table.clear_selection(cx);
            table.delegate_mut().show(archive, dir);
            table.refresh(cx);
            table.scroll_to_row(0, cx);
        });
        cx.notify();
    }

    fn open_row(&mut self, row: usize, cx: &mut Context<Self>) {
        let Some(opened) = &self.opened else {
            return;
        };
        let id = self.table.read(cx).delegate().rows().get(row).copied();
        if let Some(id) = id
            && opened.archive.tree.node(id).is_dir
        {
            self.navigate(id, cx);
        }
    }

    fn parent_dir(&self, cx: &App) -> Option<NodeId> {
        let dir = self.table.read(cx).delegate().dir();
        self.opened.as_ref()?.archive.tree.node(dir).parent
    }

    fn on_open(&mut self, _: &Open, window: &mut Window, cx: &mut Context<Self>) {
        let paths = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: None,
        });
        cx.spawn_in(window, async move |this, cx| {
            if let Ok(Ok(Some(paths))) = paths.await
                && let Some(path) = paths.into_iter().next()
            {
                this.update_in(cx, |this, window, cx| this.open(path, window, cx))
                    .ok();
            }
        })
        .detach();
    }

    fn on_close(&mut self, _: &Close, window: &mut Window, cx: &mut Context<Self>) {
        self.loading = None;
        self.set_opened(None, ArchiveTree::ROOT, window, cx);
    }

    fn on_refresh(&mut self, _: &Refresh, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(opened) = &self.opened {
            self.open(opened.path.clone(), window, cx);
        }
    }

    fn on_go_up(&mut self, _: &GoUp, _: &mut Window, cx: &mut Context<Self>) {
        let Some(parent) = self.parent_dir(cx) else {
            return;
        };
        let from = self.table.read(cx).delegate().dir();
        self.navigate(parent, cx);
        // 元いたフォルダを選んでおく
        self.table.update(cx, |table, cx| {
            if let Some(row) = table.delegate().rows().iter().position(|&id| id == from) {
                table.set_selected_rows([row], cx);
                table.scroll_to_row(row, cx);
            }
        });
    }

    fn on_open_selected(&mut self, _: &OpenSelected, _: &mut Window, cx: &mut Context<Self>) {
        if let [row] = self.table.read(cx).selected_rows(cx)[..] {
            self.open_row(row, cx);
        }
    }

    fn on_select_all(&mut self, _: &SelectAll, window: &mut Window, cx: &mut Context<Self>) {
        self.table.update(cx, |table, cx| {
            let count = table.delegate().rows().len();
            table.set_selected_rows(0..count, cx);
        });
        self.table.focus_handle(cx).focus(window, cx);
    }

    fn on_toggle_tree(&mut self, _: &ToggleTree, _: &mut Window, cx: &mut Context<Self>) {
        self.show_tree = !self.show_tree;
        cx.notify();
    }

    fn on_cancel(&mut self, _: &CancelJob, _: &mut Window, cx: &mut Context<Self>) {
        if self.loading.take().is_some() {
            cx.notify();
        }
    }

    fn on_about(&mut self, _: &About, window: &mut Window, cx: &mut Context<Self>) {
        let version = format!("{} {}", strings::APP_NAME, env!("CARGO_PKG_VERSION"));
        show_message(strings::ABOUT, version, window, cx);
    }

    fn render_toolbar(&self, cx: &Context<Self>) -> impl IntoElement + use<> {
        let button = |id: &'static str, icon: IconName, label: &'static str| {
            Button::new(id).ghost().small().icon(icon).label(label)
        };
        h_flex()
            .px_2()
            .py_1()
            .gap_1()
            .border_b_1()
            .border_color(cx.theme().border)
            .child(
                button("open", IconName::FolderOpen, strings::OPEN)
                    .on_click(cx.listener(|this, _, window, cx| this.on_open(&Open, window, cx))),
            )
            .child(Separator::vertical().h_4())
            .child(
                button("up", IconName::ArrowUp, strings::GO_UP)
                    .disabled(self.parent_dir(cx).is_none())
                    .on_click(cx.listener(|this, _, window, cx| this.on_go_up(&GoUp, window, cx))),
            )
            .child(
                button("refresh", IconName::RefreshCw, strings::REFRESH)
                    .disabled(self.opened.is_none())
                    .on_click(
                        cx.listener(|this, _, window, cx| this.on_refresh(&Refresh, window, cx)),
                    ),
            )
            .child(Separator::vertical().h_4())
            .child(
                button("tree", IconName::PanelLeft, strings::TREE)
                    .toggled(self.show_tree)
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.on_toggle_tree(&ToggleTree, window, cx);
                    })),
            )
    }

    fn render_warnings(&self, cx: &App) -> Vec<impl IntoElement + use<>> {
        let warnings = self.opened.iter().flat_map(|o| o.archive.warnings());
        warnings
            .map(|&warning| {
                h_flex()
                    .px_3()
                    .py_1()
                    .gap_2()
                    .text_sm()
                    .bg(cx.theme().warning.opacity(0.15))
                    .child(
                        Icon::new(IconName::TriangleAlert)
                            .small()
                            .text_color(cx.theme().warning),
                    )
                    .child(strings::warning(warning))
            })
            .collect()
    }

    fn render_status(&self, cx: &Context<Self>) -> impl IntoElement + use<> {
        let bar = StatusBar::new();
        if let Some(loading) = &self.loading {
            return bar
                .left(Spinner::new().small())
                .left(strings::loading(&loading.name, loading.ctx.entries_read()))
                .right(
                    Button::new("cancel")
                        .xsmall()
                        .label(strings::CANCEL)
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.on_cancel(&CancelJob, window, cx);
                        })),
                );
        }
        let Some(opened) = &self.opened else {
            return bar.left(strings::UNTITLED);
        };
        let tree = &opened.archive.tree;
        let list = self.table.read(cx).delegate();
        let folders = list.folder_count();
        let digits = |n: usize| text::group_digits(n as u64);
        let bar = bar.left(strings::totals(
            &text::group_digits(tree.node(list.dir()).size),
            &digits(folders),
            &digits(list.rows().len() - folders),
            &digits(tree.len()),
        ));

        let selected = list.selected();
        let mut ids = selected.iter().copied();
        match (ids.next(), selected.len()) {
            (None, _) => bar,
            (Some(id), 1) => {
                let node = tree.node(id);
                let entry = node.entry.map(|index| &opened.archive.entries()[index]);
                let modified = entry.and_then(|e| e.modified).map(text::date_time);
                bar.right(strings::selected_one(
                    &display_name(&tree.path(id).join("/")),
                    &text::group_digits(node.size),
                    &modified.unwrap_or_default(),
                ))
            }
            _ => {
                let size = selected
                    .iter()
                    .fold(0u64, |sum, &id| sum.saturating_add(tree.node(id).size));
                bar.right(strings::selected_many(
                    &digits(selected.len()),
                    &text::group_digits(size),
                ))
            }
        }
    }
}

impl Render for MainWindow {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let drop_bg = cx.theme().drop_target;
        let tree_panel = v_flex()
            .size_full()
            .child(
                h_flex()
                    .px_2()
                    .py_1()
                    .justify_between()
                    .text_sm()
                    .text_color(cx.theme().muted_foreground)
                    .child(strings::FOLDERS)
                    .child(
                        Button::new("close-tree")
                            .ghost()
                            .xsmall()
                            .icon(IconName::Close)
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.on_toggle_tree(&ToggleTree, window, cx);
                            })),
                    ),
            )
            .child(div().flex_1().min_h_0().child(self.tree.clone()));
        let list_panel = div().key_context(LIST_CONTEXT).size_full().child(
            DataTable::new(&self.table)
                .small()
                .bordered(false)
                .stripe(false),
        );

        v_flex()
            .id("main-window")
            .key_context(CONTEXT)
            .track_focus(&self.focus)
            .on_action(cx.listener(Self::on_open))
            .on_action(cx.listener(Self::on_close))
            .on_action(cx.listener(|_, _: &Quit, _, cx| cx.quit()))
            .on_action(cx.listener(Self::on_select_all))
            .on_action(cx.listener(Self::on_go_up))
            .on_action(cx.listener(Self::on_open_selected))
            .on_action(cx.listener(Self::on_refresh))
            .on_action(cx.listener(Self::on_toggle_tree))
            .on_action(cx.listener(Self::on_cancel))
            .on_action(cx.listener(Self::on_about))
            .on_drop(cx.listener(|this, paths: &ExternalPaths, window, cx| {
                // タブに対応するまでは、1つのウィンドウで1つの書庫だけを開く
                if let Some(path) = paths.paths().first() {
                    this.open(path.clone(), window, cx);
                }
            }))
            .drag_over::<ExternalPaths>(move |style, _, _, _| style.bg(drop_bg))
            .size_full()
            .bg(cx.theme().background)
            .text_color(cx.theme().foreground)
            .child(div().h(px(30.)).px_1().child(self.menu_bar.clone()))
            .child(self.render_toolbar(cx))
            .children(self.render_warnings(cx))
            .child(
                div().flex_1().min_h_0().child(
                    h_resizable("body")
                        .child(
                            resizable_panel()
                                .size(px(220.))
                                .size_range(px(120.)..px(600.))
                                .visible(self.show_tree)
                                .child(tree_panel),
                        )
                        .child(resizable_panel().child(list_panel)),
                ),
            )
            .child(self.render_status(cx))
    }
}

fn file_name(path: &Path) -> String {
    path.file_name()
        .unwrap_or(path.as_os_str())
        .to_string_lossy()
        .into_owned()
}

fn show_message(title: &'static str, detail: String, window: &mut Window, cx: &mut App) {
    let detail = SharedString::from(detail);
    window.open_alert_dialog(cx, move |alert, _, _| {
        alert.title(title).description(detail.clone())
    });
}
