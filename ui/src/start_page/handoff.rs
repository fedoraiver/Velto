//! An explicit choice can submit one request. A lost reply must never replay it.
use std::{
    path::PathBuf,
    sync::mpsc::{Receiver, TryRecvError},
};

#[derive(Debug, PartialEq, Eq)]
pub(super) enum Action {
    New,
    Open,
    Existing(PathBuf),
    Retry,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Choice {
    pub path: PathBuf,
    pub create: bool,
}

type Reply = Receiver<Result<(), String>>;

#[derive(Default)]
pub(super) enum Handoff {
    #[default]
    Idle,
    Pending(Choice, Reply),
    Failed(Choice, String),
    Complete,
}

impl Handoff {
    pub fn ready(&self) -> bool {
        matches!(self, Self::Idle | Self::Failed(..))
    }

    pub fn choose(
        &mut self,
        action: Action,
        pick: impl FnOnce(bool) -> Option<PathBuf>,
        submit: impl FnOnce(Choice) -> Result<Reply, String>,
    ) {
        if !self.ready() {
            return;
        }
        let choice = match action {
            Action::New | Action::Open => {
                let create = action == Action::New;
                let Some(path) = pick(create) else {
                    return;
                };
                Choice { path, create }
            }
            Action::Existing(path) => Choice {
                path,
                create: false,
            },
            Action::Retry => match self {
                Self::Failed(choice, _) => choice.clone(),
                _ => return,
            },
        };
        *self = match submit(choice.clone()) {
            Ok(reply) => Self::Pending(choice, reply),
            Err(error) => Self::Failed(choice, error),
        };
    }

    /// Only the transition to a confirmed desktop closes the start page.
    pub fn poll(&mut self) -> bool {
        let Self::Pending(choice, reply) = self else {
            return false;
        };
        let error = match reply.try_recv() {
            Ok(Ok(())) => {
                *self = Self::Complete;
                return true;
            }
            Ok(Err(error)) => error,
            Err(TryRecvError::Empty) => return false,
            Err(TryRecvError::Disconnected) => "The project request was interrupted.".into(),
        };
        *self = Self::Failed(choice.clone(), error);
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc;

    #[test]
    fn idle_and_cancel_do_not_submit_or_close() {
        let mut state = Handoff::default();
        for action in [Action::New, Action::Open, Action::Retry] {
            state.choose(action, |_| None, |_| panic!("unexpected submission"));
            assert!(matches!(state, Handoff::Idle));
            assert!(!state.poll());
        }
    }

    #[test]
    fn double_click_submits_once_and_success_closes_once() {
        let mut state = Handoff::default();
        let (tx, rx) = mpsc::channel();
        state.choose(
            Action::Open,
            |create| {
                assert!(!create);
                Some("Song.veltopack".into())
            },
            |choice| {
                assert!(!choice.create);
                Ok(rx)
            },
        );
        assert!(!state.poll());
        for done in [false, true] {
            assert!(!state.ready());
            for action in [
                Action::Open,
                Action::New,
                Action::Existing("Other.veltopack".into()),
                Action::Retry,
            ] {
                state.choose(
                    action,
                    |_| panic!("duplicate picker"),
                    |_| panic!("duplicate request"),
                );
            }
            if !done {
                tx.send(Ok(())).unwrap();
                assert!(state.poll());
            }
            assert!(!state.poll());
        }
    }

    #[test]
    fn failed_creation_retries_only_on_request_and_keeps_the_choice() {
        let mut state = Handoff::default();
        let (tx, rx) = mpsc::channel();
        state.choose(
            Action::New,
            |create| {
                assert!(create);
                Some("Demo".into())
            },
            |_| Ok(rx),
        );
        tx.send(Err("timeout".into())).unwrap();
        assert!(!state.poll());
        assert!(state.ready());
        state.choose(Action::Open, |_| None, |_| panic!());
        assert!(matches!(&state, Handoff::Failed(_, e) if e == "timeout"));
        let (tx, rx) = mpsc::channel();
        state.choose(
            Action::Retry,
            |_| panic!(),
            |choice| {
                assert!(choice.create);
                assert_eq!(choice.path, PathBuf::from("Demo"));
                Ok(rx)
            },
        );
        tx.send(Ok(())).unwrap();
        assert!(state.poll());
    }

    #[test]
    fn recent_never_creates_and_lost_workers_allow_another_choice() {
        let mut state = Handoff::default();
        for failed_start in [true, false] {
            state.choose(
                Action::Existing("Mix.veltopack".into()),
                |_| panic!(),
                |choice| {
                    assert!(!choice.create);
                    assert_eq!(choice.path, PathBuf::from("Mix.veltopack"));
                    if failed_start {
                        Err("worker unavailable".into())
                    } else {
                        Ok(mpsc::channel().1)
                    }
                },
            );
            assert!(!state.poll());
            assert!(state.ready());
            assert!(matches!(state, Handoff::Failed(..)));
        }
    }
}
