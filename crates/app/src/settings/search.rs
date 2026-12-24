//! The search in Settings: the list of what was found, the best match first, then what is
//! related to it. How things are found is the `settings-search` crate's.

use std::cell::RefCell;
use std::rc::Rc;

use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::setting::{
    OpenResult, SettingPage, SettingText, SettingsSearch, result_count,
};
use gpui_kit::component::{ActiveTheme as _, Icon, Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use settings_search::{Entry, Found, Hit, Index, excerpt, matched};
use widgets::theme::palette;

/// What the search keeps while Settings is open.
#[derive(Default)]
pub(super) struct Search(RefCell<Option<Last>>);

struct Last {
    query: SharedString,
    texts: Vec<SettingText>,
    index: Index,
    found: Found,
}

impl Search {
    pub(super) fn shared() -> Rc<Self> {
        Rc::default()
    }
}

/// `text` as the search sees it.
pub(super) fn entry(text: &SettingText) -> Entry {
    let list = |words: &[SharedString]| words.iter().map(ToString::to_string).collect();
    Entry {
        title: text.title.to_string(),
        section: text.section.as_deref().unwrap_or_default().to_owned(),
        page: text.page.as_deref().unwrap_or_default().to_owned(),
        text: text.text.to_string(),
        keywords: list(&text.keywords),
        topics: list(&text.topics),
        // It is shown only for a result that is related, so it isn't matched like the text.
        about: text.about.as_deref().unwrap_or_default().to_owned(),
    }
}

impl SettingsSearch for Search {
    fn search(&self, query: &SharedString, pages: &[SettingPage], cx: &App) -> Vec<usize> {
        let texts: Vec<_> = pages
            .iter()
            .enumerate()
            .flat_map(|(page_ix, page)| page.texts(page_ix, cx))
            .collect();
        let entries: Vec<_> = texts.iter().map(entry).collect();
        let mut last = self.0.borrow_mut();
        // The texts change now and then: with what is downloaded, chosen or connected. Settings
        // also draws when nothing did.
        let (index, found) = match last.take() {
            Some(last) if last.index.entries() == entries => {
                let found = (last.query == *query).then_some(last.found);
                (last.index, found)
            }
            _ => (Index::new(entries), None),
        };
        let found = found.unwrap_or_else(|| index.search(query));
        let mut counts = vec![0; pages.len()];
        for hit in &found.hits {
            counts[texts[hit.entry].index.page_ix] += 1;
        }
        *last = Some(Last {
            query: query.clone(),
            texts,
            index,
            found,
        });
        counts
    }

    fn results(&self, open: OpenResult, _: &mut Window, cx: &mut App) -> AnyElement {
        let last = self.0.borrow();
        let Some(Last { texts, found, .. }) = &*last else {
            return div().into_any_element();
        };
        let muted = cx.theme().muted_foreground;
        if found.hits.is_empty() {
            return div()
                .debug_selector(|| "settings-no-results".into())
                .size_full()
                .pt(px(150.))
                .text_sm()
                .text_center()
                .text_color(muted)
                .child(widgets::i18n::t("No matching settings"))
                .into_any_element();
        }
        let label = |text: SharedString| {
            div()
                .px_4()
                .pt_3()
                .pb_1()
                .text_xs()
                .text_color(muted)
                .child(text)
        };
        let row = |hit: &Hit| {
            let words = &found.words;
            result(&texts[hit.entry], hit, words, open.clone(), cx).into_any_element()
        };
        let first_related = found.hits.iter().position(|hit| hit.related);
        let (matches, related) = found
            .hits
            .split_at(first_related.unwrap_or(found.hits.len()));
        v_flex()
            .id("settings-results")
            .debug_selector(|| "settings-results".into())
            .size_full()
            .overflow_y_scrollbar()
            .child(label(result_count(found.hits.len())))
            .children(matches.iter().map(row))
            .when(!related.is_empty(), |this| {
                this.child(label(widgets::i18n::t("Related").into()))
                    .children(related.iter().map(row))
            })
            .pb_2()
            .into_any_element()
    }

    fn highlighted(&self, text: SharedString, cx: &App) -> AnyElement {
        match &*self.0.borrow() {
            Some(last) => highlighted(text, &last.found.words, cx),
            None => text.into_any_element(),
        }
    }
}

/// `text` with what `words` match in green.
fn highlighted(text: SharedString, words: &[String], cx: &App) -> AnyElement {
    let color = palette(cx).accent_icon;
    let ranges = matched(&text, words);
    StyledText::new(text)
        .with_highlights(ranges.into_iter().map(|range| (range, color.into())))
        .into_any_element()
}

/// Where a result is: "Page", "SSH connections", "General › Start".
fn place(text: &SettingText) -> SharedString {
    match (&text.page, &text.section) {
        (None, _) => widgets::i18n::t("Page").into(),
        (Some(page), None) => page.clone(),
        (Some(page), Some(section)) => format!("{page} › {section}").into(),
    }
}

/// The line below a result's title: from the sentence that matched; for one that is related,
/// what it has to do with it.
fn line(text: &SettingText, related: bool, words: &[String]) -> SharedString {
    match &text.about {
        Some(about) if related || text.text.is_empty() => about.clone(),
        _ => excerpt(&text.text, words).to_owned().into(),
    }
}

fn result(
    text: &SettingText,
    hit: &Hit,
    words: &[String],
    open: OpenResult,
    cx: &App,
) -> impl IntoElement {
    let theme = cx.theme();
    let (muted, hover) = (theme.muted_foreground, theme.accent);
    let place = place(text);
    let line = line(text, hit.related, words);
    // Why it was found, when neither its title nor that line shows it.
    let keyword = hit
        .keyword
        .clone()
        .filter(|_| matched(&text.title, words).is_empty() && matched(&line, words).is_empty());
    let index = text.index;
    let id = SharedString::from(format!("result: {place}: {}", text.title));
    h_flex()
        .id(id.clone())
        .debug_selector(move || id.to_string())
        .role(Role::Button)
        .aria_label(format!("{}, {place}", text.title))
        .w_full()
        .flex_none()
        .items_start()
        .gap(px(11.))
        .px_4()
        .py_2()
        .text_sm()
        .cursor_pointer()
        .hover(move |this| this.bg(hover))
        .child(
            div()
                .flex_none()
                .pt(px(3.5))
                .text_color(muted)
                .children(text.icon.clone().map(Icon::small)),
        )
        .child(
            v_flex()
                .flex_1()
                .min_w_0()
                .gap(px(3.))
                .child(
                    h_flex()
                        .gap(px(7.))
                        .child(
                            div()
                                .min_w_0()
                                .child(highlighted(text.title.clone(), words, cx)),
                        )
                        .children(keyword.map(|keyword| {
                            div()
                                .debug_selector(|| format!("keyword: {keyword}"))
                                .flex_none()
                                .px(px(6.))
                                .text_xs()
                                .line_height(px(17.))
                                .text_color(muted)
                                .border_1()
                                .border_color(theme.input)
                                .rounded(px(6.))
                                .child(highlighted(keyword.into(), words, cx))
                        })),
                )
                .when(!line.is_empty(), |this| {
                    this.child(
                        div()
                            .w_full()
                            .truncate()
                            .text_color(muted)
                            .child(highlighted(line, words, cx)),
                    )
                }),
        )
        .child(
            div()
                .flex_none()
                .pt(px(1.))
                .text_xs()
                .text_color(muted)
                .child(place),
        )
        .on_click(move |_, _, cx| open(index, cx))
}
