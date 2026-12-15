//! The `monitor` tool's watchers, as its own widget says (see [`sandbox::monitor`]), and whether
//! the Watchers tab opened by itself yet.

#[derive(Default)]
pub(super) struct Watchers {
    state: Option<sandbox::monitor::State>,
    /// The Watchers tab opened by itself for this session's first watcher.
    opened: bool,
}

impl Watchers {
    pub(super) fn state(&self) -> Option<&sandbox::monitor::State> {
        self.state.as_ref()
    }

    /// Whether a watcher runs or a wake-up waits.
    pub(super) fn is_active(&self) -> bool {
        self.state
            .as_ref()
            .is_some_and(sandbox::monitor::State::is_active)
    }

    /// The widget's `lines` (`None`: it is gone).
    pub(super) fn set(&mut self, lines: Option<&[String]>) {
        self.state = lines.and_then(sandbox::monitor::State::parse);
    }

    /// pi stopped, and the watchers with it: whether there were any.
    pub(super) fn ended(&mut self) -> bool {
        self.state.take().is_some()
    }

    /// True once, when the first watcher started (`watching`: one is active and pi runs).
    pub(super) fn take_opening(&mut self, watching: bool) -> bool {
        let first = !self.opened && watching;
        self.opened |= first;
        first
    }
}

#[cfg(test)]
mod tests {
    use super::Watchers;

    /// The tab opens by itself for the first watcher only.
    #[test]
    fn opens_once() {
        let mut watchers = Watchers::default();
        assert!(!watchers.take_opening(false));
        assert!(watchers.take_opening(true));
        assert!(!watchers.take_opening(true));
    }

    /// A widget that is gone, or isn't the monitor's, is no watchers.
    #[test]
    fn none_until_the_widget_says() {
        let mut watchers = Watchers::default();
        watchers.set(Some(&["something else".to_owned()]));
        assert!(watchers.state().is_none() && !watchers.is_active());
        watchers.set(None);
        assert!(!watchers.ended());
    }
}
