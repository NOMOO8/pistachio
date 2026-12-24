//! The "Files" tab: a lazily loaded, gitignore-aware tree of the working folder.
//!
//! Directories are listed on the background executor when they become visible, and only the
//! listings affected by a filesystem change are reloaded. Rows are rendered by one
//! virtualized list.

use std::collections::HashMap;
use std::ops::Range;
use std::path::{Path, PathBuf};

use gpui_kit::component::button::Button;
use gpui_kit::component::scroll::Scrollbar;
use gpui_kit::component::{ActiveTheme as _, Icon, IconName, Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use super::diff_view::placeholder;
use super::file_tree::{FileTree, Node, RootState, RowKind};
use widgets::QuietButton as _;
use widgets::theme::palette;

const ROW_HEIGHT: Pixels = px(26.);
const INDENT: f32 = 14.;
/// Width of the chevron slot, so files line up with sibling folders' icons.
const CHEVRON_WIDTH: Pixels = px(12.);

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FilesEvent {
    /// Mention this (absolute) path in the chat.
    Insert(PathBuf),
    /// Show this (absolute) file in the viewer.
    Open(PathBuf),
}

pub struct FilesView {
    /// Where the folder lives (this computer or an SSH host).
    location: workspace::Location,
    tree: FileTree,
    selected: Option<PathBuf>,
    /// Listings in flight by directory; a newer load for the same directory replaces (and so
    /// cancels) the older one.
    loads: HashMap<PathBuf, Task<()>>,
    scroll: UniformListScrollHandle,
}

impl EventEmitter<FilesEvent> for FilesView {}

impl FilesView {
    /// Creates the view without loading anything; call [`Self::refresh`].
    pub fn new(cwd: PathBuf, location: workspace::Location) -> Self {
        Self {
            location,
            tree: FileTree::new(cwd),
            selected: None,
            loads: HashMap::new(),
            scroll: UniformListScrollHandle::new(),
        }
    }

    /// Switches to another folder, dropping all state and loads in flight.
    pub fn set_cwd(&mut self, cwd: PathBuf, location: workspace::Location, cx: &mut Context<Self>) {
        *self = Self::new(cwd, location);
        cx.notify();
    }

    /// Reloads every visible directory (and loads the root the first time).
    pub fn refresh(&mut self, cx: &mut Context<Self>) {
        for dir in self.tree.visible_dirs() {
            self.load(dir, cx);
        }
    }

    /// Reloads only the listings affected by the changed paths.
    pub fn on_changes(&mut self, changed: &[PathBuf], cx: &mut Context<Self>) {
        self.tree.prune_hidden();
        for dir in self.tree.affected_dirs(changed) {
            self.load(dir, cx);
        }
    }

    /// Number of visible rows.
    #[cfg(test)]
    pub fn row_count(&self) -> usize {
        self.tree.rows().len()
    }

    fn load_missing(&mut self, cx: &mut Context<Self>) {
        for dir in self.tree.missing() {
            self.load(dir, cx);
        }
    }

    fn load(&mut self, dir: PathBuf, cx: &mut Context<Self>) {
        let token = self.tree.begin_load(&dir);
        let root = self.tree.root().to_path_buf();
        let location = self.location.clone();
        let key = dir.clone();
        let task = cx.spawn(async move |this, cx| {
            let target = dir.clone();
            let result = cx
                .background_executor()
                .spawn(async move {
                    workspace::files::list_dir_at(&location, &root, &target, false)
                        .map_err(|error| error.to_string())
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.loads.remove(&dir);
                if this.tree.finish_load(&dir, token, result) {
                    // Expanded subdirectories of a fresh listing may still need theirs.
                    this.load_missing(cx);
                    cx.notify();
                }
            });
        });
        self.loads.insert(key, task);
    }

    fn toggle(&mut self, dir: &Path, cx: &mut Context<Self>) {
        if !self.tree.toggle(dir) {
            // Collapsed listings are reloaded fresh when shown again; don't keep them.
            self.tree.prune_hidden();
        }
        self.load_missing(cx);
        cx.notify();
    }

    fn click(&mut self, node: &Node, event: &ClickEvent, cx: &mut Context<Self>) {
        self.selected = Some(node.path.clone());
        if node.is_dir {
            self.toggle(&node.path, cx);
        } else {
            // A click opens the file; ⌥-click mentions it in the chat, as clicking used to.
            if event.modifiers().alt {
                cx.emit(FilesEvent::Insert(node.path.clone()));
            } else {
                cx.emit(FilesEvent::Open(node.path.clone()));
            }
            cx.notify();
        }
    }

    fn render_rows(
        &mut self,
        range: Range<usize>,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        // In a conversation in a project: a share button on each file.
        let share_label =
            crate::projects::files::share_target(window.window_handle().window_id(), cx)
                .and_then(|project| crate::projects::files::add_label(project, cx));
        let theme = cx.theme();
        let (foreground, muted, hover, selected_bg) = (
            theme.foreground,
            theme.muted_foreground,
            theme.secondary_hover,
            theme.accent,
        );
        let error = palette(cx).error;
        let rows = self.tree.rows();
        range
            .filter_map(|ix| {
                let row = rows.get(ix)?;
                let indent = px(8. + INDENT * f32::from(row.depth));
                let base = h_flex().h(ROW_HEIGHT).w_full().pl(indent).pr_1().gap_1p5();
                Some(match &row.kind {
                    RowKind::Node { node, expanded, .. } => {
                        let selected = self.selected.as_deref() == Some(node.path.as_path());
                        let (clicked, inserted) = (node.clone(), node.clone());
                        let shared = node.path.clone();
                        let share = share_label.filter(|_| !node.is_dir);
                        let (chevron, icon) = if node.is_dir {
                            let chevron = if *expanded {
                                IconName::ChevronDown
                            } else {
                                IconName::ChevronRight
                            };
                            let folder = if *expanded {
                                IconName::FolderOpen
                            } else {
                                IconName::Folder
                            };
                            (Some(chevron), folder)
                        } else {
                            (None, IconName::File)
                        };
                        base.id(("file-row", ix))
                            .group("file-row")
                            .cursor_pointer()
                            .when(selected, |this| this.bg(selected_bg))
                            .hover(|style| style.bg(hover))
                            .on_click(cx.listener(move |this, event: &ClickEvent, _, cx| {
                                this.click(&clicked, event, cx);
                            }))
                            .child(
                                div().flex_none().w(CHEVRON_WIDTH).children(
                                    chevron.map(|chevron| {
                                        Icon::new(chevron).xsmall().text_color(muted)
                                    }),
                                ),
                            )
                            .child(Icon::new(icon).small().text_color(muted))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .truncate()
                                    .text_sm()
                                    .text_color(foreground)
                                    .child(node.name.clone()),
                            )
                            .child(
                                h_flex()
                                    .opacity(0.)
                                    .group_hover("file-row", |style| style.opacity(1.))
                                    .when_some(share, |this, label| {
                                        this.child(
                                            Button::new(("file-share", ix))
                                                .quiet(cx)
                                                .xsmall()
                                                .icon(widgets::AppIcon::Share)
                                                .accessibility_label(label)
                                                .tooltip(label)
                                                .on_click(cx.listener(move |_, _, window, cx| {
                                                    window.prevent_default();
                                                    cx.stop_propagation();
                                                    window.dispatch_action(
                                                        Box::new(crate::chat::ShareFile {
                                                            path: shared
                                                                .to_string_lossy()
                                                                .into_owned(),
                                                        }),
                                                        cx,
                                                    );
                                                })),
                                        )
                                    })
                                    .child(
                                        Button::new(("file-insert", ix))
                                            .quiet(cx)
                                            .xsmall()
                                            .icon(IconName::Plus)
                                            .accessibility_label(widgets::i18n::t("Mention in chat"))
                                            .tooltip(widgets::i18n::t("Mention in chat (⌥-click)"))
                                            .on_click(cx.listener(move |_, _, window, cx| {
                                                window.prevent_default();
                                                cx.stop_propagation();
                                                cx.emit(FilesEvent::Insert(inserted.path.clone()));
                                            })),
                                    ),
                            )
                            .into_any_element()
                    }
                    RowKind::Empty => base
                        .pl(indent + CHEVRON_WIDTH + px(6.))
                        .text_xs()
                        .italic()
                        .text_color(muted)
                        .child(widgets::i18n::t("Empty"))
                        .into_any_element(),
                    RowKind::Error(message) => base
                        .pl(indent + CHEVRON_WIDTH + px(6.))
                        .text_xs()
                        .text_color(error)
                        .child(div().truncate().child(message.clone()))
                        .into_any_element(),
                })
            })
            .collect()
    }
}

impl Render for FilesView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let share_all =
            crate::projects::files::share_target(window.window_handle().window_id(), cx)
                .and_then(|project| crate::projects::files::add_label(project, cx))
                .map(|label| {
                    if label.starts_with("Share") {
                        widgets::i18n::t("Share all files")
                    } else {
                        widgets::i18n::t("Add all files to the project")
                    }
                });
        let border = cx.theme().border;
        match self.tree.root_state() {
            RootState::Loading => placeholder(widgets::i18n::t("Loading files…").into(), None, cx),
            RootState::Failed(error) => placeholder(
                widgets::i18n::t("Could not list this folder").into(),
                Some(SharedString::from(error.to_owned())),
                cx,
            ),
            RootState::Ready if self.tree.rows().is_empty() => {
                placeholder(widgets::i18n::t("This folder is empty").into(), None, cx)
            }
            RootState::Ready => v_flex()
                .size_full()
                .child(
                    div()
                        .relative()
                        .flex_1()
                        .min_h_0()
                        .child(
                            uniform_list(
                                "file-rows",
                                self.tree.rows().len(),
                                cx.processor(|this, range, window, cx| {
                                    this.render_rows(range, window, cx)
                                }),
                            )
                            .size_full()
                            .py_1()
                            .track_scroll(&self.scroll),
                        )
                        .child(Scrollbar::vertical(&self.scroll)),
                )
                .when_some(share_all, |this, label| {
                    this.child(
                        h_flex()
                            .flex_none()
                            .justify_center()
                            .p_1p5()
                            .border_t_1()
                            .border_color(border)
                            .child(
                                Button::new("share-all-files")
                                    .quiet(cx)
                                    .small()
                                    .icon(widgets::AppIcon::Share)
                                    .label(label)
                                    .on_click(|_, window, cx| {
                                        window.dispatch_action(
                                            Box::new(crate::chat::ShareAllFiles),
                                            cx,
                                        );
                                    }),
                            ),
                    )
                })
                .into_any_element(),
        }
    }
}

/// `path` relative to `root`, for chat mentions (unchanged when outside it).
pub fn relative_to(root: &Path, path: &Path) -> PathBuf {
    path.strip_prefix(root)
        .map_or_else(|_| path.to_path_buf(), Path::to_path_buf)
}

#[cfg(test)]
mod tests {
    use std::path::{Path, PathBuf};

    use super::relative_to;

    #[test]
    fn mentions_are_relative_to_the_root() {
        assert_eq!(
            relative_to(Path::new("/r"), Path::new("/r/src/a.rs")),
            PathBuf::from("src/a.rs")
        );
        assert_eq!(
            relative_to(Path::new("/r"), Path::new("/elsewhere/a")),
            PathBuf::from("/elsewhere/a")
        );
    }
}
