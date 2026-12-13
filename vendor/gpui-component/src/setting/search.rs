//! Pistachio: a search of the app's own, in place of the filter: the app finds and draws the
//! results; a click on one opens its page at its section, with a way back to them.

use std::rc::Rc;

use gpui::{AnyElement, App, IntoElement as _, SharedString, Window};

use super::{SelectIndex, SettingItem, SettingPage};
use crate::Icon;

/// Opens the page (and section) of a result.
pub type OpenResult = Rc<dyn Fn(SelectIndex, &mut App)>;

pub trait SettingsSearch {
    /// Looks for `query` in `pages`: how many results each of them has.
    fn search(&self, query: &SharedString, pages: &[SettingPage], cx: &App) -> Vec<usize>;

    /// The list of what the last [`Self::search`] found.
    fn results(&self, open: OpenResult, window: &mut Window, cx: &mut App) -> AnyElement;

    /// `text` of an opened page, with what the search matched in color.
    fn highlighted(&self, text: SharedString, cx: &App) -> AnyElement;
}

/// The search whose result is open, if one is.
pub(super) type Highlight = Option<Rc<dyn SettingsSearch>>;

pub(super) fn highlighted(text: SharedString, highlight: &Highlight, cx: &App) -> AnyElement {
    match highlight {
        Some(search) => search.highlighted(text, cx),
        None => text.into_any_element(),
    }
}

/// What can be found: a page, a section, or a setting.
#[derive(Clone)]
pub struct SettingText {
    pub index: SelectIndex,
    pub icon: Option<Icon>,
    /// The page it is on; `None` when it is the page itself.
    pub page: Option<SharedString>,
    /// The section a setting is in, if that has a title.
    pub section: Option<SharedString>,
    pub title: SharedString,
    pub text: SharedString,
    /// What to say of it when its text doesn't show why it was found.
    pub about: Option<SharedString>,
    pub keywords: Vec<SharedString>,
    pub topics: Vec<SharedString>,
}

impl SettingPage {
    /// What can be found on this page, the `page_ix`th.
    pub fn texts(&self, page_ix: usize, cx: &App) -> Vec<SettingText> {
        let mut texts = vec![SettingText {
            index: SelectIndex {
                page_ix,
                group_ix: None,
            },
            icon: self.icon.clone(),
            page: None,
            section: None,
            title: self.title.clone(),
            text: self.description.clone().unwrap_or_default(),
            about: None,
            keywords: Vec::new(),
            topics: self.topics.clone(),
        }];
        for (group_ix, group) in self.groups.iter().enumerate() {
            let index = SelectIndex {
                page_ix,
                group_ix: Some(group_ix),
            };
            // A section with rows of its own making, which have no titles to find them by.
            let mut keywords = group.keywords.clone();
            for item in &group.items {
                if let SettingItem::Element { keywords: own, .. } = item {
                    keywords.extend(own.iter().cloned());
                }
            }
            let title = group.search_title.clone().or_else(|| group.title.clone());
            let named = group
                .items
                .iter()
                .any(|item| matches!(item, SettingItem::Item { .. }));
            if let Some(title) = title
                && (!named || !keywords.is_empty() || !group.topics.is_empty())
            {
                texts.push(SettingText {
                    index,
                    icon: self.icon.clone(),
                    page: Some(self.title.clone()),
                    section: None,
                    title,
                    text: group.description.clone().unwrap_or_default(),
                    about: group.about.clone(),
                    keywords,
                    topics: group.topics.clone(),
                });
            }
            for item in &group.items {
                if let SettingItem::Item {
                    title,
                    description,
                    keywords,
                    topics,
                    ..
                } = item
                {
                    texts.push(SettingText {
                        index,
                        icon: self.icon.clone(),
                        page: Some(self.title.clone()),
                        section: group.title.clone(),
                        title: title.clone(),
                        text: description
                            .as_ref()
                            .map(|text| text.get_text(cx))
                            .unwrap_or_default(),
                        about: None,
                        keywords: keywords.clone(),
                        topics: topics.clone(),
                    });
                }
            }
        }
        texts
    }
}
