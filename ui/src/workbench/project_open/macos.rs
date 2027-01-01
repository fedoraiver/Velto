//! Only a private root desktop can accept activation. Wait for a fresh,
//! focused frame with the saved project's ID before confirming Save As.
use super::Studio;
use egui::{Context, ViewportCommand, ViewportId};
use std::{
    io,
    sync::{Arc, Mutex, Weak},
    thread,
    time::{Duration, Instant},
};
use velto_local::manager::{Channel, Service, engine_parent};
use velto_protocol::manager::macos::{Focus, focus};

pub(super) fn activate(pid: u32, id: &str) -> bool {
    focus(pid, Some(id)).unwrap_or(false)
}

#[derive(Default)]
struct Root {
    frame: u64,
    project: Option<String>,
    focused: bool,
    closing: bool,
}

#[derive(Debug, Eq, PartialEq)]
enum Step {
    Wait,
    Restore,
    Confirm,
    Reject,
}

impl Root {
    fn step(&self, expected: Option<&str>, requested: Option<u64>) -> Step {
        if self.closing {
            return Step::Reject;
        }
        if let Some(id) = expected {
            match self.project.as_deref() {
                None if requested.is_none() => return Step::Wait,
                Some(actual) if actual == id => (),
                _ => return Step::Reject,
            }
        }
        match requested {
            None => Step::Restore,
            Some(frame) if frame != self.frame && self.focused => Step::Confirm,
            Some(_) => Step::Wait,
        }
    }
}

pub(super) struct Published(Arc<Mutex<Root>>);

impl Studio {
    pub(crate) fn publish_project_window(&mut self, ctx: &Context) {
        self.collection.open.private_desktop = true;
        let id = self.ready_project_id();
        let (focused, closing) = ctx.input(|i| (i.focused, i.viewport().close_requested()));
        if let Some(window) = &self.collection.open.window {
            if let Ok(mut root) = window.0.lock() {
                root.frame = root.frame.wrapping_add(1);
                root.focused = focused;
                root.closing = closing;
                if root.project.as_deref() != id {
                    root.project = id.map(str::to_owned);
                }
            }
            return;
        }

        let state = Arc::new(Mutex::new(Root {
            frame: 1,
            project: id.map(str::to_owned),
            focused,
            closing,
        }));
        let root = Arc::downgrade(&state);
        let ctx = ctx.clone();
        let _ = thread::Builder::new()
            .name("project-activation".into())
            .spawn(move || {
                // A temporary inability to bind must not strand a live desktop.
                while root.strong_count() != 0 && listen(&ctx, &root).is_err() {
                    thread::sleep(Duration::from_secs(1));
                }
            });
        self.collection.open.window = Some(Published(state));
    }
}

fn listen(ctx: &Context, root: &Weak<Mutex<Root>>) -> io::Result<()> {
    engine_parent()?;
    let listener = Service::Desktop(std::process::id()).listen()?;
    while root.strong_count() != 0 {
        match listener.accept() {
            Ok(Some(channel)) => {
                let _ = respond(ctx, root, channel);
            }
            _ => thread::sleep(Duration::from_millis(50)),
        }
    }
    Ok(())
}

fn respond(ctx: &Context, root: &Weak<Mutex<Root>>, mut channel: Channel) -> io::Result<()> {
    let timeout = Duration::from_secs(1);
    let command = Focus::decode(&channel.receive(timeout)?).ok_or(io::ErrorKind::InvalidData)?;
    let deadline = Instant::now() + Duration::from_secs(10);
    let mut requested = None;
    while Instant::now() < deadline {
        let Some(state) = root.upgrade() else { break };
        let (frame, step) = {
            let state = state.lock().map_err(|_| io::ErrorKind::BrokenPipe)?;
            (
                state.frame,
                state.step(command.expected.as_deref(), requested),
            )
        };
        drop(state);
        match step {
            Step::Reject => break,
            Step::Wait => ctx.request_repaint_of(ViewportId::ROOT),
            Step::Confirm => return channel.send(b"ok", timeout),
            Step::Restore => {
                ctx.send_viewport_cmd_to(ViewportId::ROOT, ViewportCommand::Minimized(false));
                ctx.send_viewport_cmd_to(ViewportId::ROOT, ViewportCommand::Focus);
                // Normal Show is best effort. Save As needs actual foreground confirmation.
                if command.expected.is_none() {
                    return channel.send(b"ok", timeout);
                }
                requested = Some(frame);
            }
        }
        thread::sleep(Duration::from_millis(30));
    }
    channel.send(b"unconfirmed", timeout)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn macos_handoff_needs_a_new_focused_frame_for_the_same_ready_project() {
        let mut root = Root::default();
        let expected = Some("saved");
        assert_eq!(root.step(None, None), Step::Restore);
        assert_eq!(root.step(expected, None), Step::Wait);
        root.project = Some("original".into());
        assert_eq!(root.step(expected, None), Step::Reject);
        root.project = Some("saved".into());
        assert_eq!(root.step(expected, None), Step::Restore);
        root.focused = true;
        assert_eq!(root.step(expected, Some(0)), Step::Wait);
        root.frame += 1;
        root.focused = false;
        assert_eq!(root.step(expected, Some(0)), Step::Wait);
        root.focused = true;
        assert_eq!(root.step(expected, Some(0)), Step::Confirm);
        root.project = None;
        assert_eq!(root.step(expected, Some(0)), Step::Reject);
        root.closing = true;
        assert_eq!(root.step(None, None), Step::Reject);
    }
}
