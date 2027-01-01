//! A Finder event selects existing packages. Both GUI modes use the start
//! page's verified Manager request, independent of any current editor session.
use super::{
    handoff::{Action, Choice, Handoff},
    open,
};
use crate::{Studio, tr, widgets::UiPath};
use egui::{Context, ViewportCommand, ViewportId};
use std::{
    collections::VecDeque,
    path::{Component, Path, PathBuf},
    sync::{LazyLock, Mutex, mpsc::Receiver},
};

unsafe extern "C" {
    fn velto_install_finder(receive: extern "C" fn(*const u8, usize) -> bool);
}

pub(crate) fn install() {
    // SAFETY: called once on the main thread before eframe starts. The
    // callback is a function pointer valid for the process lifetime.
    unsafe { velto_install_finder(receive) };
}

#[derive(Default)]
struct Inbox {
    context: Option<Context>,
    queue: VecDeque<PathBuf>,
    active: Option<PathBuf>,
    failed: Option<(Choice, String)>,
}

static INBOX: LazyLock<Mutex<Inbox>> = LazyLock::new(Default::default);

extern "C" fn receive(bytes: *const u8, length: usize) -> bool {
    let path = if bytes.is_null() {
        None // Reopen the application without replaying a document selection.
    } else {
        // SAFETY: finder.m keeps the NSData alive through this synchronous call.
        let bytes = unsafe { std::slice::from_raw_parts(bytes, length) };
        let Ok(path) = std::str::from_utf8(bytes) else {
            return false;
        };
        Some(path)
    };
    let context = {
        let Ok(mut inbox) = INBOX.lock() else {
            return false;
        };
        if !inbox.accept(path) {
            return false;
        }
        inbox.context.clone()
    };
    // The first frame drains events received before the window existed.
    if let Some(ctx) = context {
        restore(&ctx);
    }
    true
}

fn restore(ctx: &Context) {
    ctx.send_viewport_cmd_to(ViewportId::ROOT, ViewportCommand::Minimized(false));
    ctx.send_viewport_cmd_to(ViewportId::ROOT, ViewportCommand::Focus);
    ctx.request_repaint_of(ViewportId::ROOT);
}

impl Inbox {
    fn accept(&mut self, path: Option<&str>) -> bool {
        let Some(path) = path else { return true };
        if !velto_protocol::manager::is_package_path(path)
            || path.trim() != path
            || path.chars().any(char::is_control)
            || Path::new(path)
                .components()
                .any(|c| c == Component::ParentDir)
        {
            return false;
        }
        let path = Path::new(path);
        if self.active.as_deref() == Some(path) || self.queue.iter().any(|p| p == path) {
            return true;
        }
        if self.queue.len() >= 256 {
            return false;
        }
        self.queue.push_back(path.to_owned());
        true
    }

    // Serialize Finder and picker requests. Keep the first failure available
    // for explicit retry even when a later item in the selection succeeds.
    fn advance(
        &mut self,
        handoff: &mut Handoff,
        submit: impl FnOnce(Choice) -> Result<Receiver<Result<(), String>>, String>,
    ) -> bool {
        let pending = matches!(handoff, Handoff::Pending(..));
        let confirmed = handoff.poll();
        if matches!(handoff, Handoff::Pending(..)) {
            return false;
        }
        self.active = self.queue.pop_front();
        if let Some(path) = &self.active {
            if let Handoff::Failed(choice, error) = std::mem::take(handoff)
                && pending
            {
                self.failed.get_or_insert((choice, error));
            }
            handoff.choose(Action::Existing(path.clone()), |_| unreachable!(), submit);
            return false;
        }
        if let Some((choice, error)) = self.failed.take() {
            *handoff = Handoff::Failed(choice, error);
            return false;
        }
        confirmed
    }
}

pub(super) fn poll(handoff: &mut Handoff, ctx: &Context) -> bool {
    let mut inbox = INBOX.lock().expect("Finder inbox");
    inbox.context.get_or_insert_with(|| ctx.clone());
    let confirmed = inbox.advance(handoff, |choice| open::submit(choice, ctx.clone()));
    // A synchronous worker-start error has no future wakeup of its own.
    if matches!(handoff, Handoff::Failed(..)) && !inbox.queue.is_empty() {
        ctx.request_repaint();
    }
    confirmed
}

#[derive(Default)]
pub(crate) struct Editor(Handoff);

impl Editor {
    pub(crate) fn poll(&mut self, ctx: &Context, studio: &mut Studio) {
        if poll(&mut self.0, ctx) {
            self.0 = Handoff::Idle;
        }
        match &self.0 {
            Handoff::Failed(choice, error) => {
                let zh = studio.settings.zh;
                studio.fail(format!(
                    "{}  {}  {}",
                    tr(zh, "Could not open the project."),
                    UiPath::new(&choice.path.to_string_lossy()),
                    tr(zh, error)
                ));
                self.0 = Handoff::Idle;
            }
            Handoff::Pending(..) => {
                ctx.request_repaint_after(std::time::Duration::from_millis(250))
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::sync::mpsc;

    const SONG: &str = "/Fixture/Live 100% #1.veltopack";
    const OTHER: &str = "/Fixture/Other.VELTOPACK";

    #[test]
    fn finder_rejects_non_packages_and_reopen_only_restores_the_root() {
        let mut inbox = Inbox::default();
        for bad in [
            "song.veltopack",
            "--port",
            "https://example.invalid/song.veltopack",
            "/Fixture/package.veltopack/",
            "/Fixture/project.velto",
            "/Fixture/../file.veltopack",
            "/Fixture/file.veltopack ",
            "/Fixture/one\ntwo.veltopack",
            "/Fixture/one\0two.veltopack",
        ] {
            assert!(!inbox.accept(Some(bad)), "{bad:?}");
        }
        assert!(inbox.accept(None));
        assert!(!inbox.advance(&mut Handoff::Idle, |_| panic!("unexpected Manager request")));
        let context = Context::default();
        let mut output = context.run_ui(Default::default(), |ui| restore(ui.ctx()));
        output.textures_delta.clear();
        let commands = &output.viewport_output[&ViewportId::ROOT].commands;
        assert!(commands.contains(&ViewportCommand::Minimized(false)));
        assert!(commands.contains(&ViewportCommand::Focus));
        assert!(!commands.contains(&ViewportCommand::Close));
    }

    #[test]
    fn finder_serializes_cold_and_running_opens_without_inheriting_grants() {
        let mut inbox = Inbox::default();
        let mut handoff = Handoff::default();
        assert!(inbox.accept(Some(SONG)));
        assert!(inbox.accept(Some(SONG)));
        for (path, reused) in [(SONG, false), (OTHER, true)] {
            let (tx, rx) = mpsc::channel();
            assert!(!inbox.advance(&mut handoff, |choice| {
                let selected = open::open(
                    choice,
                    |request| {
                        assert_eq!(
                            request,
                            json!({
                                "op":"open_session", "project":path, "desktop":true
                            })
                        );
                        Ok(json!({
                            "project":path, "desktop":true, "pid":41, "desktop_pid":42,
                            "reused":reused, "session_id":"s_example", "port":50123,
                            "build":velto_protocol::build_info()
                        }))
                    },
                    |a, b| a == b,
                )?;
                assert_eq!(selected, path);
                Ok(rx)
            }));
            assert!(inbox.accept(Some(path)));
            assert!(inbox.accept(None));
            assert!(inbox.accept(Some(OTHER)));
            assert!(!inbox.advance(&mut handoff, |_| panic!("overlapping request")));
            tx.send(Ok(())).unwrap();
        }
        assert!(inbox.advance(&mut handoff, |_| panic!("duplicate request")));
        assert!(inbox.accept(None));
        assert!(!inbox.advance(&mut handoff, |_| panic!("replayed request")));
        assert!(inbox.accept(Some(SONG)));
        assert_eq!(inbox.queue.len(), 1);
    }

    #[test]
    fn finder_keeps_failed_selection_for_retry_without_replaying_a_lost_reply() {
        let mut inbox = Inbox::default();
        let mut handoff = Handoff::default();
        assert!(inbox.accept(Some(SONG)));
        assert!(inbox.accept(Some(OTHER)));
        assert!(!inbox.advance(&mut handoff, |_| Ok(mpsc::channel().1)));
        assert!(!inbox.advance(&mut handoff, |choice| {
            assert_eq!(choice.path, Path::new(OTHER));
            let (tx, rx) = mpsc::channel();
            tx.send(Ok(())).unwrap();
            Ok(rx)
        }));
        for _ in 0..2 {
            assert!(!inbox.advance(&mut handoff, |_| panic!("automatic retry")));
            assert!(matches!(&handoff, Handoff::Failed(c, _) if c.path == Path::new(SONG)));
        }
        handoff.choose(
            Action::Retry,
            |_| panic!(),
            |choice| {
                assert_eq!(choice.path, Path::new(SONG));
                assert!(!choice.create);
                Err("not confirmed".into())
            },
        );
        assert!(matches!(&handoff, Handoff::Failed(_, reason) if reason == "not confirmed"));
        assert!(inbox.accept(Some(SONG)));
        assert!(!inbox.advance(&mut handoff, |_| {
            let (tx, rx) = mpsc::channel();
            tx.send(Ok(())).unwrap();
            Ok(rx)
        }));
        assert!(inbox.advance(&mut handoff, |_| panic!("stale failure")));
    }

    #[test]
    fn finder_requires_the_same_package_and_a_distinct_confirmed_desktop() {
        for reply in [
            json!({"project":SONG,"desktop":true}),
            json!({"project":SONG,"desktop":true,"desktop_pid":0}),
            json!({"project":SONG,"desktop":true,"pid":42,"desktop_pid":42}),
            json!({"project":SONG,"desktop":false,"desktop_pid":42}),
            json!({"project":OTHER,"desktop":true,"desktop_pid":42}),
        ] {
            let choice = Choice {
                path: SONG.into(),
                create: false,
            };
            assert!(open::open(choice, |_| Ok(reply), |a, b| a == b).is_err());
        }
    }
}
