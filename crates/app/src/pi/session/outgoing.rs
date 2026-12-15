//! What waits to be sent to pi: prompts not sent yet, the one pi has not answered, and the
//! images of the messages in pi's queue.
//!
//! pi gets one prompt at a time, each after the previous was accepted, so a second message
//! never arrives while pi still thinks it is idle (it would start a second run or be refused
//! as busy).

use std::collections::VecDeque;

use pi_rpc::protocol::ImageContent;

use crate::pi::queued::QueuedPrompts;

/// A prompt waiting to be sent to pi.
pub(super) struct PendingPrompt {
    pub(super) text: String,
    pub(super) images: Vec<ImageContent>,
    /// Queue it behind the current run (Alt+Enter) instead of steering it (Enter).
    pub(super) follow_up: bool,
}

/// The prompt pi has not answered yet. It is kept to give it back if pi refuses it.
pub(super) struct Sending {
    pub(super) prompt: PendingPrompt,
    /// [`super::PiSession`]'s runs started when it was sent.
    pub(super) runs_before: u64,
    /// Nothing was said in the conversation before it: it names it once pi accepts it.
    pub(super) first: bool,
}

#[derive(Default)]
pub(super) struct Outgoing {
    /// Prompts not yet sent.
    outbox: VecDeque<PendingPrompt>,
    /// The prompt that was sent and that pi has not answered yet.
    sending: Option<Sending>,
    /// The prompts in pi's queue, for their images.
    queued: QueuedPrompts,
    /// `clear_queue` commands pi has not answered yet. The queue updates they cause don't
    /// mean that messages were delivered.
    clearing_queue: usize,
}

impl Outgoing {
    /// Adds a prompt to send after the others.
    pub(super) fn push(&mut self, prompt: PendingPrompt) {
        self.outbox.push_back(prompt);
    }

    /// Puts a prompt back, first in line.
    pub(super) fn put_back(&mut self, prompt: PendingPrompt) {
        self.outbox.push_front(prompt);
    }

    /// A prompt was sent and pi has not answered it yet.
    pub(super) fn is_sending(&self) -> bool {
        self.sending.is_some()
    }

    /// Prompts wait to be sent.
    pub(super) fn has_waiting(&self) -> bool {
        !self.outbox.is_empty()
    }

    /// The prompts waiting to be sent.
    pub(super) fn waiting(&self) -> impl Iterator<Item = &PendingPrompt> {
        self.outbox.iter()
    }

    /// Takes the next prompt out of the outbox, as the one being sent (`runs_before` and
    /// `first` as [`Sending`] says).
    pub(super) fn send_next(&mut self, runs_before: u64, first: bool) -> Option<&PendingPrompt> {
        let prompt = self.outbox.pop_front()?;
        self.queued
            .sending(&prompt.text, prompt.images.clone(), prompt.follow_up);
        let sending = self.sending.insert(Sending {
            prompt,
            runs_before,
            first,
        });
        Some(&sending.prompt)
    }

    /// pi answered the prompt being sent, and `queued` it behind the run under way or not:
    /// that prompt, unless pi stopped and it was given back already.
    pub(super) fn answered(&mut self, queued: bool) -> Option<Sending> {
        let sent = self.sending.take()?;
        if queued {
            self.queued.accepted();
        } else {
            self.queued.not_queued();
        }
        Some(sent)
    }

    /// pi stopped, `runs_started` runs in: the prompt being sent goes back first in line if no
    /// run started since it was sent (pi did not take it), and pi's queue is gone.
    pub(super) fn stopped(&mut self, runs_started: u64) {
        if let Some(sent) = self.sending.take()
            && runs_started == sent.runs_before
        {
            self.outbox.push_front(sent.prompt);
        }
        self.queued = QueuedPrompts::default();
    }

    /// Removes the prompts waiting to be sent: their texts and images, or `None` when there
    /// are none.
    pub(super) fn take_waiting(&mut self) -> Option<(Vec<String>, Vec<ImageContent>)> {
        if self.outbox.is_empty() {
            return None;
        }
        let mut texts = Vec::new();
        let mut images = Vec::new();
        for prompt in self.outbox.drain(..) {
            if !prompt.text.is_empty() {
                texts.push(prompt.text);
            }
            images.extend(prompt.images);
        }
        Some((texts, images))
    }

    /// Removes the `index`th prompt waiting to be sent.
    pub(super) fn remove_waiting(&mut self, index: usize) -> Option<PendingPrompt> {
        self.outbox.remove(index)
    }

    /// pi's queue changed (`steering` and `follow_up` are in it now).
    pub(super) fn queue_updated(&mut self, steering: &[String], follow_up: &[String]) {
        if self.clearing_queue == 0 {
            self.queued.update(steering, follow_up);
        }
    }

    /// A run settled; `queue_empty` when pi's queue is empty.
    pub(super) fn settled(&mut self, queue_empty: bool) {
        if self.clearing_queue == 0 && queue_empty {
            self.queued.clear();
        }
    }

    /// pi's queue belongs to another session now.
    pub(super) fn forget_queue(&mut self) {
        self.queued.clear();
    }

    /// pi was asked to clear its queue.
    pub(super) fn clearing(&mut self) {
        self.clearing_queue += 1;
    }

    /// pi cleared its queue of `steering` and `follow_up` (`None` when it could not): their
    /// images.
    pub(super) fn cleared(&mut self, cleared: Option<(&[String], &[String])>) -> Vec<ImageContent> {
        self.clearing_queue -= 1;
        cleared.map_or_default(|(steering, follow_up)| self.queued.take(steering, follow_up))
    }
}

#[cfg(test)]
mod tests {
    use pi_rpc::protocol::ImageContent;
    use pretty_assertions::assert_eq;

    use super::{Outgoing, PendingPrompt};

    fn prompt(text: &str, images: usize) -> PendingPrompt {
        PendingPrompt {
            text: text.to_owned(),
            images: (0..images)
                .map(|ix| ImageContent::new(format!("{text}{ix}"), "image/png"))
                .collect(),
            follow_up: false,
        }
    }

    fn waiting(outgoing: &Outgoing) -> Vec<&str> {
        outgoing
            .waiting()
            .map(|prompt| prompt.text.as_str())
            .collect()
    }

    /// One prompt at a time: the next waits until pi answered the one being sent.
    #[test]
    fn sends_one_at_a_time() {
        let mut outgoing = Outgoing::default();
        outgoing.push(prompt("a", 0));
        outgoing.push(prompt("b", 0));
        let sent = outgoing
            .send_next(3, true)
            .map(|prompt| prompt.text.clone());
        assert_eq!(sent.as_deref(), Some("a"));
        assert!(outgoing.is_sending());
        assert_eq!(waiting(&outgoing), ["b"]);
        let answered = outgoing.answered(false).unwrap();
        assert_eq!((answered.runs_before, answered.first), (3, true));
        assert!(!outgoing.is_sending());
        assert!(outgoing.answered(false).is_none(), "answered once");
    }

    /// pi stopped: a prompt it never took goes back first in line; one whose run started
    /// doesn't.
    #[test]
    fn a_prompt_pi_never_took_goes_back() {
        let mut outgoing = Outgoing::default();
        outgoing.push(prompt("a", 0));
        outgoing.push(prompt("b", 0));
        outgoing.send_next(2, false);
        outgoing.stopped(2);
        assert_eq!(waiting(&outgoing), ["a", "b"]);
        outgoing.send_next(2, false);
        outgoing.stopped(3);
        assert_eq!(waiting(&outgoing), ["b"]);
        assert!(!outgoing.is_sending());
    }

    /// What waits is taken whole: texts that say something, and every image.
    #[test]
    fn takes_what_waits() {
        let mut outgoing = Outgoing::default();
        assert!(outgoing.take_waiting().is_none());
        outgoing.push(prompt("a", 1));
        outgoing.push(prompt("", 2));
        let (texts, images) = outgoing.take_waiting().unwrap();
        assert_eq!(texts, ["a"]);
        assert_eq!(images.len(), 3);
        assert!(!outgoing.has_waiting());
        outgoing.push(prompt("c", 0));
        outgoing.push(prompt("d", 0));
        assert_eq!(
            outgoing.remove_waiting(0).map(|prompt| prompt.text),
            Some("c".into())
        );
        assert_eq!(waiting(&outgoing), ["d"]);
    }
}
