//! Temporary packages, the test actor vault and simulated sockets only.
use crate::{
    identity,
    model::keyboard::editor::DesktopReply,
    package_workspace::Workspace,
    project_lock::ProjectLock,
    session::{Session, files},
};
use serde_json::{Value, json};
use std::{
    fs,
    path::{Path, PathBuf},
};
use tempfile::TempDir;

#[path = "tests/close.rs"]
mod close;
#[path = "tests/save_identity.rs"]
mod save_identity;
#[path = "tests/workspace.rs"]
mod workspace;

const OWNER: u64 = 1;
const EDITOR: u64 = 2;
const SECOND: u64 = 3;
const GUEST: u64 = 4;

const SOURCE: &str = r#"velto 1
title "Duet"
tempo 120
meter 4/4
bars 4
track keys "Keys"
  gain -8
  clip part 1:1 lead
end
track bass "Bass"
  gain -9
end
pattern lead 1
  note 1:1 C4 1 80 id n
end
finish
"#;

struct Package {
    _root: TempDir,
    path: PathBuf,
    owner: Value,
    editor: Value,
}

fn open(path: &Path, id: &str) -> Session {
    let lease = ProjectLock::acquire(path).unwrap();
    let workspace = Workspace::open(path).unwrap();
    let mut s = Session::open(
        workspace.project().to_owned(),
        path.with_extension("settings.json"),
    );
    s.attach_project(
        path.to_owned(),
        lease,
        Some(workspace),
        Some((id.into(), "private".into())),
        0,
    );
    s
}

fn managed_package() -> (Package, Session) {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().canonicalize().unwrap().join("Duet.veltopack");
    files::write_package(&path, &identity::independent(SOURCE), None, || Ok(())).unwrap();
    let mut s = open(&path, "first");
    let owner = bind(&mut s, OWNER, "Producer", None);
    let editor = bind(&mut s, EDITOR, "Arranger", None);

    // Bootstrap the first grant through the verified desktop on an existing package.
    let pipe = s.simulated_desktop();
    pipe.send(Ok(DesktopReply::Connected(42))).unwrap();
    s.poll_editor_bindings();
    let reply = s.socket_reply(
        0,
        "gui",
        Some(42),
        json!({
            "op":"set_participant", "actor_id":owner["actor_id"], "role":"owner"
        }),
    );
    assert_eq!(reply["ok"], true, "{reply}");
    (
        Package {
            _root: root,
            path,
            owner,
            editor,
        },
        s,
    )
}

fn fixture() -> (Package, Session) {
    let (pkg, mut s) = managed_package();
    grant_editor_save(&mut s, &pkg.editor, &[]);
    (pkg, s)
}

// socket_reply decodes the command and calls dispatch_socket. A null revision
// requests a fresh read of this socket's view, including after a commit.
#[track_caller]
fn request(s: &mut Session, connection: u64, mut body: Value) -> Value {
    if body.get("revision") == Some(&Value::Null) {
        body["revision"] = ok(s, connection, json!({"op":"get"}))["revision"].clone();
    }
    s.socket_reply(connection, "mcp", None, body)
}

#[track_caller]
fn ok(s: &mut Session, connection: u64, body: Value) -> Value {
    let op = body["op"].clone();
    let mut reply = request(s, connection, body);
    assert_eq!(
        reply["ok"], true,
        "{op} on {connection}: {}",
        reply["error"]
    );
    reply["result"].take()
}

#[track_caller]
fn fails(s: &mut Session, connection: u64, body: Value, code: &str) {
    let reply = request(s, connection, body);
    assert_eq!(reply["ok"], false);
    assert_eq!(reply["code"], code, "{}", reply["error"]);
}

fn bind(s: &mut Session, connection: u64, name: &str, previous: Option<&Value>) -> Value {
    bind_in(s, connection, name, previous, Some("independent"))
}

fn bind_in(
    s: &mut Session,
    connection: u64,
    name: &str,
    previous: Option<&Value>,
    workspace: Option<&str>,
) -> Value {
    let mut body = json!({"op":"bind_session","session_id":s.managed_id(),"actor":name});
    if let Some(workspace) = workspace {
        body["workspace"] = json!(workspace);
    }
    if let Some(actor) = previous {
        body["credential"] = actor["credential"].clone();
    }
    let binding = ok(s, connection, body);
    if let Some(actor) = previous {
        assert_eq!(binding["actor_id"], actor["actor_id"]);
        assert_ne!(binding["client_id"], actor["client_id"]);
        assert!(binding.get("credential").is_none());
    } else {
        assert_eq!(binding["role"], "viewer");
        assert!(binding["credential"].is_string());
    }
    binding
}

fn grant(s: &mut Session, actor: &Value, role: &str, tracks: &[&str]) {
    ok(
        s,
        OWNER,
        json!({
            "op":"set_participant", "actor_id":actor["actor_id"], "role":role, "tracks":tracks
        }),
    );
}

fn grant_editor_save(s: &mut Session, actor: &Value, tracks: &[&str]) {
    ok(
        s,
        OWNER,
        json!({
            "op":"set_participant","actor_id":actor["actor_id"],"role":"editor","tracks":tracks,
            "capabilities":["edit","structure","propose","review","undo","save"]
        }),
    );
}

#[track_caller]
fn history_step(s: &mut Session, connection: u64, op: &str) -> u64 {
    let current = ok(s, connection, json!({"op":"get"}));
    let id = current["status"][format!("{op}_id")].as_u64().unwrap();
    let result = ok(
        s,
        connection,
        json!({"op":op,"revision":current["revision"],"transaction_id":id}),
    );
    assert_eq!(result["history"]["id"], id);
    id
}

#[track_caller]
fn view(s: &mut Session, connection: u64, dirty: bool) -> Value {
    let get = ok(s, connection, json!({"op":"get"}));
    assert!(get["revision"].is_u64());
    assert!(get["document"]["error"].is_null());
    assert!(get["document"]["source"].is_string());
    assert_eq!(get["package"]["dirty"], dirty);
    assert_eq!(get["draft"]["dirty"], dirty);
    assert!(get["draft"]["base_revision"].is_u64());
    assert!(get["draft"]["shared_revision"].is_u64());
    get
}

fn shared(s: &mut Session, connection: u64) -> Value {
    let snapshot = ok(s, connection, json!({"op":"shared_snapshot"}));
    assert!(snapshot["revision"].is_u64());
    assert!(snapshot["document"]["source"].is_string());
    snapshot
}

#[track_caller]
fn gain(s: &mut Session, connection: u64, track: &str, db: i32) {
    ok(
        s,
        connection,
        json!({"op":"set_track","revision":null,"track":track,"gain":db}),
    );
}

#[track_caller]
fn assert_mix(snapshot: &Value, keys: f64, bass: f64) {
    let tracks = &snapshot["document"]["project"]["tracks"];
    assert_eq!(tracks[0]["gain_db"], keys);
    assert_eq!(tracks[1]["gain_db"], bass);
}

#[track_caller]
fn assert_published(path: &Path, snapshot: &Value) {
    let copy = tempfile::tempdir().unwrap();
    crate::package::unpack(path, copy.path()).unwrap();
    let source = fs::read_to_string(copy.path().join("project.velto")).unwrap();
    assert_eq!(snapshot["document"]["source"], source);
}

#[track_caller]
fn save(s: &mut Session, connection: u64) -> Value {
    let saved = ok(s, connection, json!({"op":"save_package","revision":null}));
    assert_eq!(saved["saved"], true);
    let current = view(s, connection, false);
    assert_published(s.output_base(), &current);
    current
}

#[test]
fn actor_sockets_share_a_draft_but_not_selection_or_identity_by_name() {
    let (pkg, mut s) = fixture();
    let disk = fs::read(&pkg.path).unwrap();
    let initial = view(&mut s, EDITOR, false);
    let other = view(&mut s, OWNER, false);
    let second = bind(&mut s, SECOND, "Second window", Some(&pkg.editor));
    assert_eq!(second["role"], "editor");
    gain(&mut s, EDITOR, "keys", -2);
    let edited = view(&mut s, EDITOR, true);
    assert_ne!(edited["revision"], initial["revision"]);
    assert_eq!(
        edited["draft"]["base_revision"],
        initial["draft"]["shared_revision"]
    );
    let sync = ok(
        &mut s,
        SECOND,
        json!({"op":"sync","since":initial["revision"]}),
    );
    assert_eq!(sync["revision"], edited["revision"]);
    assert_eq!(sync["document"], edited["document"]);
    assert_eq!(sync["draft"], edited["draft"]);
    assert_eq!(sync["package"]["dirty"], true);
    assert_mix(&sync, -2., -9.);

    ok(
        &mut s,
        EDITOR,
        json!({"op":"select","track":"keys","clip":"part"}),
    );
    ok(&mut s, SECOND, json!({"op":"select","track":"bass"}));
    assert_eq!(view(&mut s, EDITOR, true)["status"]["track"], "keys");
    let unchanged = ok(
        &mut s,
        SECOND,
        json!({"op":"sync","since":edited["revision"]}),
    );
    assert!(unchanged["document"].is_null());
    assert_eq!(unchanged["status"]["track"], "bass");
    assert_eq!(unchanged["draft"], edited["draft"]);
    assert_eq!(unchanged["package"]["dirty"], true);
    let status = ok(&mut s, SECOND, json!({"op":"draft_status"}));
    assert_eq!(status["revision"], edited["revision"]);
    for field in ["dirty", "base_revision", "shared_revision"] {
        assert_eq!(status[field], edited["draft"][field]);
    }

    fails(&mut s, GUEST, json!({"op":"get"}), "denied");
    let guest = bind(&mut s, GUEST, "Arranger", None);
    assert_ne!(guest["actor_id"], pkg.editor["actor_id"]);
    for connection in [GUEST, OWNER] {
        let clean = view(&mut s, connection, false);
        assert_eq!(clean["document"]["source"], initial["document"]["source"]);
        assert_eq!(clean["status"]["can_undo"], false);
        let source = ok(&mut s, connection, json!({"op":"source"}));
        assert_eq!(source["source"], initial["document"]["source"]);
        let changes = ok(&mut s, connection, json!({"op":"list_changes"}));
        assert_eq!(changes["changes"], json!([]));
    }
    let clean = ok(
        &mut s,
        OWNER,
        json!({"op":"sync","since":other["revision"]}),
    );
    assert_eq!(clean["revision"], other["revision"]);
    assert!(clean["document"].is_null());
    assert_eq!(clean["package"]["dirty"], false);
    assert_eq!(clean["draft"], other["draft"]);
    assert_mix(&shared(&mut s, EDITOR), -8., -9.);
    assert_eq!(fs::read(&pkg.path).unwrap(), disk);
}

#[test]
fn independent_history_follows_the_actor_even_when_another_actor_edited_last() {
    let (pkg, mut s) = fixture();
    let disk = fs::read(&pkg.path).unwrap();
    bind(&mut s, SECOND, "Second window", Some(&pkg.editor));
    gain(&mut s, EDITOR, "keys", -3);
    let history = ok(&mut s, SECOND, json!({"op":"list_changes"}));
    let row = &history["changes"][0];
    assert_eq!(row["actor"], pkg.editor["actor_id"]);
    assert!(row["transaction_id"].is_string());
    gain(&mut s, OWNER, "bass", -4);
    let owner = view(&mut s, OWNER, true);
    let foreign = request(
        &mut s,
        OWNER,
        json!({
            "op":"undo_change","revision":null,"actor":row["actor"],"transaction_id":row["transaction_id"]
        }),
    );
    assert_eq!(foreign["ok"], false);
    let id = history_step(&mut s, SECOND, "undo");
    let undone = ok(&mut s, EDITOR, json!({"op":"get"}));
    assert_mix(&undone, -8., -9.);
    assert_eq!(undone["status"]["can_redo"], true);
    assert_eq!(view(&mut s, OWNER, true)["document"], owner["document"]);
    assert_eq!(history_step(&mut s, EDITOR, "redo"), id);
    assert_mix(&view(&mut s, SECOND, true), -3., -9.);
    assert_mix(&view(&mut s, OWNER, true), -8., -4.);
    assert_mix(&shared(&mut s, OWNER), -8., -9.);
    assert_eq!(fs::read(&pkg.path).unwrap(), disk);
}

#[test]
fn keep_survives_reconnect_and_reopen_and_discard_removes_only_one_draft() {
    let (pkg, mut s) = fixture();
    let disk = fs::read(&pkg.path).unwrap();
    let old = view(&mut s, EDITOR, false);
    gain(&mut s, EDITOR, "keys", -3);
    gain(&mut s, OWNER, "bass", -4);
    for op in ["keep_draft", "discard_draft", "save_package"] {
        fails(
            &mut s,
            EDITOR,
            json!({"op":op,"revision":old["revision"]}),
            "conflict",
        );
    }
    for connection in [EDITOR, OWNER] {
        ok(
            &mut s,
            connection,
            json!({"op":"keep_draft","revision":null}),
        );
        view(&mut s, connection, true);
        s.disconnect(connection);
    }
    let guest = bind(&mut s, EDITOR, "Arranger", None);
    assert_ne!(guest["actor_id"], pkg.editor["actor_id"]);
    assert_mix(&view(&mut s, EDITOR, false), -8., -9.);
    bind(&mut s, SECOND, "Returning", Some(&pkg.editor));
    assert_mix(&view(&mut s, SECOND, true), -3., -9.);
    drop(s);
    assert_eq!(fs::read(&pkg.path).unwrap(), disk);

    let mut s = open(&pkg.path, "second");
    bind(&mut s, GUEST, "Arranger", None);
    assert_mix(&view(&mut s, GUEST, false), -8., -9.);
    bind(&mut s, OWNER, "Producer", Some(&pkg.owner));
    bind(&mut s, EDITOR, "Returning", Some(&pkg.editor));
    assert_mix(&view(&mut s, OWNER, true), -8., -4.);
    assert_mix(&view(&mut s, EDITOR, true), -3., -9.);
    ok(
        &mut s,
        EDITOR,
        json!({"op":"discard_draft","revision":null}),
    );
    assert_mix(&view(&mut s, EDITOR, false), -8., -9.);
    assert_mix(&view(&mut s, OWNER, true), -8., -4.);
    drop(s);

    let mut s = open(&pkg.path, "third");
    bind(&mut s, EDITOR, "Arranger", Some(&pkg.editor));
    bind(&mut s, OWNER, "Producer", Some(&pkg.owner));
    assert_mix(&view(&mut s, EDITOR, false), -8., -9.);
    assert_mix(&view(&mut s, OWNER, true), -8., -4.);
    assert_eq!(fs::read(&pkg.path).unwrap(), disk);
}

#[test]
fn saving_disjoint_tracks_merges_against_the_latest_package() {
    let (pkg, mut s) = fixture();
    let base = shared(&mut s, OWNER);
    gain(&mut s, OWNER, "keys", -3);
    gain(&mut s, EDITOR, "bass", -4);
    let first = save(&mut s, OWNER);
    assert_mix(&first, -3., -9.);
    let published = shared(&mut s, EDITOR);
    assert_ne!(published["revision"], base["revision"]);
    assert_eq!(published["document"]["source"], first["document"]["source"]);
    let pending = view(&mut s, EDITOR, true);
    assert_eq!(pending["draft"]["shared_revision"], published["revision"]);
    assert_eq!(pending["document"]["project"]["tracks"][1]["gain_db"], -4.);
    let merged = save(&mut s, EDITOR);
    assert_mix(&merged, -3., -4.);
    let shared_after = shared(&mut s, OWNER);
    assert_ne!(shared_after["revision"], published["revision"]);
    assert_eq!(
        shared_after["document"]["source"],
        merged["document"]["source"]
    );
    let sync = ok(
        &mut s,
        OWNER,
        json!({"op":"sync","since":first["revision"]}),
    );
    assert_eq!(sync["draft"]["behind"], true);
    assert_eq!(sync["package"]["dirty"], false);
    ok(
        &mut s,
        OWNER,
        json!({"op":"sync_workspace","revision":null,"preview":false}),
    );
    assert_mix(&view(&mut s, OWNER, false), -3., -4.);

    // Undo after saving must change only the independent workspace.
    let disk = fs::read(&pkg.path).unwrap();
    history_step(&mut s, EDITOR, "undo");
    view(&mut s, EDITOR, true);
    let after_undo = shared(&mut s, EDITOR);
    assert_eq!(after_undo["revision"], shared_after["revision"]);
    assert_eq!(
        after_undo["document"]["source"],
        merged["document"]["source"]
    );
    drop(s);
    assert_eq!(fs::read(&pkg.path).unwrap(), disk);
    let mut s = open(&pkg.path, "reopened");
    bind(&mut s, GUEST, "Arranger", None);
    let clean = view(&mut s, GUEST, false);
    assert_eq!(clean["document"]["source"], merged["document"]["source"]);
}

#[test]
fn conflicting_note_keeps_the_whole_draft_and_publishes_no_partial_gain() {
    let (pkg, mut s) = fixture();
    for (connection, velocity) in [(OWNER, 96), (EDITOR, 65)] {
        ok(
            &mut s,
            connection,
            json!({
                "op":"edit_note","revision":null,"action":"update","track":"keys",
                "clip":"keys:part","note_id":"keys:part:n","velocity":velocity
            }),
        );
    }
    gain(&mut s, EDITOR, "bass", -4);
    let draft = view(&mut s, EDITOR, true);
    let published = save(&mut s, OWNER);
    let note = "/document/project/tracks/0/clips/0/notes/0/velocity";
    assert_eq!(published.pointer(note).and_then(Value::as_u64), Some(96));
    assert_eq!(draft.pointer(note).and_then(Value::as_u64), Some(65));
    let disk = fs::read(&pkg.path).unwrap();
    let before = shared(&mut s, EDITOR);
    fails(
        &mut s,
        EDITOR,
        json!({"op":"save_package","revision":null}),
        "conflict",
    );
    let retained = view(&mut s, EDITOR, true);
    assert_eq!(retained["document"]["source"], draft["document"]["source"]);
    assert_mix(&retained, -8., -4.);
    let after = shared(&mut s, EDITOR);
    assert_eq!(after["revision"], before["revision"]);
    assert_eq!(after["document"]["source"], published["document"]["source"]);
    assert_mix(&after, -8., -9.);
    ok(
        &mut s,
        EDITOR,
        json!({"op":"discard_draft","revision":null}),
    );
    let clean = view(&mut s, EDITOR, false);
    assert_eq!(clean["document"]["source"], published["document"]["source"]);
    assert_eq!(fs::read(&pkg.path).unwrap(), disk);
}

#[test]
fn replacing_the_package_externally_preserves_the_replacement_and_draft() {
    let (pkg, mut s) = fixture();
    let original = shared(&mut s, OWNER);
    gain(&mut s, EDITOR, "keys", -3);
    let draft = view(&mut s, EDITOR, true);
    let external = pkg.path.with_file_name("External.veltopack");
    let source = original["document"]["source"]
        .as_str()
        .unwrap()
        .replace("Duet", "External");
    files::write_package(&external, &source, None, || Ok(())).unwrap();
    let bytes = fs::read(&external).unwrap();
    fs::rename(&external, &pkg.path).unwrap();
    fails(
        &mut s,
        EDITOR,
        json!({"op":"save_package","revision":draft["revision"]}),
        "conflict",
    );
    let retained = view(&mut s, EDITOR, true);
    assert_eq!(retained["document"]["source"], draft["document"]["source"]);
    let unchanged = shared(&mut s, OWNER);
    assert_eq!(unchanged["revision"], original["revision"]);
    assert_eq!(
        unchanged["document"]["source"],
        original["document"]["source"]
    );
    drop(s);
    assert_eq!(fs::read(&pkg.path).unwrap(), bytes);
}

#[test]
fn failed_writeback_preserves_both_drafts_and_can_be_retried() {
    let (pkg, mut s) = fixture();
    let disk = fs::read(&pkg.path).unwrap();
    let before = shared(&mut s, OWNER);
    gain(&mut s, EDITOR, "keys", -3);
    gain(&mut s, OWNER, "bass", -4);

    // The package writer cannot certify a tree with an unindexed file.
    let extra = s
        .shared_workspace()
        .unwrap()
        .project()
        .with_file_name("notes.txt");
    fs::write(&extra, b"outside the package index").unwrap();
    let failed = request(&mut s, EDITOR, json!({"op":"save_package","revision":null}));
    assert_eq!(failed["ok"], false);
    assert_eq!(fs::read(&extra).unwrap(), b"outside the package index");
    assert_eq!(fs::read(&pkg.path).unwrap(), disk);
    let unchanged = shared(&mut s, OWNER);
    assert_eq!(unchanged["revision"], before["revision"]);
    assert_eq!(
        unchanged["document"]["source"],
        before["document"]["source"]
    );
    assert_mix(&view(&mut s, EDITOR, true), -3., -9.);
    assert_mix(&view(&mut s, OWNER, true), -8., -4.);

    fs::remove_file(extra).unwrap();
    assert_mix(&save(&mut s, EDITOR), -3., -9.);
    assert_mix(&save(&mut s, OWNER), -3., -4.);
}

#[test]
fn narrowing_and_revoking_access_block_publication_without_erasing_the_draft() {
    let (pkg, mut s) = fixture();
    let disk = fs::read(&pkg.path).unwrap();
    bind(&mut s, SECOND, "Second window", Some(&pkg.editor));
    gain(&mut s, EDITOR, "bass", -4);
    let draft = view(&mut s, SECOND, true);
    grant_editor_save(&mut s, &pkg.editor, &["keys"]);
    fails(
        &mut s,
        SECOND,
        json!({"op":"save_package","revision":null}),
        "denied",
    );
    grant(&mut s, &pkg.editor, "revoked", &[]);
    for connection in [EDITOR, SECOND] {
        fails(&mut s, connection, json!({"op":"get"}), "denied");
        for op in ["save_package", "discard_draft"] {
            fails(
                &mut s,
                connection,
                json!({"op":op,"revision":draft["revision"]}),
                "denied",
            );
        }
        s.disconnect(connection);
    }
    fails(
        &mut s,
        GUEST,
        json!({
            "op":"bind_session","session_id":"first","actor":"Arranger","credential":pkg.editor["credential"]
        }),
        "denied",
    );
    grant_editor_save(&mut s, &pkg.editor, &["bass"]);
    bind(&mut s, EDITOR, "Returning", Some(&pkg.editor));
    let restored = view(&mut s, EDITOR, true);
    assert_eq!(restored["document"]["source"], draft["document"]["source"]);
    assert_mix(&shared(&mut s, OWNER), -8., -9.);
    assert_eq!(fs::read(&pkg.path).unwrap(), disk);
    assert_mix(&save(&mut s, EDITOR), -8., -4.);
}

fn submit_keys(s: &mut Session, pkg: &Package) -> Value {
    grant(s, &pkg.editor, "contributor", &["keys"]);
    let initial = view(s, EDITOR, false);
    fails(
        s,
        EDITOR,
        json!({"op":"set_track","revision":null,"track":"bass","gain":-2}),
        "denied",
    );
    gain(s, EDITOR, "keys", -3);
    fails(
        s,
        EDITOR,
        json!({"op":"save_package","revision":null}),
        "denied",
    );
    let title = "Raise the keys";
    fails(
        s,
        EDITOR,
        json!({"op":"submit_draft","revision":initial["revision"],"title":title}),
        "conflict",
    );
    let proposal = ok(
        s,
        EDITOR,
        json!({"op":"submit_draft","revision":null,"title":title}),
    );
    assert!(proposal["proposal_id"].is_string());
    let list = ok(s, OWNER, json!({"op":"list_proposals"}));
    let rows = list["proposals"].as_array().unwrap();
    assert_eq!(rows.len(), 1);
    let row = &rows[0];
    assert_eq!(row["kind"], "draft");
    assert_eq!(row["proposal_id"], proposal["proposal_id"]);
    assert_eq!(row["title"], title);
    assert_eq!(row["actor"], pkg.editor["actor_id"]);
    assert_eq!(row["can_accept"], true);
    assert!(row["diff"].as_str().unwrap().contains("gain -3"));
    json!({"op":"resolve_proposal","revision":null,"proposal_id":row["proposal_id"],"accept":true})
}

#[test]
fn acceptance_checks_the_reviewers_revision_and_publishes_only_the_contributors_proposal() {
    let (pkg, mut s) = fixture();
    let disk = fs::read(&pkg.path).unwrap();
    let accept = submit_keys(&mut s, &pkg);
    fails(&mut s, EDITOR, accept.clone(), "denied");
    let previous = view(&mut s, OWNER, false);
    gain(&mut s, OWNER, "bass", -4);
    let mut stale = accept.clone();
    stale["revision"] = previous["revision"].clone();
    fails(&mut s, OWNER, stale, "conflict");
    assert_mix(&shared(&mut s, OWNER), -8., -9.);
    assert_eq!(fs::read(&pkg.path).unwrap(), disk);

    let resolved = ok(&mut s, OWNER, accept);
    assert_eq!(resolved["accepted"], true);
    let published = shared(&mut s, OWNER);
    assert_mix(&published, -3., -9.);
    assert_published(&pkg.path, &published);
    assert_mix(&view(&mut s, EDITOR, false), -3., -9.);
    let reviewer = view(&mut s, OWNER, true);
    assert_eq!(reviewer["document"]["project"]["tracks"][1]["gain_db"], -4.);
    let list = ok(&mut s, OWNER, json!({"op":"list_proposals"}));
    assert_eq!(list["proposals"], json!([]));
    drop(s);
    let mut s = open(&pkg.path, "reopened");
    bind(&mut s, GUEST, "Producer", None);
    let clean = view(&mut s, GUEST, false);
    assert_eq!(clean["document"]["source"], published["document"]["source"]);
}

#[test]
fn returning_to_the_base_does_not_resurrect_a_previously_kept_draft() {
    let (pkg, mut s) = fixture();
    gain(&mut s, EDITOR, "keys", -3);
    ok(&mut s, EDITOR, json!({"op":"keep_draft","revision":null}));
    history_step(&mut s, EDITOR, "undo");
    assert_mix(&view(&mut s, EDITOR, false), -8., -9.);
    drop(s);
    let mut s = open(&pkg.path, "reopened");
    bind(&mut s, EDITOR, "Editor", Some(&pkg.editor));
    assert_mix(&view(&mut s, EDITOR, false), -8., -9.);
}

#[test]
fn a_contributor_can_submit_a_note_without_sharing_private_resource_history() {
    let (pkg, mut s) = fixture();
    grant(&mut s, &pkg.editor, "contributor", &["keys"]);
    ok(
        &mut s,
        EDITOR,
        json!({
            "op":"edit_note","revision":null,"action":"update","track":"keys",
            "clip":"keys:part","note_id":"keys:part:n","velocity":65
        }),
    );
    let proposal = ok(
        &mut s,
        EDITOR,
        json!({"op":"submit_draft","revision":null,"title":"Soften note"}),
    );
    let path = "/document/project/tracks/0/clips/0/notes/0/velocity";
    assert_eq!(shared(&mut s, OWNER).pointer(path), Some(&json!(80)));
    ok(
        &mut s,
        OWNER,
        json!({
            "op":"resolve_proposal","revision":null,"proposal_id":proposal["proposal_id"],"accept":true
        }),
    );
    let result = shared(&mut s, OWNER);
    assert_eq!(result.pointer(path), Some(&json!(65)));
    assert_published(&pkg.path, &result);
    view(&mut s, EDITOR, false);
}

#[test]
fn retained_note_history_cannot_replace_a_different_resource_base_on_reopen() {
    let (pkg, mut s) = fixture();
    ok(
        &mut s,
        EDITOR,
        json!({
            "op":"edit_note","revision":null,"action":"update","track":"keys",
            "clip":"keys:part","note_id":"keys:part:n","velocity":65
        }),
    );
    ok(&mut s, EDITOR, json!({"op":"keep_draft","revision":null}));
    let id = s.shared_document().project.as_ref().unwrap().id.clone();
    let actor = pkg.editor["actor_id"].as_str().unwrap();
    drop(s);
    let mut retained = super::draft_store::load(&pkg.path, &id, actor)
        .unwrap()
        .unwrap();
    assert!(!retained.entries.is_empty());
    retained.base_resources[0] ^= 1;
    super::draft_store::save(&pkg.path, &id, actor, &retained).unwrap();
    let mut s = open(&pkg.path, "reopened");
    bind(&mut s, EDITOR, "Editor", Some(&pkg.editor));
    let restored = view(&mut s, EDITOR, true);
    assert_eq!(restored["draft"]["isolated"], true);
    assert_eq!(restored["draft"]["can_submit"], false);
    assert_eq!(
        request(&mut s, EDITOR, json!({"op":"save_package","revision":null}))["ok"],
        false
    );
    assert_eq!(shared(&mut s, EDITOR)["document"]["source"], retained.base);
}

#[test]
fn approving_a_snapshot_preserves_edits_made_after_submission() {
    let (pkg, mut s) = fixture();
    let accept = submit_keys(&mut s, &pkg);
    gain(&mut s, EDITOR, "keys", -2);
    ok(&mut s, OWNER, accept);
    assert_mix(&shared(&mut s, OWNER), -3., -9.);
    assert_mix(&view(&mut s, EDITOR, true), -2., -9.);
}

#[test]
fn review_rechecks_the_offline_author_and_rejection_does_not_publish() {
    let (pkg, mut s) = fixture();
    let disk = fs::read(&pkg.path).unwrap();
    let mut resolve = submit_keys(&mut s, &pkg);
    s.disconnect(EDITOR);
    grant(&mut s, &pkg.editor, "revoked", &[]);
    let list = ok(&mut s, OWNER, json!({"op":"list_proposals"}));
    assert_eq!(list["proposals"][0]["can_accept"], false);
    fails(&mut s, OWNER, resolve.clone(), "denied");
    resolve["accept"] = json!(false);
    let rejected = ok(&mut s, OWNER, resolve);
    assert_eq!(rejected["accepted"], false);
    let list = ok(&mut s, OWNER, json!({"op":"list_proposals"}));
    assert_eq!(list["proposals"], json!([]));
    assert_mix(&shared(&mut s, OWNER), -8., -9.);
    assert_eq!(fs::read(&pkg.path).unwrap(), disk);
}

#[test]
fn following_another_actor_shares_only_published_ids_and_never_window_payloads() {
    let (pkg, mut s) = fixture();
    let paired = bind(&mut s, SECOND, "Another window", Some(&pkg.editor));
    let rev = view(&mut s, EDITOR, false)["revision"].clone();
    ok(&mut s, EDITOR, json!({"op":"select","track":"bass"}));
    let marker = "unpublished-title";
    let reply = s.socket_reply(
        EDITOR,
        "client",
        None,
        json!({"op":"sync","since":rev,
        "view":{"window":"main","panel":"arrangement","windowFocus":true,
            "revision":rev,"track":"bass","private_marker":marker}}),
    );
    assert_eq!(reply["ok"], true, "{reply}");
    let context = json!({"op":"get_context","fields":["selection","ui"]});
    assert!(
        ok(&mut s, EDITOR, context.clone())
            .to_string()
            .contains(marker)
    );
    ok(
        &mut s,
        SECOND,
        json!({"op":"follow_selection","follow":true,"client_id":pkg.editor["client_id"]}),
    );
    assert!(
        ok(&mut s, SECOND, context.clone())
            .to_string()
            .contains(marker)
    );
    for client in [&paired, &pkg.editor] {
        ok(
            &mut s,
            OWNER,
            json!({"op":"follow_selection","follow":true,"client_id":client["client_id"]}),
        );
        let followed = ok(&mut s, OWNER, context.clone());
        assert_eq!(followed["selection"]["track"], "bass");
        assert!(!followed.to_string().contains(marker));
    }
    ok(
        &mut s,
        EDITOR,
        json!({"op":"edit_track","action":"add","revision":null,"name":"Private"}),
    );
    let target = view(&mut s, EDITOR, true)["document"]["project"]["tracks"][2]["id"].clone();
    assert!(target.is_string());
    ok(&mut s, EDITOR, json!({"op":"select","track":target}));
    assert_ne!(ok(&mut s, OWNER, context)["selection"]["track"], target);
}

#[test]
fn legacy_recovery_needs_the_verified_owner_and_never_gains_publication_rights() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir
        .path()
        .canonicalize()
        .unwrap()
        .join("Unfinished.veltopack");
    let saved = identity::independent(SOURCE);
    let private = saved.replace("Duet", "Unfinished");
    files::write_package(&path, &saved, None, || Ok(())).unwrap();
    let bytes = fs::read(&path).unwrap();
    let w = Workspace::open(&path).unwrap();
    fs::write(w.project(), &private).unwrap();
    drop(w);
    let lease = ProjectLock::acquire(&path).unwrap();
    let (w, recovery) = Workspace::open_for_session(&path).unwrap();
    let mut s = Session::open(w.project().to_owned(), path.with_extension("settings.json"));
    s.attach_project(
        path.clone(),
        lease,
        Some(w),
        Some(("recovery".into(), "private".into())),
        0,
    );
    s.set_recovery(recovery);
    let pipe = s.simulated_desktop();
    pipe.send(Ok(DesktopReply::Connected(42))).unwrap();
    s.poll_editor_bindings();
    let gui = |s: &mut Session, request: Value| s.socket_reply(0, "gui", Some(42), request);
    let status = gui(&mut s, json!({"op":"get"}));
    let offer = &status["result"]["package"]["recovery"];
    assert_eq!(offer["can_restore"], true, "{status}");
    assert_eq!(offer["base_verified"], false);
    bind(&mut s, GUEST, "desktop", None);
    assert!(view(&mut s, GUEST, false)["package"]["recovery"].is_null());
    let resolve = json!({"op":"resolve_workspace_recovery","revision":status["result"]["revision"],"id":offer["id"],"action":"restore"});
    fails(&mut s, GUEST, resolve.clone(), "denied");
    let restored = gui(&mut s, resolve.clone());
    assert_eq!(restored["ok"], true, "{restored}");
    let preserved = Path::new(restored["result"]["preserved_path"].as_str().unwrap());
    assert_eq!(
        fs::read_to_string(preserved.join("files/project.velto")).unwrap(),
        private
    );
    assert_eq!(gui(&mut s, resolve)["ok"], false);
    let mine = gui(&mut s, json!({"op":"get"}));
    assert_eq!(mine["result"]["document"]["source"], private);
    assert_eq!(mine["result"]["draft"]["isolated"], true);
    assert_eq!(view(&mut s, GUEST, false)["document"]["source"], saved);
    let revision = &mine["result"]["revision"];
    assert_eq!(
        gui(&mut s, json!({"op":"save_package","revision":revision}))["ok"],
        false
    );
    let kept = gui(&mut s, json!({"op":"keep_draft","revision":revision}));
    assert_eq!(kept["ok"], true, "{kept}");
    drop(s);
    let mut reopened = open(&path, "again");
    let pipe = reopened.simulated_desktop();
    pipe.send(Ok(DesktopReply::Connected(42))).unwrap();
    reopened.poll_editor_bindings();
    let restored = gui(&mut reopened, json!({"op":"get"}));
    assert_eq!(restored["result"]["draft"]["isolated"], true, "{restored}");
    let revision = &restored["result"]["revision"];
    assert_eq!(
        gui(
            &mut reopened,
            json!({"op":"save_package","revision":revision})
        )["ok"],
        false
    );
    assert_eq!(
        gui(
            &mut reopened,
            json!({"op":"discard_draft","revision":revision})
        )["ok"],
        true
    );
    assert_eq!(fs::read(&path).unwrap(), bytes);
    assert_eq!(
        fs::read_to_string(preserved.join("files/project.velto")).unwrap(),
        private
    );
}
