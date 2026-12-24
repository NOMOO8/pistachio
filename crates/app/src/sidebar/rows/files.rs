//! A project's files in the sidebar: the Files row, one file's row with its status, and "All files".

use super::*;

/// Where one of a project's files is, in a shared project.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::sidebar) enum FileStatus {
    /// A project that isn't shared: no light.
    Local,
    /// On its way to Drive: a spinner.
    Sharing,
    /// In Drive as it is here: a green light.
    Shared,
    /// Not in Drive as it is here, and syncing fails (why): a red light.
    Failed(String),
}

/// One of a project's newest files: an icon for its kind, its path in the folder, where it is
/// (shared projects), its age. Clicking it shows it in Pistachio's viewer; on hover buttons show
/// it in the file manager and (`removable`) take it out of the project.
pub(in crate::sidebar) fn artifact_row(
    project: &str,
    artifact: &projects::Artifact,
    status: FileStatus,
    removable: bool,
    now: SystemTime,
    cx: &mut Context<Sidebar>,
) -> impl IntoElement + use<> {
    let colors = widgets::theme::palette(cx);
    let (success, danger) = (colors.success, colors.error);
    let theme = cx.theme();
    let (foreground, muted, hover_bg) = (
        theme.foreground,
        theme.muted_foreground,
        theme.secondary_hover,
    );
    let icon = if crate::chat::conversation::files::picture_mime(&artifact.path).is_some() {
        Icon::from(AppIcon::Image)
    } else {
        Icon::new(IconName::FileText)
    };
    let id = artifact.path.to_string_lossy().into_owned();
    let open = SidebarEvent::OpenArtifact(project.to_owned(), artifact.path.clone());
    let remove = SidebarEvent::RemoveProjectFile(project.to_owned(), artifact.name.clone());
    let missing = artifact.state.missing;
    let status_tip: Option<SharedString> = match &status {
        FileStatus::Local => None,
        FileStatus::Sharing => Some(widgets::i18n::t("Sharing…").into()),
        FileStatus::Shared => Some(widgets::i18n::t("Shared").into()),
        FileStatus::Failed(why) => {
            Some(widgets::i18n::tf("Not shared yet: {}", &[&why.as_str()]).into())
        }
    };
    let label = match (&status_tip, missing) {
        (Some(tip), true) => format!("{}, {tip}, deleted on this computer", artifact.name),
        (Some(tip), false) => format!("{}, {tip}", artifact.name),
        (None, true) => format!("{}, deleted on this computer", artifact.name),
        (None, false) => artifact.name.clone(),
    };
    let reveal = artifact.path.clone();
    let reveal_label: &'static str = if cfg!(target_os = "macos") {
        "Show in Finder"
    } else {
        "Show in folder"
    };
    h_flex()
        .id(ElementId::Name(format!("artifact:{id}").into()))
        .role(Role::Button)
        .aria_label(SharedString::from(label))
        .group("artifact-row")
        .relative()
        .w_full()
        .h(px(ROW_HEIGHT))
        .gap_2()
        .pl(px(52.))
        .pr_2()
        .rounded_md()
        .cursor_pointer()
        .hover(|style| style.bg(hover_bg))
        .on_click(cx.listener(move |_, _, _, cx| cx.emit(open.clone())))
        .child(icon.xsmall().flex_none().text_color(muted))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .text_sm()
                // Deleted on this computer: the project keeps it, quieter.
                .text_color(if missing { muted } else { foreground })
                .child(artifact.name.clone()),
        )
        .children(status_tip.map(|tip| {
            let mark = match &status {
                FileStatus::Sharing => widgets::spinner::turning_loader(muted)
                    .xsmall()
                    .into_any_element(),
                FileStatus::Failed(_) => widgets::light(danger).into_any_element(),
                _ => widgets::light(success).into_any_element(),
            };
            div()
                .id(ElementId::Name(format!("file-status:{id}").into()))
                .flex_none()
                .size(px(14.))
                .flex()
                .items_center()
                .justify_center()
                .child(mark)
                .tooltip(move |window, cx| {
                    component::tooltip::Tooltip::new(tip.clone()).build(window, cx)
                })
        }))
        .child(
            div()
                .flex_none()
                .text_xs()
                .text_color(muted)
                .child(if missing {
                    SharedString::from(widgets::i18n::t("deleted here"))
                } else {
                    relative_time(artifact.modified, now).into()
                }),
        )
        .child(
            h_flex()
                .absolute()
                .top_0()
                .bottom_0()
                .right_1()
                .items_center()
                .pl_2()
                .bg(hover_bg)
                .opacity(0.)
                .group_hover("artifact-row", |style| style.opacity(1.))
                .child(
                    Button::new(ElementId::Name(format!("reveal:{id}").into()))
                        .quiet(cx)
                        .xsmall()
                        .icon(IconName::FolderOpen)
                        .accessibility_label(widgets::i18n::t(&(reveal_label)))
                        .tooltip(widgets::i18n::t(&(reveal_label)))
                        .on_click(cx.listener(move |_, _, window, cx| {
                            window.prevent_default();
                            cx.stop_propagation();
                            cx.reveal_path(&reveal);
                        })),
                )
                .when(removable, |this| {
                    this.child(
                        Button::new(ElementId::Name(format!("remove-file:{id}").into()))
                            .quiet(cx)
                            .xsmall()
                            .icon(IconName::Delete)
                            .accessibility_label(widgets::i18n::t("Remove from the project"))
                            .tooltip(widgets::i18n::t("Remove from the project"))
                            .on_click(cx.listener(move |_, _, window, cx| {
                                window.prevent_default();
                                cx.stop_propagation();
                                cx.emit(remove.clone());
                            })),
                    )
                }),
        )
}

/// Under a project's newest files, when there are more: opens the folder.
pub(in crate::sidebar) fn all_files_row(
    project: &str,
    total: usize,
    cx: &mut Context<Sidebar>,
) -> impl IntoElement + use<> {
    let theme = cx.theme();
    let (muted, hover_bg) = (theme.muted_foreground, theme.secondary_hover);
    let show = SidebarEvent::ShowArtifacts(project.to_owned());
    let total = total.to_string();
    let label = SharedString::from(widgets::i18n::tf("All {} files", &[&total]));
    h_flex()
        .id(ElementId::Name(format!("all-files:{project}").into()))
        .role(Role::Button)
        .aria_label(label.clone())
        .w_full()
        .h(px(ROW_HEIGHT - 4.))
        .gap_2()
        .pl(px(52.))
        .pr_2()
        .rounded_md()
        .cursor_pointer()
        .text_xs()
        .text_color(muted)
        .hover(|style| style.bg(hover_bg))
        .on_click(cx.listener(move |_, _, _, cx| cx.emit(show.clone())))
        .child(label)
        .child(Icon::new(IconName::ExternalLink).xsmall())
}
