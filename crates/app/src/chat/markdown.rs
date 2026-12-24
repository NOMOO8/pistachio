//! Answers as markdown: the retained markdown of a block, the files it links to, and formulas
//! and prices written as the user typed them.

use super::*;

impl ChatView {
    /// A selectable markdown view of `source` for block `key`; `source_len` is the length of
    /// the transcript text it shows (kept to stream appends in).
    pub(super) fn new_markdown(
        key: BlockKey,
        source: &str,
        source_len: usize,
        cx: &mut Context<Self>,
    ) -> Markdown {
        let state = cx.new(|cx| TextViewState::markdown(source, cx).selectable(true));
        // The scroller measures every row once, those above the viewport included, so its
        // scrollbar is right from the first frame. gpui-kit parses a text over 4 KB in the
        // background, so such a row is first measured before its parse lands and would
        // keep that height until scrolled into view. Remeasure it when a parse lands: the
        // source of the parsed text changes then, and only then (selection and find
        // highlights notify too).
        let mut parsed = state.read(cx).rendered_text().source().len();
        let observer = cx.observe(&state, move |this, state, cx| {
            let len = state.read(cx).rendered_text().source().len();
            if len != parsed {
                parsed = len;
                this.remeasure_item(key.item, cx);
            }
        });
        Markdown {
            state,
            source_len,
            file_candidates: None,
            file_links: Vec::new(),
            _parsed: observer,
        }
    }

    /// Draws links on the files that finished answer blocks name: those in
    /// [`Self::unlinked`], or every block with `all` (the file list changed). Only blocks
    /// whose links changed are drawn again.
    pub(super) fn link_files(&mut self, all: bool, cx: &mut Context<Self>) {
        if !all && self.unlinked.is_empty() {
            return;
        }
        let session = self.session.read(cx);
        if !session.has_folder_tools() {
            self.unlinked.clear();
            return;
        }
        let running = session.is_running();
        let root = session.cwd().to_path_buf();
        let items = session.transcript().items();
        // Parsing runs at roughly 10 MB/s: a long session's answers are parsed in the
        // background, then linked.
        let unparsed: Vec<(BlockKey, String)> = items
            .iter()
            .filter_map(|item| match &item.kind {
                ItemKind::Assistant(assistant) => Some((item.id, assistant)),
                _ => None,
            })
            .flat_map(|(id, assistant)| {
                assistant
                    .blocks
                    .iter()
                    .enumerate()
                    .filter_map(move |(block, kind)| match &kind.kind {
                        BlockKind::Text(text) => Some((BlockKey { item: id, block }, text)),
                        _ => None,
                    })
            })
            .filter(|(key, text)| {
                (all || self.unlinked.contains(key))
                    && self.markdown.get(key).is_some_and(|markdown| {
                        markdown.file_candidates.is_none() && markdown.source_len == text.text.len()
                    })
            })
            .map(|(key, text)| (key, text.text.clone()))
            .collect();
        if unparsed.iter().map(|(_, text)| text.len()).sum::<usize>() > PARSE_INLINE_BYTES {
            self._parse_files = cx.spawn(async move |this, cx| {
                let parsed = cx
                    .background_executor()
                    .spawn(async move {
                        unparsed
                            .into_iter()
                            .map(|(key, text)| {
                                (key, text.len(), conversation::file_links::candidates(&text))
                            })
                            .collect::<Vec<_>>()
                    })
                    .await;
                let _ = this.update(cx, |this, cx| {
                    for (key, len, candidates) in parsed {
                        if let Some(markdown) = this.markdown.get_mut(&key)
                            && markdown.source_len == len
                        {
                            markdown.file_candidates = Some(candidates);
                        }
                    }
                    this.link_files(all, cx);
                });
            });
            return;
        }
        let mut redraw = Vec::new();
        for (index, item) in items.iter().enumerate() {
            let ItemKind::Assistant(assistant) = &item.kind else {
                continue;
            };
            for (block_index, block) in assistant.blocks.iter().enumerate() {
                let BlockKind::Text(text) = &block.kind else {
                    continue;
                };
                let key = BlockKey {
                    item: item.id,
                    block: block_index,
                };
                if !all && !self.unlinked.contains(&key) {
                    continue;
                }
                // The text still streaming in.
                if running && index + 1 == items.len() && block_index + 1 == assistant.blocks.len()
                {
                    continue;
                }
                let Some(markdown) = self.markdown.get_mut(&key) else {
                    continue;
                };
                if markdown.source_len != text.text.len() {
                    continue;
                }
                self.unlinked.remove(&key);
                let candidates = markdown
                    .file_candidates
                    .get_or_insert_with(|| conversation::file_links::candidates(&text.text));
                let links: Vec<(&conversation::file_links::Candidate, &str)> = candidates
                    .iter()
                    .filter_map(|candidate| {
                        Some((candidate, self.files.resolve(&candidate.path, &root)?))
                    })
                    .collect();
                let urls: Vec<String> = links
                    .iter()
                    .map(|(candidate, file)| conversation::file_links::url(file, candidate.line))
                    .collect();
                if urls != markdown.file_links {
                    redraw.push((
                        markdown.state.clone(),
                        conversation::file_links::link(&text.text, &links),
                    ));
                    markdown.file_links = urls;
                }
            }
        }
        for (state, text) in redraw {
            state.update(cx, |state, cx| state.set_text(&text, cx));
        }
    }
}

/// Markdown that renders `text` exactly as typed: punctuation is written as character references
/// (`&#40;`), which Markdown never reads as syntax (no emphasis, links, headings, code or math),
/// line breaks are kept, and leading indentation stays text instead of becoming a code block.
/// Copying the rendered text gives the original back. Not backslash escapes: the chat reads
/// `\(…\)` and `\[…\]` as formulas, so "log(2.5)" escaped that way was drawn as math.
pub(super) fn literal_markdown(text: &str) -> String {
    use std::fmt::Write as _;
    let lines: Vec<&str> = text.lines().collect();
    let mut out = String::with_capacity(text.len() + text.len() / 4);
    for (index, line) in lines.iter().enumerate() {
        if line.trim().is_empty() {
            out.push('\n');
            continue;
        }
        let body = line.trim_start();
        for c in line[..line.len() - body.len()].chars() {
            out.push_str(if c == '\t' {
                "&#32;&#32;&#32;&#32;"
            } else {
                "&#32;"
            });
        }
        for c in body.trim_end().chars() {
            if c.is_ascii_punctuation() {
                let _ = write!(out, "&#{};", u32::from(c));
            } else {
                out.push(c);
            }
        }
        // A trailing backslash is a hard line break, unless the paragraph ends here.
        let next_is_text = lines
            .get(index + 1)
            .is_some_and(|next| !next.trim().is_empty());
        out.push_str(if next_is_text { "\\\n" } else { "\n" });
    }
    out
}

/// Renders a markdown view for `state` (helper so rows stay declarative). Fenced code blocks
/// get their language label and a copy button in the top-right corner.
pub(crate) fn markdown_view(state: &Entity<TextViewState>) -> TextView {
    TextView::new(state)
        .selectable(true)
        .markdown_extensions(conversation::file_links::markdown_extensions())
        .on_link_click(
            |url, _, window, cx| match conversation::file_links::parse_url(url) {
                Some((path, line)) => {
                    window.dispatch_action(Box::new(OpenFileLink { path, line }), cx);
                }
                None => cx.open_url(url),
            },
        )
        .code_block_actions(|block, _, cx| {
            let muted = cx.theme().muted_foreground;
            h_flex()
                .gap_1()
                .items_center()
                .when_some(
                    block.lang().filter(|lang| !lang.is_empty()),
                    |this, lang| this.child(div().pl_1().text_xs().text_color(muted).child(lang)),
                )
                .child(
                    widgets::CopyButton::new("copy", block.code()).tooltip(widgets::i18n::t("Copy code")),
                )
        })
}

#[cfg(test)]
mod tests {
    use super::literal_markdown;
    use pretty_assertions::assert_eq;

    #[test]
    fn user_text_renders_literally() {
        assert_eq!(
            literal_markdown("tell me something funny"),
            "tell me something funny\n"
        );
        assert_eq!(
            literal_markdown("# a *b* (c)\n  x\n\nnext"),
            "&#35; a &#42;b&#42; &#40;c&#41;\\\n&#32;&#32;x\n\nnext\n"
        );
    }

    /// What is typed is shown as it is, through the chat's own Markdown extensions (math too):
    /// "log(2.6778)" once came out as a formula.
    #[gpui_kit::test]
    fn typed_text_is_shown_as_typed(cx: &mut gpui_kit::TestAppContext) {
        for typed in [
            "do log(2.6778)",
            "# not a *heading* [x](y) $5 and $10, `code`, <b>tag</b> & 1) two",
            "\\(x^2\\) and $x$ stay text",
            "[1, 2, 3]",
            "a_b_c **d** ~~e~~ > quote",
        ] {
            assert_eq!(shown(&literal_markdown(typed), cx), typed, "{typed}");
        }
    }
    /// The text a chat view shows for `source`, with the chat's own Markdown extensions.
    fn shown(source: &str, cx: &mut gpui_kit::TestAppContext) -> String {
        use gpui_kit::AppContext as _;
        use gpui_kit::component::text::TextViewState;

        struct Host(gpui_kit::Entity<TextViewState>);
        impl gpui_kit::Render for Host {
            fn render(
                &mut self,
                _: &mut gpui_kit::Window,
                _: &mut gpui_kit::Context<Self>,
            ) -> impl gpui_kit::IntoElement {
                super::markdown_view(&self.0)
            }
        }

        cx.update(gpui_kit::component::init);
        let state = cx.update(|cx| cx.new(|cx| TextViewState::markdown(source, cx)));
        let host = state.clone();
        let window = cx.add_window(move |_, _| Host(host));
        // The view applies the extensions when it draws, then parses again.
        for _ in 0..2 {
            window.update(cx, |_, window, _| window.refresh()).unwrap();
            cx.run_until_parked();
        }
        state.read_with(cx, |state, _| {
            state.rendered_text().as_str().trim().to_owned()
        })
    }

    /// Formulas are drawn (their text is their source, for copying); prices around them stay
    /// prose with their emphasis. Without the math plugin, `*y*` would be emphasis.
    #[gpui_kit::test]
    fn formulas_and_prices_together(cx: &mut gpui_kit::TestAppContext) {
        assert_eq!(
            shown(
                "Since $x*y*z$ holds, **$4.0 trillion** and \\(x^2\\) cost $5 and $10.",
                cx
            ),
            "Since $x*y*z$ holds, $4.0 trillion and \\(x^2\\) cost $5 and $10."
        );
        // The same text without the plugin (a plain view): no formulas.
        let plain = {
            use gpui_kit::AppContext as _;
            let state = cx.update(|cx| {
                cx.new(|cx| {
                    gpui_kit::component::text::TextViewState::markdown("Since $x*y*z$ holds", cx)
                })
            });
            cx.run_until_parked();
            state.read_with(cx, |state, _| {
                state.rendered_text().as_str().trim().to_owned()
            })
        };
        assert_eq!(plain, "Since $xyz$ holds");
        // A formula KaTeX can't read shows as written.
        assert_eq!(shown("bad $\\frac{a}{$ here", cx), "bad $\\frac{a}{$ here");
        // Code keeps its dollars.
        assert_eq!(shown("run `echo $HOME $1`", cx), "run echo $HOME $1");
    }

    /// Dollar amounts are prose, not math, also in a plain view without the math plugin:
    /// reading "$4.0 trillion** — about **$" as one formula broke the bold around it.
    #[gpui_kit::test]
    fn dollar_amounts_keep_their_emphasis(cx: &mut gpui_kit::TestAppContext) {
        use gpui_kit::AppContext as _;
        use gpui_kit::component::text::TextViewState;

        cx.update(gpui_kit::component::init);
        let source = "Roughly **$4.0 trillion** — about **$4.02T** per StockAnalysis, while \
                      Capital.com shows **$3.99T**.";
        let state = cx.update(|cx| cx.new(|cx| TextViewState::markdown(source, cx)));
        cx.run_until_parked();
        let text = state.read_with(cx, |state, _| state.rendered_text().as_str().to_owned());
        assert_eq!(
            text.trim(),
            "Roughly $4.0 trillion — about $4.02T per StockAnalysis, while Capital.com shows \
             $3.99T."
        );
    }
}
