//! The resumed session's history as read from its file (see [`pi_sessions::branch`]), shown
//! until pi's own history arrives.

use gpui_kit::Task;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
enum Stage {
    #[default]
    None,
    /// Being read in the background (a long file).
    Reading,
    Shown,
    /// pi's history arrived: a late preview must not replace it.
    Superseded,
}

pub(super) struct Preview {
    stage: Stage,
    /// Reads a long file in the background.
    task: Task<()>,
}

impl Default for Preview {
    fn default() -> Self {
        Self {
            stage: Stage::None,
            task: Task::ready(()),
        }
    }
}

impl Preview {
    /// The file is read in the background by `task`.
    pub(super) fn reading(&mut self, task: Task<()>) {
        self.stage = Stage::Reading;
        self.task = task;
    }

    /// The background read ended; what it read may be shown now.
    pub(super) fn read(&mut self) {
        if self.stage == Stage::Reading {
            self.stage = Stage::None;
        }
    }

    /// Whether a preview may fill the transcript: none is shown or being read, and pi's
    /// history has not arrived.
    pub(super) fn may_show(&self) -> bool {
        self.stage == Stage::None
    }

    /// A preview fills the transcript.
    pub(super) fn shown(&mut self) {
        self.stage = Stage::Shown;
    }

    /// pi's history arrived: whether a preview was shown (it may be the same).
    pub(super) fn superseded(&mut self) -> bool {
        let shown = self.stage == Stage::Shown;
        self.stage = Stage::Superseded;
        shown
    }

    /// pi could not start: a file still being read is not shown.
    pub(super) fn cancel(&mut self) {
        self.task = Task::ready(());
    }
}

#[cfg(test)]
mod tests {
    use super::Preview;

    /// A preview shows until pi's history arrives, and never after.
    #[test]
    fn shows_until_pi_answers() {
        let mut preview = Preview::default();
        assert!(preview.may_show());
        preview.shown();
        assert!(!preview.may_show());
        assert!(preview.superseded());
        assert!(!preview.may_show());
        preview.read();
        assert!(!preview.may_show(), "a late read stays out");
        assert!(!preview.superseded());
    }
}
