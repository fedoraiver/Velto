//! Scoped selections and window views for managed connections.
use super::{Outcome, Project, Session, Status, Value, automation::WindowViews, invalid, json};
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

    fn select_first(state: &mut Status, project: Option<&Project>) {
        let first = project.and_then(|p| p.tracks.first());
        state.track = first.map(|t| t.id.clone());
        state.clip = first.and_then(|t| t.clips.first()).map(|c| c.id.clone());
    }
}

#[derive(Default)]
struct ClientContext {
    selection: Selection,
    // Project, track and version identify a remembered placement UID.
    versions: HashMap<(String, String, String), String>,
    windows: WindowViews,
    following: Option<u64>,
}

struct ActiveContext {
    connection: u64,
    // None keeps the verified desktop's own windows in the runtime.
    desktop_windows: Option<WindowViews>,
    followed: Option<WindowSource>,
    initial_track: Option<String>,
    initial_clip: Option<String>,
}

enum WindowSource {
    SharedSelection,
    Desktop,
    Client(u64),
}

pub(super) enum FollowedWindows<'a> {
    Desktop(&'a WindowViews),
    Client(&'a WindowViews),
}

impl<'a> FollowedWindows<'a> {
    pub(super) fn view(self, window: Option<&str>, expire: bool) -> Option<&'a Value> {
        // Headless clients publish on change and have no desktop heartbeat.
        match self {
            Self::Desktop(views) => views.view(window, expire),
            Self::Client(views) => views.view(window, false),
        }
    }
}

#[derive(Default)]
pub(super) struct Contexts {
    clients: HashMap<u64, ClientContext>,
    active: Option<ActiveContext>,
}

impl Contexts {
    pub(super) fn connection(&self) -> Option<u64> {
        self.active.as_ref().map(|context| context.connection)
    }

    // Only follow_client can add an edge, and it checks the whole path first.
    fn chain(&self, start: u64) -> impl Iterator<Item = u64> + '_ {
        std::iter::successors(Some(start), |id| self.clients.get(id)?.following)
    }

    pub(super) fn followed_windows(&self) -> Option<FollowedWindows<'_>> {
        let active = self.active.as_ref()?;
        match active.followed.as_ref()? {
            WindowSource::SharedSelection => None,
            WindowSource::Desktop => {
                Some(FollowedWindows::Desktop(active.desktop_windows.as_ref()?))
            }
            WindowSource::Client(target) => {
                Some(FollowedWindows::Client(&self.clients.get(target)?.windows))
            }
        }
    }
}

pub(super) struct DesktopContext {
    selection: Selection,
    revision: u64,
}

impl Session {
    pub(super) fn reconcile_client_contexts(&mut self, project: &Project) {
        if self.managed.is_some()
            && self
                .doc
                .project
                .as_ref()
                .is_none_or(|old| old.id != project.id)
        {
            self.contexts.clients.clear();
            // Keep the caller scoped until dispatch returns, but never restore
            // windows or a selection captured in the previous project.
            if let Some(active) = &mut self.contexts.active {
                active.followed = None;
                active.desktop_windows = None;
            }
            self.automation
                .replace_windows(WindowViews::default(), false);
            Selection::select_first(&mut self.state, Some(project));
            return;
        }
        for client in self.contexts.clients.values_mut() {
            let (track, clip) = client.selection.resolve(Some(project));
            client.selection.track = track.map(|t| t.id.clone());
            client.selection.clip_uid = clip.map(|c| c.uid.clone());
        }
    }

    pub(super) fn capture_desktop_selection(&mut self) {
        if let Some(desktop) = self.desktop_connection {
            self.contexts.clients.entry(desktop).or_default().selection =
                Selection::capture(&self.state, self.doc.project.as_ref());
        }
    }

    pub(super) fn enter_client_context(&mut self, connection: u64) -> DesktopContext {
        debug_assert!(self.contexts.active.is_none());
        let project = self.doc.project.as_ref();
        let selection = Selection::capture(&self.state, project);
        let source = self.contexts.chain(connection).last().unwrap_or(connection);
        let desktop = self.desktop_connection;
        // A follow edge grants a view of published selection IDs only. A
        // cross-actor chain must never forward arbitrary sync.view JSON.
        let shared_only = self.private_view()
            && self
                .contexts
                .chain(connection)
                .any(|id| self.participant_actor(id) != Some(self.actor_id.as_str()));
        if shared_only {
            let (track, clip) = self
                .contexts
                .clients
                .get(&source)
                .map_or((None, None), |client| {
                    client
                        .selection
                        .resolve(self.shared_document().project.as_ref())
                });
            let public = Selection {
                track: track.map(|t| t.id.clone()),
                clip_uid: clip.map(|c| c.uid.clone()),
            };
            public.restore(&mut self.state, project);
        } else if Some(source) != desktop {
            self.contexts
                .clients
                .entry(source)
                .or_default()
                .selection
                .restore(&mut self.state, project);
        }
        // Sync always publishes to the caller's windows. Only reads can see the
        // target, and require_window still sees the original scoped connection.
        let desktop_windows = (Some(connection) != desktop).then(|| {
            let client = self.contexts.clients.entry(connection).or_default();
            self.automation
                .replace_windows(std::mem::take(&mut client.windows), true)
        });
        self.contexts.active = Some(ActiveContext {
            connection,
            desktop_windows,
            followed: (source != connection).then_some(if shared_only {
                WindowSource::SharedSelection
            } else if Some(source) == desktop {
                WindowSource::Desktop
            } else {
                WindowSource::Client(source)
            }),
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
        let project = self.doc.project.as_ref();
        if let Some(windows) = active.desktop_windows {
            let private = self.automation.replace_windows(windows, false);
            if let Some(client) = self.contexts.clients.get_mut(&connection) {
                client.windows = private;
                if active.followed.is_none() {
                    if self.state.track != active.initial_track
                        || self.state.clip != active.initial_clip
                    {
                        client.windows.clear_selection();
                    }
                    client.selection = Selection::capture(&self.state, project);
                }
            }
        } else if active.followed.is_none() {
            // A desktop select or project switch installed the new selection.
            return;
        }
        desktop.selection.restore(&mut self.state, project);
        // Reconcile a deleted desktop track the same way as Session::install.
        if self.doc.revision != desktop.revision && self.state.track.is_none() {
            Selection::select_first(&mut self.state, project);
        }
    }

    pub(super) fn version_selection(
        &mut self,
        connection: u64,
        track: &str,
        previous: &str,
        uid: Option<String>,
    ) -> Option<String> {
        let project = self.doc.project.as_ref()?;
        let track = project.tracks.iter().find(|t| t.id == track)?;
        let versions = &mut self
            .contexts
            .clients
            .entry(connection)
            .or_default()
            .versions;
        let key = |version: &str| (project.id.clone(), track.id.clone(), version.to_owned());
        // A removed version or placement must not be revived by a later ID reuse.
        versions.retain(|(project_id, owner, version), _| {
            project_id == &project.id
                && (owner != &track.id || track.versions.iter().any(|v| v.id == *version))
        });
        if track.versions.iter().any(|v| v.id == previous) {
            if let Some(uid) = uid {
                versions.insert(key(previous), uid);
            } else {
                versions.remove(&key(previous));
            }
        }
        let uid = versions.get(&key(&track.active_version()?.id))?;
        track
            .clips
            .iter()
            .find(|c| c.uid == *uid)
            .map(|c| c.id.clone())
    }

    pub(super) fn forget_client_context(&mut self, connection: u64) {
        if self.managed.is_some() && self.desktop_connection == Some(connection) {
            self.automation
                .replace_windows(WindowViews::default(), false);
            Selection::select_first(&mut self.state, self.doc.project.as_ref());
        }
        self.contexts.clients.remove(&connection);
        for client in self.contexts.clients.values_mut() {
            if client.following == Some(connection) {
                client.following = None;
            }
        }
    }

    pub(super) fn is_following(&self, connection: u64) -> Option<u64> {
        self.contexts.clients.get(&connection)?.following
    }

    pub(super) fn follow_client(&mut self, connection: u64, target: Option<u64>) -> Outcome<Value> {
        debug_assert!(self.contexts.active.is_none());
        if self.participant_client_id(connection).is_none() {
            return Err((
                "denied",
                "Bind to this session before following a participant.".into(),
            ));
        }
        let mut reply = json!({"follow": target.is_some()});
        if let Some(target) = target {
            let id = self
                .participant_client_id(target)
                .ok_or_else(|| invalid("The participant is offline."))?;
            if self.contexts.chain(target).any(|id| id == connection) {
                return Err(invalid(
                    "A connection cannot follow itself, directly or indirectly.",
                ));
            }
            reply["client_id"] = json!(id);
        }
        self.contexts
            .clients
            .entry(connection)
            .or_default()
            .following = target;
        Ok(reply)
    }

    pub(super) fn stop_following_on_select(&mut self) {
        if let Some(active) = &mut self.contexts.active {
            active.followed = None;
            if let Some(client) = self.contexts.clients.get_mut(&active.connection) {
                client.following = None;
            }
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
        let connected = self.contexts.clients.contains_key(&connection)
            || self.participant_client_id(connection).is_some();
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

    const DESKTOP: u64 = 7;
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

    fn managed_fixture() -> (tempfile::TempDir, Session) {
        let (dir, mut session) = fixture();
        let path = session.path.canonicalize().unwrap();
        let lease = crate::project_lock::ProjectLock::acquire(&path).unwrap();
        session.attach_project(
            path,
            lease,
            None,
            Some(("test".into(), "private".into())),
            0,
        );
        session.desktop_connection = Some(DESKTOP);
        session.register_desktop(DESKTOP, "test").unwrap();
        let first = session.bind_session(1, "test", "Guest", None).unwrap();
        let credential = first["credential"].as_str().unwrap();
        let second = session
            .bind_session(2, "test", "Guest", Some(credential))
            .unwrap();
        assert_eq!(first["actor_id"], second["actor_id"]);
        assert_ne!(first["client_id"], second["client_id"]);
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
        let (_dir, mut session) = managed_fixture();
        sync_view(&mut session, None, "keys", "arrangement");
        sync_view(&mut session, Some(1), "pad", "private");
        assert_eq!(
            session.follow_client(1, Some(DESKTOP)).unwrap()["follow"],
            true
        );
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
        assert_eq!(session.follow_client(1, None).unwrap()["follow"], false);
        assert_eq!(context(&mut session, Some(1))["ui"]["panel"], "private");
        session.follow_client(1, Some(DESKTOP)).unwrap();
        call(&mut session, Some(1), json!({"op":"select","track":"keys"})).unwrap();
        let after = context(&mut session, Some(1));
        assert_eq!(after["ui"]["panel"], "private");
        assert_eq!(after["selection"]["track"], "keys");
        assert_eq!(context(&mut session, None)["selection"]["track"], "pad");
    }

    #[test]
    fn same_actor_connections_follow_live_focus_without_sharing_writes() {
        let (_dir, mut session) = managed_fixture();
        let revision = session.doc.revision;
        let cursor = session.automation.cursor;
        call(&mut session, Some(1), json!({"op":"select","track":"keys"})).unwrap();
        sync_view(&mut session, Some(1), "keys", "arrangement");
        let reply = session.follow_client(1, Some(2)).unwrap();
        assert_eq!(
            reply["client_id"].as_str(),
            session.participant_client_id(2)
        );
        assert!(get(&mut session, Some(1))["status"]["track"].is_null());
        assert!(context(&mut session, Some(1))["ui"].is_null());

        call(
            &mut session,
            Some(2),
            json!({"op":"select","track":"pad","clip":"Mist"}),
        )
        .unwrap();
        call(&mut session, Some(2), json!({
            "op":"sync","since":revision,"view":{"windows":[
                {"window":"main","panel":"arrangement","track":"keys","revision":revision},
                {"window":"editor","panel":"piano","track":"pad","revision":revision,"windowFocus":true}
            ]}
        })).unwrap();
        let followed = context(&mut session, Some(1));
        assert_eq!(followed["ui"]["window"], "editor");
        assert_eq!(followed["selection"]["track"], "pad");
        assert_eq!(get(&mut session, Some(1))["status"]["clip"], "Mist");
        let explicit = call(
            &mut session,
            Some(1),
            json!({"op":"get_context","fields":["ui"],"window":"main"}),
        )
        .unwrap();
        assert_eq!(explicit["ui"]["panel"], "arrangement");
        sync_view(&mut session, Some(1), "keys", "mixer");
        assert_eq!(context(&mut session, Some(2)), followed);
        sync_view(&mut session, Some(2), "pad", "notes");
        assert_eq!(context(&mut session, Some(1))["ui"]["panel"], "notes");
        session.follow_client(1, None).unwrap();
        assert_eq!(context(&mut session, Some(1))["ui"]["panel"], "mixer");
        assert_eq!(get(&mut session, Some(1))["status"]["track"], "keys");
        assert_eq!(session.automation.cursor, cursor);
        assert_eq!(session.doc.revision, revision);
    }

    #[test]
    fn desktop_follows_chains_without_window_control_or_selection_leaks() {
        let (_dir, mut session) = managed_fixture();
        sync_view(&mut session, None, "keys", "desktop");
        sync_view(&mut session, Some(1), "keys", "mixer");
        call(&mut session, Some(2), json!({"op":"select","track":"pad"})).unwrap();
        sync_view(&mut session, Some(2), "pad", "piano");
        session.follow_client(1, Some(2)).unwrap();
        session.follow_client(DESKTOP, Some(1)).unwrap();
        assert_eq!(session.is_following(DESKTOP), Some(1));
        assert_eq!(get(&mut session, Some(DESKTOP))["status"]["track"], "pad");
        assert_eq!(context(&mut session, Some(DESKTOP))["ui"]["panel"], "piano");
        assert!(
            call(
                &mut session,
                Some(DESKTOP),
                json!({"op":"execute_action","id":"velto.toggle_mixer","window":"main"})
            )
            .is_err()
        );
        assert!(
            call(
                &mut session,
                Some(DESKTOP),
                json!({"op":"select","track":"missing"})
            )
            .is_err()
        );
        assert_eq!(session.is_following(DESKTOP), Some(1));
        assert_eq!(session.state.track.as_deref(), Some("keys"));
        session.follow_client(DESKTOP, None).unwrap();
        assert_eq!(context(&mut session, None)["ui"]["panel"], "desktop");
        session.follow_client(DESKTOP, Some(1)).unwrap();
        call(
            &mut session,
            Some(DESKTOP),
            json!({"op":"select","track":"pad","clip":"Mist"}),
        )
        .unwrap();
        assert_eq!(session.is_following(DESKTOP), None);
        assert_eq!(get(&mut session, None)["status"]["clip"], "Mist");
        assert_eq!(session.is_following(1), Some(2));
        assert!(get(&mut session, Some(2))["status"]["clip"].is_null());
    }

    #[test]
    fn invalid_targets_preserve_edges_and_disconnect_restores_private_context() {
        let (_dir, mut session) = managed_fixture();
        sync_view(&mut session, Some(1), "keys", "private");
        session.follow_client(DESKTOP, Some(1)).unwrap();
        session.follow_client(1, Some(2)).unwrap();
        assert!(session.follow_client(1, Some(1)).is_err());
        assert!(session.follow_client(1, Some(99)).is_err());
        assert!(session.follow_client(99, Some(1)).is_err());
        assert!(session.follow_client(1, Some(DESKTOP)).is_err());
        assert!(session.follow_client(2, Some(DESKTOP)).is_err());
        assert_eq!(session.is_following(1), Some(2));
        assert_eq!(session.is_following(2), None);
        session.drop_participant(2);
        session.forget_client_context(2);
        assert_eq!(session.is_following(1), None);
        assert!(session.follow_client(1, Some(2)).is_err());
        assert_eq!(
            context(&mut session, Some(DESKTOP))["ui"]["panel"],
            "private"
        );
        session.forget_client_context(1);
        assert_eq!(session.is_following(DESKTOP), None);
    }

    #[test]
    fn desktop_disconnect_clears_followers_and_private_windows() {
        let (_dir, mut session) = managed_fixture();
        call(&mut session, None, json!({"op":"select","track":"pad"})).unwrap();
        sync_view(&mut session, None, "pad", "piano");
        sync_view(&mut session, Some(1), "keys", "arrangement");
        session.follow_client(1, Some(DESKTOP)).unwrap();
        assert_eq!(get(&mut session, Some(1))["status"]["track"], "pad");
        session.drop_participant(DESKTOP);
        session.forget_client_context(DESKTOP);
        session.desktop_connection = None;
        assert_eq!(session.is_following(1), None);
        assert!(session.follow_client(1, Some(DESKTOP)).is_err());
        assert_eq!(context(&mut session, Some(1))["ui"]["panel"], "arrangement");
        assert!(context(&mut session, None)["ui"].is_null());
        assert_eq!(get(&mut session, None)["status"]["track"], "keys");
    }

    #[test]
    fn project_switch_discards_contexts_even_during_dispatch() {
        let (_dir, mut session) = managed_fixture();
        sync_view(&mut session, None, "keys", "desktop");
        sync_view(&mut session, Some(2), "pad", "piano");
        session.follow_client(1, Some(2)).unwrap();
        session.follow_client(DESKTOP, Some(1)).unwrap();
        let mut next = session.project().unwrap().clone();
        next.id = "different_project".into();
        let original = session.enter_client_context(1);
        session.install(next);
        assert_eq!(session.contexts.connection(), Some(1));
        session.leave_client_context(1, original);
        assert!(session.contexts.clients.is_empty());
        assert!(session.contexts.connection().is_none());
        assert!(context(&mut session, Some(2))["ui"].is_null());
        assert!(get(&mut session, Some(1))["status"]["track"].is_null());
        assert!(context(&mut session, None)["ui"].is_null());
        assert_eq!(get(&mut session, None)["status"]["track"], "keys");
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
        let (_dir, mut session) = managed_fixture();
        sync_view(&mut session, Some(1), "pad", "private");
        session.follow_client(1, Some(DESKTOP)).unwrap();
        session.drop_participant(1);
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
