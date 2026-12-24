//! How the Skills page looks: its list, cards, forms and the editor.

use super::*;

impl SkillsView {
    /// The skills of a library, its projects apart.
    fn render_cards(&self, entries: &[Entry], cx: &mut Context<Self>) -> Vec<AnyElement> {
        let muted = cx.theme().muted_foreground;
        let here = self.session_project(cx);
        let mut rows: Vec<AnyElement> = Vec::new();
        for group in entries.chunk_by(|a, b| a.scope == b.scope && a.project == b.project) {
            let first = &group[0];
            let heading = match (&first.project, first.scope) {
                (Some(project), _) => {
                    let short = self.describe(project, cx);
                    Some(short.rsplit('/').next().unwrap_or(&short).to_owned())
                }
                (None, Scope::Other) => Some(widgets::i18n::t("From settings and packages")),
                _ => None,
            };
            if let Some(heading) = heading {
                let mut row = h_flex().px_1().pt_1().gap_1p5().text_xs().text_color(muted);
                if first.project.is_some() {
                    row = row.child(Icon::new(IconName::Folder).xsmall());
                }
                rows.push(row.child(heading).into_any_element());
            }
            if first.project.is_some() && first.project == here {
                rows.extend(self.render_trust(cx));
            }
            rows.extend((group.iter()).map(|entry| self.render_card(entry, cx).into_any_element()));
        }
        rows
    }

    /// One of the three libraries, as a panel.
    fn render_library(
        &self,
        library: Library,
        entries: &[Entry],
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let theme = cx.theme();
        let (muted, border) = (theme.muted_foreground, theme.border);
        let own: Vec<Entry> = (entries.iter())
            .filter(|entry| Library::of(entry.scope) == library)
            .cloned()
            .collect();
        let mut rows = self.render_cards(&own, cx);
        // Trust matters as soon as the project has resources, also without skills.
        if library == Library::Project && own.is_empty() {
            rows.extend(self.render_trust(cx));
        }
        let on_host = self.session.read(cx).host().is_some();
        let (icon, title, detail, nothing) = match library {
            Library::BuiltIn => (
                Icon::from(AppIcon::PiLogo),
                "Comes with Pistachio",
                "Pre-installed, always there",
                if on_host {
                    "Not on this machine"
                } else {
                    "None"
                },
            ),
            Library::Own => (
                Icon::from(AppIcon::Library),
                "Your library",
                "Yours, in every folder",
                "No skills of your own yet",
            ),
            Library::Project => (
                Icon::new(IconName::Folder),
                "Folder libraries",
                "Only in their own folder",
                "No folder has skills yet",
            ),
        };
        let empty = own.is_empty();
        v_flex()
            .debug_selector(move || format!("library:{title}"))
            .flex_1()
            .flex_basis(px(0.))
            .min_w_0()
            .h_full()
            .overflow_hidden()
            .rounded_xl()
            .border_1()
            .border_color(border)
            // The π signs show through, faintly; the cards are solid.
            .bg(widgets::theme::palette(cx).sidebar.opacity(0.4))
            .child(
                v_flex()
                    .flex_none()
                    .items_center()
                    .gap_0p5()
                    .px_3()
                    .pt_4()
                    .pb_3()
                    .border_b_1()
                    .border_color(border)
                    .child(icon.size_5().text_color(muted))
                    .child(
                        h_flex()
                            .pt_1p5()
                            .gap_1p5()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(widgets::i18n::t(&(title)))
                            .child(
                                div()
                                    .font_weight(FontWeight::NORMAL)
                                    .text_color(muted)
                                    .child(own.len().to_string()),
                            ),
                    )
                    .child(div().text_xs().text_color(muted).child(widgets::i18n::t(&(detail)))),
            )
            .child(
                v_flex()
                    .id(title)
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .gap_2()
                    .p_3()
                    .children(rows)
                    .when(empty, |this| {
                        this.child(
                            div()
                                .flex_1()
                                .flex()
                                .items_center()
                                .justify_center()
                                .text_center()
                                .text_sm()
                                .text_color(muted.opacity(0.75))
                                .child(widgets::i18n::t(&(nothing))),
                        )
                    }),
            )
    }

    /// "+", like the one below the SSH connections.
    fn render_add(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        h_flex().flex_none().w_full().justify_center().child(
            div().debug_selector(|| "add-skill-button".into()).child(
                Button::new("new-skill")
                    .quiet(cx)
                    .icon(IconName::Plus)
                    .accessibility_label("New skill")
                    .tooltip(widgets::i18n::t("New skill"))
                    .selected(self.selection == Selection::New)
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.select(Selection::New, window, cx);
                    })),
            ),
        )
    }

    fn render_scan_error(&self, cx: &App) -> Option<impl IntoElement + use<>> {
        let Some(Err(error)) = &self.scan else {
            return None;
        };
        let color = widgets::theme::palette(cx).error;
        Some(
            div()
                .flex_none()
                .w_full()
                .text_center()
                .text_xs()
                .text_color(color)
                .child(error.clone()),
        )
    }

    /// The page while no skill is open: the libraries beside each other.
    fn render_overview(&self, cx: &mut Context<Self>) -> AnyElement {
        let entries = self.entries(cx);
        let panels: Vec<AnyElement> = Library::ALL
            .map(|library| {
                self.render_library(library, &entries, cx)
                    .into_any_element()
            })
            .into();
        v_flex()
            .size_full()
            .items_center()
            .gap_4()
            .px_8()
            .pt_8()
            .pb_5()
            .children(self.render_scan_error(cx))
            .child(
                h_flex()
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .max_w(px(1100.))
                    .max_h(px(720.))
                    .items_start()
                    .gap_4()
                    .children(panels),
            )
            .child(self.render_add(cx))
            .into_any_element()
    }

    /// The libraries below each other, beside an open skill.
    fn render_list(&self, cx: &mut Context<Self>) -> AnyElement {
        let entries = self.entries(cx);
        let mut list = v_flex().gap_2().pb_3();
        for library in Library::ALL {
            let own: Vec<Entry> = (entries.iter())
                .filter(|entry| Library::of(entry.scope) == library)
                .cloned()
                .collect();
            if own.is_empty() {
                continue;
            }
            let title = match library {
                Library::BuiltIn => "Comes with Pistachio",
                Library::Own => "Your library",
                Library::Project => "Folder libraries",
            };
            list = list
                .child(
                    div()
                        .px_1()
                        .pt_2()
                        .text_sm()
                        .font_weight(FontWeight::MEDIUM)
                        .child(widgets::i18n::t(&(title))),
                )
                .children(self.render_cards(&own, cx));
        }
        v_flex()
            .id("skills-list")
            .size_full()
            .overflow_y_scroll()
            .px_3()
            .pt_2()
            .children(self.render_scan_error(cx))
            .child(list)
            .child(self.render_add(cx))
            .into_any_element()
    }

    /// A skill in the list.
    fn render_card(&self, entry: &Entry, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let theme = cx.theme();
        let colors = widgets::theme::palette(cx);
        let selected = self.selection == Selection::Skill(entry.path.clone());
        let hovered = theme.foreground.opacity(0.3);
        let path = entry.path.clone();
        let tag = |text: &'static str, color: Hsla| {
            div()
                .flex_none()
                .px_1p5()
                .rounded_md()
                .bg(color.opacity(0.14))
                .text_xs()
                .text_color(color)
                .child(widgets::i18n::t(&(text)))
        };
        v_flex()
            .id(ElementId::Name(format!("skill:{}", entry.path).into()))
            .debug_selector(|| format!("skill:{}", entry.name))
            .flex_none()
            .min_w_0()
            .gap_1p5()
            .p_2p5()
            .rounded_lg()
            .border_1()
            .cursor_pointer()
            .map(|this| {
                if selected {
                    this.bg(theme.accent)
                        .border_color(theme.foreground.opacity(0.55))
                } else {
                    this.bg(theme.background.blend(theme.secondary.opacity(0.45)))
                        .border_color(theme.border)
                        .hover(move |style| style.border_color(hovered))
                }
            })
            .on_click(cx.listener(move |this, _, window, cx| {
                this.select(Selection::Skill(path.clone()), window, cx);
            }))
            .child(
                h_flex()
                    .w_full()
                    .min_w_0()
                    .gap_2()
                    .child(look::tile(&entry.name, entry.builtin(), cx))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_sm()
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(theme.foreground)
                            .truncate()
                            .child(entry.name.clone()),
                    )
                    .when(entry.on_request, |this| {
                        this.child(tag("on request", theme.muted_foreground))
                    })
                    .when(!entry.loaded, |this| {
                        this.child(tag("not loaded", colors.warning))
                    }),
            )
            .when(!entry.description.is_empty(), |this| {
                this.child(
                    div()
                        .text_xs()
                        .text_color(theme.muted_foreground)
                        .line_clamp(2)
                        .text_ellipsis()
                        .child(entry.description.clone()),
                )
            })
    }

    /// The project's trust state when it matters (it has project resources).
    fn render_trust(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        if self.session.read(cx).is_idle() {
            return None;
        }
        let Some(Ok(scan)) = &self.scan else {
            return None;
        };
        let trust = scan.trust.clone()?;
        if !scan.needs_trust {
            return None;
        }
        let theme = cx.theme();
        let (muted, border) = (theme.muted_foreground, theme.border);
        let colors = widgets::theme::palette(cx);
        let body = if trust.is_trusted() {
            v_flex()
                .gap_1()
                .child(
                    h_flex()
                        .gap_1p5()
                        .text_xs()
                        .child(div().size(px(7.)).rounded_full().bg(colors.success))
                        .child(match &trust {
                            Trust::Saved { path, .. } if *path != scan.cwd => {
                                widgets::i18n::tf("Trusted (through {})", &[&path.as_str()])
                            }
                            Trust::DefaultAlways => {
                                widgets::i18n::t("Trusted (defaultProjectTrust: always)")
                            }
                            _ => widgets::i18n::t("This folder is trusted"),
                        }),
                )
                .when(
                    matches!(trust, Trust::Saved { ref path, .. } if *path == scan.cwd),
                    |this| {
                        this.child(
                            Button::new("untrust")
                                .quiet(cx)
                                .xsmall()
                                .label(widgets::i18n::t("Stop trusting"))
                                .on_click(cx.listener(|this, _, _, cx| this.set_trust(false, cx))),
                        )
                    },
                )
        } else {
            v_flex()
                .gap_1p5()
                .child(
                    h_flex()
                        .gap_1p5()
                        .text_xs()
                        .child(div().size(px(7.)).rounded_full().bg(colors.warning))
                        .child(if matches!(trust, Trust::Saved { trusted: false, .. }) {
                            widgets::i18n::t("You chose not to trust this folder")
                        } else {
                            widgets::i18n::t("This folder is not trusted")
                        }),
                )
                .child(div().text_xs().text_color(muted).child(widgets::i18n::t(
                    "pi skips the folder's skills, prompts, extensions and .pi settings until \
                     you trust it. Trust only folders whose contents you know: extensions run \
                     code.",
                )))
                .child(
                    h_flex().child(
                        Button::new("trust")
                            .small()
                            .label(widgets::i18n::t("Trust this folder"))
                            .on_click(cx.listener(|this, _, _, cx| this.set_trust(true, cx))),
                    ),
                )
        };
        Some(
            div()
                .flex_none()
                .p_2()
                .rounded_md()
                .border_1()
                .border_color(border)
                .bg(cx.theme().background)
                .child(body)
                .into_any_element(),
        )
    }

    fn render_new(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let (muted, border) = (theme.muted_foreground, theme.border);
        let error_color = widgets::theme::palette(cx).error;
        let untrusted = self
            .chosen_project(cx)
            .is_some_and(|project| !self.is_trusted(&project));
        let label = |text: &'static str| {
            div().text_xs().text_color(muted).child(widgets::i18n::t(&(text)))
        };
        let (only, trust_too) = (self.only_on_request, self.trust_too);
        v_flex()
            .min_h_full()
            .gap_3()
            .child(
                h_flex()
                    .child(
                        div()
                            .flex_1()
                            .text_lg()
                            .font_weight(FontWeight::MEDIUM)
                            .child(widgets::i18n::t("New skill")),
                    )
                    .child(self.render_close(cx)),
            )
            .child(div().text_sm().text_color(muted).child(widgets::i18n::t(
                "A skill gives pi instructions for one kind of task. pi sees only its name and \
                 description, and reads the instructions when a task matches (or when you type \
                 /skill:name).",
            )))
            .child(
                v_flex()
                    .gap_1()
                    .child(label("Name"))
                    .child(Input::new(&self.name))
                    .child(div().text_xs().text_color(muted).child(widgets::i18n::t(
                        "Lowercase letters, digits and hyphens, at most 64 characters.",
                    ))),
            )
            .child(
                v_flex()
                    .gap_1()
                    .child(label("Description: what it does and when to use it"))
                    .child(Input::new(&self.description)),
            )
            .child(
                v_flex()
                    .gap_1()
                    .child(label("Where it can be used"))
                    .child(self.render_scope(cx))
                    .when(self.new_scope == NewScope::Project && untrusted, |this| {
                        this.child(
                            Checkbox::new("trust-too")
                                .small()
                                .checked(trust_too)
                                .label(widgets::i18n::t(
                                    "Also trust this folder (pi loads a folder's skills only when it is trusted)",
                                ))
                                .on_click(cx.listener(|this, checked: &bool, _, cx| {
                                    this.trust_too = *checked;
                                    cx.notify();
                                })),
                        )
                    }),
            )
            .child(
                v_flex()
                    .flex_1()
                    .gap_1()
                    .child(label("Instructions (Markdown): a template to write over"))
                    .child(
                        div()
                            .flex_1()
                            .min_h(px(260.))
                            .rounded_md()
                            .border_1()
                            .border_color(border)
                            .overflow_hidden()
                            .relative()
                            // Over the box: a height that comes from the form's is not known
                            // to the editor.
                            .child(
                                div()
                                    .absolute()
                                    .top_0()
                                    .left_0()
                                    .size_full()
                                    .child(Editor::new(&self.instructions).size_full()),
                            ),
                    ),
            )
            .child(
                Checkbox::new("only-on-request")
                    .small()
                    .checked(only)
                    .label(widgets::i18n::t(
                        "Only when I call it with /skill:name (pi will not load it by itself)",
                    ))
                    .on_click(cx.listener(|this, checked: &bool, _, cx| {
                        this.only_on_request = *checked;
                        cx.notify();
                    })),
            )
            .child(
                footer(self.form_error.clone().map(|error| (error, error_color)))
                    .child(buttons().child(
                        Button::new("cancel-skill")
                            .form_other(cx)
                            .icon(IconName::Close)
                            .label(widgets::i18n::t("Cancel"))
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.select(Selection::None, window, cx);
                            })),
                    )
                    .child(
                        Button::new("create-skill")
                            .form_action(cx)
                            .icon(IconName::Check)
                            .label(if self.busy {
                                widgets::i18n::t("Creating…")
                            } else {
                                widgets::i18n::t("Create skill")
                            })
                            .disabled(self.busy)
                            .on_click(cx.listener(|this, _, _, cx| this.create(cx))),
                    )),
            )
            .into_any_element()
    }

    /// Where a new skill can be used: everywhere, or in a project chosen from a menu.
    fn render_scope(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let muted = cx.theme().muted_foreground;
        let face = |icon: Icon, title: &'static str, detail: SharedString, menu: bool| {
            h_flex()
                .w_full()
                .min_w_0()
                .gap_2p5()
                .child(icon.text_color(muted))
                .child(
                    v_flex()
                        .flex_1()
                        .min_w_0()
                        .items_start()
                        .child(widgets::i18n::t(&(title)))
                        .child(
                            div()
                                .w_full()
                                .text_xs()
                                .font_weight(FontWeight::NORMAL)
                                .text_color(muted)
                                .truncate()
                                .child(detail),
                        ),
                )
                .when(menu, |this| {
                    this.child(Icon::new(IconName::ChevronDown).small().text_color(muted))
                })
        };
        let for_project = self.new_scope == NewScope::Project;
        let chosen = self.chosen_project(cx);
        let detail = chosen.as_deref().map_or_else(
            || widgets::i18n::t("Choose a folder").into(),
            |project| {
                widgets::i18n::tf("Only in {}", &[&self.describe(project, &cx)]).into()
            },
        );
        let projects: Vec<(String, SharedString, SharedString)> = self
            .projects(cx)
            .into_iter()
            .map(|project| {
                let short = self.describe(&project, cx);
                let (parent, name) = match short.rsplit_once('/') {
                    Some((parent, name)) if !name.is_empty() => {
                        (parent.to_owned(), name.to_owned())
                    }
                    _ => (String::new(), short),
                };
                (project, name.into(), parent.into())
            })
            .collect();
        let local = self.session.read(cx).host().is_none();
        let page = cx.weak_entity();
        // A built menu is kept by its button's id, so the id says what is in it.
        let key = (&chosen, for_project, &projects);
        let project_button = Button::new(menu_id("scope-project", &key))
            .choice_card(for_project, cx)
            .child(face(
                Icon::new(IconName::Folder),
                "One folder",
                detail,
                true,
            ))
            .accessibility_label("One folder")
            .dropdown_menu_with_anchor(Anchor::BottomLeft, move |menu, _, _| {
                let checked = for_project.then(|| chosen.clone()).flatten();
                project_menu(menu, &projects, checked.as_deref(), local, &page)
            });
        h_flex()
            .w_full()
            .gap_2()
            .child(
                div().flex_1().flex_basis(px(0.)).min_w_0().child(
                    Button::new("scope-personal")
                        .choice_card(!for_project, cx)
                        .child(face(
                            Icon::from(AppIcon::Globe),
                            "All folders",
                            widgets::i18n::t("pi can use it everywhere").into(),
                            false,
                        ))
                        .accessibility_label("All folders")
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.new_scope = NewScope::Personal;
                            this.form_error = None;
                            cx.notify();
                        })),
                ),
            )
            .child(
                div()
                    .debug_selector(|| "scope-project".into())
                    .flex_1()
                    .flex_basis(px(0.))
                    .min_w_0()
                    .child(project_button),
            )
    }

    /// Closes what is open beside the list, which takes the space again.
    fn render_close(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        Button::new("close-detail")
            .quiet(cx)
            .small()
            .icon(IconName::Close)
            .accessibility_label("Close")
            .tooltip(widgets::i18n::t("Close"))
            .on_click(cx.listener(|this, _, window, cx| {
                this.select(Selection::None, window, cx);
            }))
    }

    fn render_skill(&self, path: &str, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let (muted, border) = (theme.muted_foreground, theme.border);
        let colors = widgets::theme::palette(cx);
        let entry = self
            .entries(cx)
            .into_iter()
            .find(|entry| entry.path == path);
        let home = cx.global::<AppConfig>().home.clone();
        let shown_path = self.place.as_ref().map_or_else(
            || path.to_owned(),
            |place| place.describe(path, home.as_deref()),
        );
        let message = |text: SharedString, color: Hsla, close: AnyElement| {
            h_flex()
                .gap_2()
                .child(div().flex_1().text_sm().text_color(color).child(text))
                .child(close)
                .into_any_element()
        };
        let text = match &self.loaded_text {
            None => {
                let close = self.render_close(cx).into_any_element();
                return message(widgets::i18n::t("Reading SKILL.md…").into(), muted, close);
            }
            Some(Err(error)) => {
                let close = self.render_close(cx).into_any_element();
                return message(error.clone(), colors.error, close);
            }
            Some(Ok(text)) => text,
        };
        let front = skills::parse_front_matter(text);
        let name = entry
            .as_ref()
            .map(|entry| entry.name.clone())
            .or(front.name.clone())
            .unwrap_or_default();
        let read_only = entry.as_ref().is_some_and(Entry::is_read_only);
        let builtin = entry.as_ref().is_some_and(|entry| entry.builtin());
        let loaded = entry.as_ref().is_none_or(|entry| entry.loaded);
        let only = skills::parse_front_matter(&self.editor.read(cx).value()).only_on_request;
        let (toggle_path, save_path, trash_path) =
            (path.to_owned(), path.to_owned(), path.to_owned());
        v_flex()
            .h_full()
            .gap_3()
            .child(
                h_flex()
                    .gap_2()
                    .child(look::tile(&name, builtin, cx))
                    .child(
                        div()
                            .text_lg()
                            .font_weight(FontWeight::MEDIUM)
                            .child(name.clone()),
                    )
                    .child(div().flex_1())
                    .child(
                        div()
                            .text_xs()
                            .text_color(muted)
                            .child(format!("/skill:{name}")),
                    )
                    .child(self.render_close(cx)),
            )
            .child(
                div()
                    .text_xs()
                    .text_color(muted)
                    .truncate()
                    .child(shown_path),
            )
            .when(!loaded, |this| {
                let reason = if entry.as_ref().is_some_and(|e| e.scope == Scope::Project) {
                    widgets::i18n::t(
                        "pi does not load this skill: the folder is not trusted (see the left).",
                    )
                } else {
                    widgets::i18n::t(
                        "pi did not load this skill: its description may be missing, or another \
                         skill may have its name.",
                    )
                };
                this.child(div().text_xs().text_color(colors.warning).child(reason))
            })
            .when(read_only, |this| {
                this.child(div().text_xs().text_color(muted).child(if builtin {
                    widgets::i18n::t(
                        "This skill comes with Pistachio, which restores it whenever a session \
                         starts. To change it, copy it into a new skill with another name.",
                    )
                } else {
                    widgets::i18n::t(
                        "This skill comes from a pi package; change it where the package comes from.",
                    )
                }))
            })
            .when(!read_only, |this| {
                this.child(
                    Checkbox::new("skill-only-on-request")
                        .small()
                        .checked(only)
                        .label(widgets::i18n::t("Only when I call it with /skill:name"))
                        .on_click(cx.listener(move |this, checked: &bool, window, cx| {
                            this.set_only_on_request(toggle_path.clone(), *checked, window, cx);
                        })),
                )
            })
            .child(
                div()
                    .flex_1()
                    .min_h(px(120.))
                    .rounded_md()
                    .border_1()
                    .border_color(border)
                    .overflow_hidden()
                    .child(Editor::new(&self.editor).size_full()),
            )
            .when(!read_only, |this| {
                this.child(if self.confirm_trash {
                    self.render_confirm_trash(&name, trash_path, cx)
                } else {
                    self.render_skill_footer(save_path, cx)
                })
            })
            .into_any_element()
    }

    /// Below an open skill: what it is like now, and what can be done with it.
    fn render_skill_footer(&self, path: String, cx: &mut Context<Self>) -> AnyElement {
        let muted = cx.theme().muted_foreground;
        let colors = widgets::theme::palette(cx);
        let changed = self.is_changed(cx);
        let (status, color) = match (&self.detail_error, &self.notice) {
            (Some(error), _) => (Some(error.clone()), colors.error),
            (None, _) if changed => (Some(widgets::i18n::t("Unsaved changes").into()), muted),
            (None, notice) => (notice.clone(), muted),
        };
        footer(status.map(|status| (status, color)))
            .child(
                buttons()
                    .child(
                        Button::new("trash-skill")
                            .form_danger(cx)
                            .icon(Icon::from(AppIcon::Trash))
                            .label(widgets::i18n::t("Move to trash"))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.confirm_trash = true;
                                cx.notify();
                            })),
                    )
                    .when(changed, |this| {
                        this.child(
                            Button::new("discard-skill")
                                .form_other(cx)
                                .icon(Icon::from(AppIcon::RotateCcw))
                                .label(widgets::i18n::t("Discard"))
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.discard_changes(window, cx);
                                })),
                        )
                    })
                    .child(
                        // Green once there is something to save.
                        Button::new("save-skill")
                            .map(|button| {
                                if changed {
                                    button.form_action(cx)
                                } else {
                                    button.form_other(cx)
                                }
                            })
                            .icon(IconName::Check)
                            .label(if self.busy {
                                widgets::i18n::t("Saving…")
                            } else {
                                widgets::i18n::t("Save")
                            })
                            .disabled(self.busy || !changed)
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.save_skill(path.clone(), cx);
                            })),
                    ),
            )
            .into_any_element()
    }

    fn render_confirm_trash(&self, name: &str, path: String, cx: &mut Context<Self>) -> AnyElement {
        let question = widgets::i18n::tf("Move {} to the trash?", &[&name]).into();
        footer(Some((question, cx.theme().foreground)))
            .child(
                buttons()
                    .child(
                        Button::new("trash-no")
                            .form_other(cx)
                            .icon(IconName::Close)
                            .label(widgets::i18n::t("Keep it"))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.confirm_trash = false;
                                cx.notify();
                            })),
                    )
                    .child(
                        Button::new("trash-yes")
                            .form_danger(cx)
                            .icon(Icon::from(AppIcon::Trash))
                            .label(widgets::i18n::t("Move to trash"))
                            .disabled(self.busy)
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.trash_skill(path.clone(), cx);
                            })),
                    ),
            )
            .into_any_element()
    }
}

impl Render for SkillsView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let _timer = crate::app::perf::render("skills");
        let detail = match self.selection.clone() {
            Selection::None => None,
            Selection::New => Some(self.render_new(cx)),
            Selection::Skill(path) => Some(self.render_skill(&path, cx)),
        };
        // The skills have the space; opening one (or a new one) gives it to that.
        let open = spring(
            ElementId::from("skills-open"),
            if detail.is_some() { 1. } else { 0. },
            cx.theme().motion_tokens().spring_move,
            window,
            cx,
        )
        .clamp(0., 1.);
        let border = cx.theme().border;
        div()
            .relative()
            .flex()
            .size_full()
            .overflow_hidden()
            .bg(cx.theme().background)
            // The field is its own cached view, as on the welcome screen.
            .when(detail.is_none(), |this| {
                this.child(
                    div().absolute().top_0().left_0().size_full().child(
                        self.pi_field
                            .clone()
                            .cached(StyleRefinement::default().size_full()),
                    ),
                )
            })
            .child(
                div()
                    .relative()
                    .debug_selector(|| "skills-panel".into())
                    .flex_basis(LIST_WIDTH)
                    .flex_grow(1. - open)
                    .min_w_0()
                    .h_full()
                    .when(open > 0., |this| this.border_r_1().border_color(border))
                    .child(if detail.is_some() {
                        self.render_list(cx)
                    } else {
                        self.render_overview(cx)
                    }),
            )
            .child(
                div()
                    .id("skill-detail")
                    .relative()
                    .debug_selector(|| "skill-detail".into())
                    .flex_basis(px(0.))
                    .flex_grow(open)
                    .min_w_0()
                    .h_full()
                    .overflow_hidden()
                    .when_some(detail, |this, detail| {
                        this.overflow_y_scroll().child(
                            div()
                                .size_full()
                                // Not squeezed while it opens.
                                .min_w(px(380.))
                                .max_w(px(920.))
                                .mx_auto()
                                .p_5()
                                .child(detail),
                        )
                    }),
            )
    }
}

/// Below a form: what there is to say, over the buttons.
fn footer(status: Option<(SharedString, Hsla)>) -> Div {
    v_flex()
        .flex_none()
        .w_full()
        .gap_2()
        .pt_1()
        .when_some(status, |this, (text, color)| {
            this.child(
                div()
                    .w_full()
                    .text_center()
                    .text_sm()
                    .text_color(color)
                    .child(text),
            )
        })
}

/// The projects a new skill can be for.
fn project_menu(
    menu: PopupMenu,
    projects: &[(String, SharedString, SharedString)],
    checked: Option<&str>,
    local: bool,
    page: &WeakEntity<SkillsView>,
) -> PopupMenu {
    let mut menu = menu
        .min_w(px(280.))
        .max_h(px(340.))
        .scrollable(true)
        .label(widgets::i18n::t("Folder"));
    for (project, name, parent) in projects {
        // Looked at when the menu opens, not before: looking at a folder under Desktop or
        // Documents can make macOS ask for access.
        if local && !std::path::Path::new(project).is_dir() {
            continue;
        }
        let (page, chosen) = (page.clone(), project.clone());
        let (name, parent) = (name.clone(), parent.clone());
        menu = menu.item(
            PopupMenuItem::element(move |_, cx| {
                let muted = cx.theme().muted_foreground;
                h_flex()
                    .debug_selector(|| format!("project:{name}"))
                    .max_w(px(380.))
                    .min_w_0()
                    .gap_2()
                    .child(Icon::new(IconName::Folder).small().text_color(muted))
                    .child(
                        div()
                            .flex_none()
                            .max_w(px(220.))
                            .truncate()
                            .child(name.clone()),
                    )
                    .child(
                        div()
                            .min_w_0()
                            .truncate()
                            .text_xs()
                            .text_color(muted)
                            .child(parent.clone()),
                    )
            })
            .checked(checked == Some(project.as_str()))
            .on_click(move |_, _, cx| {
                let chosen = chosen.clone();
                let _ = page.update(cx, |page, cx| page.choose_project(chosen, cx));
            }),
        );
    }
    if !local {
        return menu;
    }
    let page = page.clone();
    if !projects.is_empty() {
        menu = menu.separator();
    }
    menu.item(
        PopupMenuItem::new(widgets::i18n::t("Choose a folder…"))
            .icon(IconName::FolderOpen)
            .on_click(move |_, _, cx| {
                let _ = page.update(cx, |page, cx| page.pick_project(cx));
            }),
    )
}

/// An id for a dropdown whose menu depends on `key`.
fn menu_id(name: &'static str, key: &impl std::hash::Hash) -> ElementId {
    use std::hash::BuildHasher as _;

    ElementId::NamedInteger(
        name.into(),
        std::hash::BuildHasherDefault::<std::collections::hash_map::DefaultHasher>::default()
            .hash_one(key),
    )
}
