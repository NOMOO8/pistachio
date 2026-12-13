use std::rc::Rc;

use gpui::{
    AnyElement, App, BoxShadow, IntoElement,
    ParentElement as _, SharedString, StyleRefinement, Styled, Window, div, point,
    prelude::FluentBuilder as _, px,
};

use crate::{
    ActiveTheme, StyledExt,
    group_box::{GroupBox, GroupBoxVariant, GroupBoxVariants},
    h_flex,
    label::Label,
    setting::{RenderOptions, SettingItem, search::{Highlight, highlighted}},
    v_flex,
};

/// Pistachio: how strong the glow of a picked group's title (and lines) is, `delta` into it: full at once,
/// held for a moment, then fading out.
pub(super) fn glow(delta: f32) -> f32 {
    const HOLD: f32 = 0.15;
    if delta < HOLD {
        1.
    } else {
        (1. - (delta - HOLD) / (1. - HOLD)).powi(2)
    }
}

/// A setting group that can contain multiple setting items.
#[derive(Clone)]
pub struct SettingGroup {
    style: StyleRefinement,
    footer: Option<Rc<dyn Fn(&mut Window, &mut App) -> AnyElement>>,
    variant: Option<GroupBoxVariant>,

    pub(super) title: Option<SharedString>,
    pub(super) description: Option<SharedString>,
    pub(super) items: Vec<SettingItem>,
    // Pistachio: for the app's own search.
    pub(super) search_title: Option<SharedString>,
    pub(super) about: Option<SharedString>,
    pub(super) keywords: Vec<SharedString>,
    pub(super) topics: Vec<SharedString>,
}

impl Styled for SettingGroup {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }
}

impl SettingGroup {
    /// Create a new setting group.
    pub fn new() -> Self {
        Self {
            style: StyleRefinement::default(),
            footer: None,
            variant: None,
            title: None,
            description: None,
            items: Vec::new(),
            search_title: None,
            about: None,
            keywords: Vec::new(),
            topics: Vec::new(),
        }
    }

    /// Pistachio: what the search calls a group whose title is an element of its own.
    pub fn search_title(mut self, title: impl Into<SharedString>) -> Self {
        self.search_title = Some(title.into());
        self
    }

    /// Pistachio: what the search says of the group when its description doesn't show why it
    /// was found, or it has none.
    pub fn about(mut self, about: impl Into<SharedString>) -> Self {
        self.about = Some(about.into());
        self
    }

    /// Pistachio: words the group shows that the search can't read (names in a list).
    pub fn keywords<I, S>(mut self, keywords: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<SharedString>,
    {
        self.keywords = keywords.into_iter().map(Into::into).collect();
        self
    }

    /// Pistachio: what the group is about, in words it does not show: the search lists it as
    /// related.
    pub fn topics<I, S>(mut self, topics: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<SharedString>,
    {
        self.topics = topics.into_iter().map(Into::into).collect();
        self
    }

    /// Set the label of the setting group, default is None.
    pub fn title(mut self, title: impl Into<SharedString>) -> Self {
        self.title = Some(title.into());
        self
    }

    /// Set the description of the setting group, default is None.
    pub fn description(mut self, description: impl Into<SharedString>) -> Self {
        self.description = Some(description.into());
        self
    }

    /// Set the variant of the group surface, overriding the variant set via
    /// `Settings::with_group_variant` for this group, default is None (use the
    /// settings-level variant).
    ///
    /// For example, `GroupBoxVariant::Normal` presents the items directly,
    /// without the card surface a global `Outline` or `Fill` default draws
    /// around the group.
    pub fn variant(mut self, variant: GroupBoxVariant) -> Self {
        self.variant = Some(variant);
        self
    }

    /// Render supporting content below, and outside, the group's surface.
    ///
    /// The footer aligns with the group title and renders as small muted text,
    /// like a description. It scrolls with the group and follows its search
    /// visibility; it does not add an independently searchable item or a
    /// sidebar entry, and a group needs at least one item to be shown.
    pub fn footer<F, E>(mut self, footer: F) -> Self
    where
        E: IntoElement,
        F: Fn(&mut Window, &mut App) -> E + 'static,
    {
        self.footer = Some(Rc::new(move |window, cx| {
            footer(window, cx).into_any_element()
        }));
        self
    }

    /// Add a setting item to the group.
    pub fn item(mut self, item: SettingItem) -> Self {
        self.items.push(item);
        self
    }

    /// Add multiple setting items to the group.
    pub fn items<I>(mut self, items: I) -> Self
    where
        I: IntoIterator<Item = SettingItem>,
    {
        self.items.extend(items);
        self
    }

    /// Return true if any of the setting items in the group match the given query.
    pub(super) fn is_match(&self, query: &str, cx: &App) -> bool {
        self.items.iter().any(|item| item.is_match(query, cx))
    }

    pub(super) fn is_resettable(&self, query: &str, cx: &App) -> bool {
        self.items
            .iter()
            .any(|item| item.is_match(query, cx) && item.is_resettable(cx))
    }

    pub(crate) fn render(
        self,
        query: &str,
        highlight: &Highlight,
        options: &RenderOptions,
        window: &mut Window,
        cx: &mut App,
    ) -> impl IntoElement {
        GroupBox::new()
            .id(SharedString::from(format!("group-{}", options.group_ix())))
            .with_variant(self.variant.unwrap_or(options.group_variant()))
            .when_some(self.title.clone(), |this, title| {
                // Pistachio: the title is centred, and glows for a moment after it is picked
                // in the sidebar.
                let muted = cx.theme().muted_foreground;
                let foreground = cx.theme().foreground;
                // A size up from the text around it, so sections stand apart.
                let heading = div().text_lg().child(highlighted(title, highlight, cx));
                // The letters brighten to white with a faint haze around them, then fade back.
                let heading = match options.flash() {
                    Some(progress) => {
                        let glow = glow(progress);
                        heading
                            .text_color(muted.blend(foreground.opacity(glow)))
                            .shadow(vec![BoxShadow {
                                color: foreground.opacity(0.16 * glow),
                                offset: point(px(0.), px(0.)),
                                blur_radius: px(16.),
                                spread_radius: px(-2.),
                                inset: false,
                            }])
                    }
                    None => heading,
                };
                this.title(v_flex().gap_1().child(h_flex().w_full().justify_center().child(heading)).when_some(
                    self.description.clone(),
                    |this, description| {
                        this.child(
                            Label::new(description)
                                .text_sm()
                                .text_color(cx.theme().muted_foreground),
                        )
                    },
                ))
            })
            .gap_4()
            .children(self.items.iter().enumerate().filter_map(|(item_ix, item)| {
                if item.is_match(&query, cx) {
                    Some(
                        item.clone()
                            .render_item(&options.with_item_ix(item_ix), highlight, window, cx),
                    )
                } else {
                    None
                }
            }))
            .when_some(self.footer, |this, footer| this.footer(footer(window, cx)))
            .refine_style(&self.style)
    }

    pub(crate) fn reset(&self, query: &str, window: &mut Window, cx: &mut App) {
        for item in &self.items {
            if item.is_match(query, cx) {
                item.reset(window, cx);
            }
        }
    }
}
