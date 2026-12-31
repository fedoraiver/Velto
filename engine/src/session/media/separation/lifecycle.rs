//! Only the session thread can launch the application. Cancelling preparation
//! drops the receiver, so a late worker cannot open a window or publish files.
use super::{Job, exchange::Folder};
use crate::audio::media::separation::{Input, Original, ResultAudio, Review};
use std::{
    fs::File,
    process::Child,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc::{Receiver, TryRecvError, channel},
    },
    thread,
};
use velto_protocol::separation::{Phase, Status};

pub(super) struct Task<T> {
    receiver: Receiver<Result<T, String>>,
    cancelled: Arc<AtomicBool>,
}

impl<T: Send + 'static> Task<T> {
    fn start(
        work: impl FnOnce(&AtomicBool) -> Result<T, String> + Send + 'static,
    ) -> Result<Self, String> {
        let cancelled = Arc::<AtomicBool>::default();
        let flag = cancelled.clone();
        let (sender, receiver) = channel();
        thread::Builder::new()
            .name("uvr6-handoff".into())
            .spawn(move || {
                let _ = sender.send(work(&flag));
            })
            .map_err(|e| e.to_string())?;
        Ok(Self {
            receiver,
            cancelled,
        })
    }

    fn poll(&self) -> Option<Result<T, String>> {
        match self.receiver.try_recv() {
            Ok(value) => Some(value),
            Err(TryRecvError::Empty) => None,
            Err(TryRecvError::Disconnected) => Some(Err("UVR6 handoff interrupted.".into())),
        }
    }
}

impl<T> Drop for Task<T> {
    fn drop(&mut self) {
        self.cancelled.store(true, Ordering::Release);
    }
}

pub(super) enum State {
    Preparing {
        executable: String,
        approved: File,
        task: Task<(Folder, Original)>,
    },
    Waiting(Arc<Original>),
    Checking(Arc<Original>, Task<Vec<ResultAudio>>),
    Ready(Arc<Review>),
    Failed,
}

impl State {
    pub(super) fn prepare(
        executable: String,
        approved: File,
        input: Input,
    ) -> Result<Self, String> {
        Ok(Self::Preparing {
            executable,
            approved,
            task: Task::start(move |flag| Folder::prepare(input, flag))?,
        })
    }
}

pub(super) struct Window {
    folder: Arc<Folder>,
    child: Option<Child>,
}

impl Drop for Window {
    fn drop(&mut self) {
        // Reap only the child we started. Never send a process-wide stop or
        // block the control thread waiting for the user to close the GUI.
        if let Some(mut child) = self.child.take() {
            self.folder.retire_audio();
            let folder = self.folder.clone();
            let _ = thread::Builder::new()
                .name("uvr6-reap".into())
                .spawn(move || {
                    let _ = child.wait();
                    drop(folder);
                });
        }
    }
}

impl Drop for Job {
    fn drop(&mut self) {
        self.cursor.pause();
    }
}

impl Job {
    pub(super) fn collect(&mut self) -> Result<(), String> {
        let (State::Waiting(original), Some(window)) = (&self.state, &self.window) else {
            return Err("Wait for UVR6 before collecting results.".into());
        };
        let folder = window.folder.clone();
        let seconds = original.seconds();
        let task = Task::start(move |flag| folder.collect(seconds, flag))?;
        self.error = None;
        self.state = State::Checking(original.clone(), task);
        Ok(())
    }

    pub(super) fn advance(
        &mut self,
        configured: Option<&str>,
        verify: impl FnOnce() -> Result<(), String>,
    ) -> Result<(), String> {
        if let Some(window) = &mut self.window
            && let Some(child) = &mut window.child
            && let Some(status) = child.try_wait().map_err(|e| e.to_string())?
        {
            window.child = None;
            if !status.success() && matches!(self.state, State::Waiting(_)) {
                self.error = Some("UVR6 exited unexpectedly. Check results or cancel.".into());
            }
        }
        match &self.state {
            State::Preparing {
                executable,
                approved,
                task,
            } => {
                let Some(result) = task.poll() else {
                    return Ok(());
                };
                let (folder, original) = result?;
                if configured != Some(executable.as_str()) {
                    return Err("UVR6 location changed. Authorize the copy again.".into());
                }
                verify()?;
                let child = folder.launch(executable, approved)?;
                self.window = Some(Window {
                    child: Some(child),
                    folder: Arc::new(folder),
                });
                self.duration = original.seconds();
                self.state = State::Waiting(Arc::new(original));
            }
            State::Checking(original, task) => {
                let Some(result) = task.poll() else {
                    return Ok(());
                };
                match result {
                    Ok(results) => {
                        self.state = State::Ready(Arc::new(Review {
                            original: original.clone(),
                            results,
                        }));
                        // Review owns an immutable snapshot, including the
                        // original for comparison. No later step reads the folder.
                        self.window = None;
                    }
                    Err(message) => {
                        self.error = Some(message);
                        self.state = State::Waiting(original.clone());
                    }
                }
            }
            _ => {}
        }
        Ok(())
    }

    pub(super) fn status(&self) -> Status {
        let window = self.window.as_ref();
        Status {
            job: self.id.clone(),
            phase: match self.state {
                State::Preparing { .. } => Phase::Preparing,
                State::Waiting(_) => Phase::Waiting,
                State::Checking(..) => Phase::Checking,
                State::Ready(_) => Phase::Ready,
                State::Failed => Phase::Failed,
            },
            results_dir: window.and_then(|w| w.folder.results().to_str().map(str::to_owned)),
            exited: window.is_some_and(|w| w.child.is_none()),
            stems: match &self.state {
                State::Ready(review) => review.stems(),
                _ => Vec::new(),
            },
            seconds: self.cursor.seconds(),
            duration_seconds: self.duration,
            playing: self.cursor.playing(),
            can_mute: self.can_mute,
            error: self.error.clone(),
        }
    }
}
