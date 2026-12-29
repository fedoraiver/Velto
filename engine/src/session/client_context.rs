//! Scoped selections and window views for managed connections.
use super::{Outcome, Project, Session, Status, Value, automation::WindowViews, json};
use crate::model::{Clip, Track};
use std::collections::HashMap;

#[derive(Default)]
struct Selection {
    track: Option<String>,
    clip_uid: Option<String>,
}

impl Selection {
    fn capture(state: &Status, project: Option<&Project>) -> Self {
        let track = state.track.clone();
        let clip_uid = project
            .and_then(|p| p.tracks.iter().find(|t| Some(&t.id) == track.as_ref()))
            .and_then(|t| t.clips.iter().find(|c| Some(&c.id) == state.clip.as_ref()))
            .map(|c| c.uid.clone());
        Self { track, clip_uid }
    }

    fn resolve<'a>(&self, project: Option<&'a Project>) -> (Option<&'a Track>, Option<&'a Clip>) {
        let tracks = project.map_or(&[][..], |p| p.tracks.as_slice());
        let track = tracks.iter().find(|t| Some(&t.id) == self.track.as_ref());
        if let Some((owner, clip)) = self.clip_uid.as_ref().and_then(|uid| {
            tracks
                .iter()
                .find_map(|t| t.clips.iter().find(|c| c.uid == *uid).map(|c| (t, c)))
        }) {
            return (Some(owner), Some(clip));
        }
        (track, None)
    }

    fn restore(&self, state: &mut Status, project: Option<&Project>) {
        let (track, clip) = self.resolve(project);
        state.track = track.map(|t| t.id.clone());
        state.clip = clip.map(|c| c.id.clone());
    }
}

#[derive(Default)]
struct ClientContext {
    selection: Selection,
    windows: WindowViews,
    following: bool,
}

struct ActiveContext {
    connection: u64,
    desktop_windows: WindowViews,
    initial_track: Option<String>,
    initial_clip: Option<String>,
}

#[derive(Default)]
pub(super) struct Contexts {
    clients: HashMap<u64, ClientContext>,
    active: Option<ActiveContext>,
}

impl Contexts {
    pub(super) fn reconcile(&mut self, project: &Project) {
        for client in self.clients.values_mut() {
            let (track, clip) = client.selection.resolve(Some(project));
            client.selection.track = track.map(|t| t.id.clone());
            client.selection.clip_uid = clip.map(|c| c.uid.clone());
        }
    }

    pub(super) fn connection(&self) -> Option<u64> {
        self.active.as_ref().map(|context| context.connection)
    }

    pub(super) fn followed_windows(&self) -> Option<&WindowViews> {
        let active = self.active.as_ref()?;
        self.clients[&active.connection]
            .following
            .then_some(&active.desktop_windows)
    }
}

pub(super) struct DesktopContext {
    selection: Selection,
    revision: u64,
}

impl Session {
    pub(super) fn enter_client_context(&mut self, connection: u64) -> DesktopContext {
        debug_assert!(self.contexts.active.is_none());
        let project = self.doc.project.as_ref();
        let selection = Selection::capture(&self.state, project);
        let client = self.contexts.clients.entry(connection).or_default();
        if !client.following {
            client.selection.restore(&mut self.state, project);
        }
        let desktop_windows = self
            .automation
            .replace_windows(std::mem::take(&mut client.windows), true);
        self.contexts.active = Some(ActiveContext {
            connection,
            desktop_windows,
            initial_track: self.state.track.clone(),
            initial_clip: self.state.clip.clone(),
        });
        DesktopContext {
            selection,
            revision: self.doc.revision,
        }
    }

    pub(super) fn leave_client_context(&mut self, connection: u64, desktop: DesktopContext) {
        let active = self.contexts.active.take().expect("Entered client context");
        debug_assert_eq!(active.connection, connection);
        let client = self.contexts.clients.get_mut(&connection).unwrap();
        client.windows = self
            .automation
            .replace_windows(active.desktop_windows, false);
        let project = self.doc.project.as_ref();
        if !client.following {
            if self.state.track != active.initial_track || self.state.clip != active.initial_clip {
                client.windows.clear_selection();
            }
            client.selection = Selection::capture(&self.state, project);
        }
        desktop.selection.restore(&mut self.state, project);
        // Reconcile a deleted desktop track the same way as Session::install.
        if self.doc.revision != desktop.revision
            && self.state.track.is_none()
            && let Some(first) = project.and_then(|p| p.tracks.first())
        {
            self.state.track = Some(first.id.clone());
            self.state.clip = first.clips.first().map(|c| c.id.clone());
        }
    }

    pub(super) fn forget_client_context(&mut self, connection: u64) {
        self.contexts.clients.remove(&connection);
    }

    pub(super) fn follow_selection(&mut self, connection: u64, follow: bool) -> Outcome<Value> {
        debug_assert!(self.contexts.active.is_none());
        self.contexts
            .clients
            .entry(connection)
            .or_default()
            .following = follow;
        Ok(json!({"follow":follow}))
    }

    pub(super) fn stop_following_on_select(&mut self) {
        if let Some(connection) = self.contexts.connection() {
            self.contexts
                .clients
                .get_mut(&connection)
                .unwrap()
                .following = false;
            self.automation.clear_view_selection();
        }
    }

    pub(super) fn with_deferred_client_context<T>(
        &mut self,
        connection: Option<u64>,
        work: impl FnOnce(&mut Self) -> T,
    ) -> T {
        let Some(connection) = connection else {
            return work(self);
        };
        if self.contexts.connection() == Some(connection) {
            return work(self);
        }
        let connected = self.contexts.clients.contains_key(&connection);
        let desktop = self.enter_client_context(connection);
        let result = work(self);
        self.leave_client_context(connection, desktop);
        if !connected {
            self.forget_client_context(connection);
        }
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SOURCE: &str = r#"velto 1
title "Client context"
tempo 120
meter 4/4
bars 2
track keys "Keys"
  clip Ripple 1:1 motif
end
track pad "Pad"
  clip Mist 1:1 motif
end
pattern motif 1
  note 1:1 62 0.5 90 id first
end
finish"#;

    fn fixture() -> (tempfile::TempDir, Session) {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("project.velto");
        std::fs::write(&path, SOURCE).unwrap();
        let session = Session::open(path, dir.path().join("settings.json"));
        (dir, session)
    }

    fn call(session: &mut Session, connection: Option<u64>, request: Value) -> Outcome<Value> {
        let command = serde_json::from_value(request).unwrap();
        if let Some(connection) = connection {
            let desktop = session.enter_client_context(connection);
            let result = session.run_command(command, "client");
            session.leave_client_context(connection, desktop);
            result
        } else {
            session.run_command(command, "gui")
        }
    }

    fn get(session: &mut Session, connection: Option<u64>) -> Value {
        call(session, connection, json!({"op":"get"})).unwrap()
    }

    fn context(session: &mut Session, connection: Option<u64>) -> Value {
        call(
            session,
            connection,
            json!({"op":"get_context","fields":["selection","ui"]}),
        )
        .unwrap()
    }

    fn sync_view(session: &mut Session, connection: Option<u64>, track: &str, panel: &str) {
        let revision = session.doc.revision;
        let note = &session
            .project()
            .unwrap()
            .tracks
            .iter()
            .find(|t| t.id == track)
            .unwrap()
            .clips[0]
            .notes[0]
            .id;
        let request = json!({
            "op":"sync", "since":revision,
            "view":{"window":"main","panel":panel,"windowFocus":true,
                "revision":revision,"track":track,"note_ids":[note]}
        });
        assert!(call(session, connection, request).unwrap()["document"].is_null());
    }

    #[test]
    fn managed_connections_keep_private_selection_focus_and_events() {
        let (_dir, mut session) = fixture();
        let revision = session.doc.revision;
        sync_view(&mut session, None, "keys", "arrangement");
        let cursor = session.automation.cursor;
        assert!(get(&mut session, Some(1))["status"]["track"].is_null());
        assert!(context(&mut session, Some(1))["ui"].is_null());
        let clip_uid = session.project().unwrap().tracks[1].clips[0].uid.clone();
        let selected = call(
            &mut session,
            Some(1),
            json!({"op":"select","track":"pad","clip":clip_uid}),
        )
        .unwrap();
        assert_eq!(selected["status"]["clip"], "Mist");
        sync_view(&mut session, Some(1), "pad", "piano");
        sync_view(&mut session, Some(2), "keys", "mixer");
        let first = context(&mut session, Some(1));
        let second = context(&mut session, Some(2));
        assert_eq!(first["ui"]["panel"], "piano");
        assert_eq!(first["selection"]["track"], "pad");
        assert_eq!(first["selection"]["notes"][0]["track"], "pad");
        assert_eq!(second["ui"]["panel"], "mixer");
        assert_eq!(second["selection"]["track"], "keys");
        assert_eq!(context(&mut session, None)["ui"]["panel"], "arrangement");
        assert_eq!(get(&mut session, None)["status"]["track"], "keys");
        assert_eq!(get(&mut session, Some(1))["status"]["track"], "pad");
        let sync = call(&mut session, Some(1), json!({"op":"sync","since":revision})).unwrap();
        assert_eq!(sync["status"]["track"], "pad");
        assert!(sync["document"].is_null());
        assert_eq!(session.automation.cursor, cursor);
        assert_eq!(session.doc.revision, revision);
    }

    #[test]
    fn follow_reads_live_desktop_context_and_valid_select_opts_out() {
        let (_dir, mut session) = fixture();
        sync_view(&mut session, None, "keys", "arrangement");
        sync_view(&mut session, Some(1), "pad", "private");
        assert_eq!(session.follow_selection(1, true).unwrap()["follow"], true);
        assert_eq!(context(&mut session, Some(1))["ui"]["panel"], "arrangement");
        sync_view(&mut session, None, "pad", "piano");
        assert_eq!(
            context(&mut session, Some(1))["selection"]["notes"][0]["track"],
            "pad"
        );
        let explicit = call(
            &mut session,
            Some(1),
            json!({"op":"get_context","fields":["selection"],"selection":{"track":"keys"}}),
        )
        .unwrap();
        assert_eq!(explicit["selection"]["track"], "keys");
        assert!(
            call(
                &mut session,
                Some(1),
                json!({"op":"execute_action","id":"velto.toggle_mixer","window":"main"}),
            )
            .is_err()
        );
        assert!(
            call(
                &mut session,
                Some(1),
                json!({"op":"select","track":"missing"})
            )
            .is_err()
        );
        assert_eq!(context(&mut session, Some(1))["ui"]["panel"], "piano");
        assert_eq!(session.follow_selection(1, false).unwrap()["follow"], false);
        assert_eq!(context(&mut session, Some(1))["ui"]["panel"], "private");
        session.follow_selection(1, true).unwrap();
        call(&mut session, Some(1), json!({"op":"select","track":"keys"})).unwrap();
        let after = context(&mut session, Some(1));
        assert_eq!(after["ui"]["panel"], "private");
        assert_eq!(after["selection"]["track"], "keys");
        assert_eq!(context(&mut session, None)["selection"]["track"], "pad");
    }

    #[test]
    fn deleted_selection_stays_invalid_after_object_id_is_reused() {
        let (_dir, mut session) = fixture();
        call(
            &mut session,
            Some(1),
            json!({"op":"select","track":"pad","clip":"Mist"}),
        )
        .unwrap();
        let original = session.project().unwrap().clone();
        let mut removed = original.clone();
        removed.tracks[1].clips.clear();
        session.install(removed.clone());
        session.install(original.clone());
        let selected = get(&mut session, Some(1));
        assert_eq!(selected["status"]["track"], "pad");
        assert!(selected["status"]["clip"].is_null());
        removed.tracks.pop();
        session.install(removed);
        session.install(original);
        assert!(get(&mut session, Some(1))["status"]["track"].is_null());
        assert_eq!(get(&mut session, None)["status"]["clip"], "Ripple");
    }

    #[test]
    fn implicit_edits_use_the_connection_selection() {
        let (_dir, mut session) = fixture();
        call(
            &mut session,
            Some(1),
            json!({"op":"select","track":"pad","clip":"Mist"}),
        )
        .unwrap();
        call(
            &mut session,
            Some(1),
            json!({"op":"execute_action","id":"velto.toggle_mute"}),
        )
        .unwrap();
        let project = session.project().unwrap();
        assert!(!project.tracks[0].mute);
        assert!(project.tracks[1].mute);
        assert_eq!(get(&mut session, None)["status"]["track"], "keys");
    }

    #[test]
    fn disconnected_context_and_deferred_selection_do_not_affect_other_clients() {
        let (_dir, mut session) = fixture();
        sync_view(&mut session, Some(1), "pad", "private");
        session.follow_selection(1, true).unwrap();
        session.forget_client_context(1);
        let cursor = session.automation.cursor;
        session.with_deferred_client_context(Some(1), |session| {
            session
                .run_command(
                    serde_json::from_value(json!({"op":"select","track":"pad"})).unwrap(),
                    "client",
                )
                .unwrap();
        });
        assert!(!session.contexts.clients.contains_key(&1));
        assert!(context(&mut session, Some(1))["ui"].is_null());
        assert!(get(&mut session, Some(1))["status"]["track"].is_null());
        assert_eq!(get(&mut session, None)["status"]["track"], "keys");
        assert_eq!(session.automation.cursor, cursor);
    }
}
