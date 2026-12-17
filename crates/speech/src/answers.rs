//! The way back to the app. It keeps the promise that every take gets exactly one answer, and lets
//! a cancel be answered while the worker is still stuck in a computation: the graphics chip can
//! only be stopped between two steps, and one step of a large model takes a third of a second.
use crate::engine::{Event, TakeId};
use std::sync::{Mutex, MutexGuard};

pub(crate) struct Answers(Mutex<State>);

struct State {
    /// The take that still waits for its answer.
    open: Option<TakeId>,
    events: Box<dyn Fn(Event) + Send>,
}

impl Answers {
    pub fn new(events: impl Fn(Event) + Send + 'static) -> Self {
        Answers(Mutex::new(State { open: None, events: Box::new(events) }))
    }

    /// A panic in the app's own code must not silence the engine for good.
    fn state(&self) -> MutexGuard<'_, State> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// News about the model.
    pub fn send(&self, event: Event) {
        (self.state().events)(event);
    }

    pub fn open(&self, take: TakeId) {
        self.state().open = Some(take);
    }

    pub fn is_open(&self, take: TakeId) -> bool {
        self.state().open == Some(take)
    }

    /// News about a take. Nothing is sent once it has its answer.
    pub fn send_for(&self, take: TakeId, event: Event) {
        let state = self.state();
        if state.open == Some(take) {
            (state.events)(event);
        }
    }

    /// Answers the open take, if there is one.
    pub fn close(&self, answer: impl FnOnce(TakeId) -> Event) {
        self.close_if(|| true, answer);
    }

    /// The same, with a question asked while nobody can open or close a take.
    pub fn close_if(&self, question: impl FnOnce() -> bool, answer: impl FnOnce(TakeId) -> Event) {
        let mut state = self.state();
        if state.open.is_some() && question() {
            let take = state.open.take();
            take.map(answer).into_iter().for_each(&state.events);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc::channel;

    #[test]
    fn one_answer_for_each_take_and_silence_after_it() {
        let (tx, rx) = channel();
        let a = Answers::new(move |e| tx.send(e).unwrap());
        a.close(Event::Cancelled);
        a.open(1);
        a.send_for(1, Event::Started(1));
        a.close_if(|| false, Event::Cancelled);
        a.close(Event::Cancelled);
        a.close(Event::Cancelled);
        a.send_for(1, Event::Started(1));
        a.open(2);
        a.send_for(1, Event::Started(1));
        assert_eq!(rx.try_iter().collect::<Vec<_>>(), [Event::Started(1), Event::Cancelled(1)]);
    }
}
