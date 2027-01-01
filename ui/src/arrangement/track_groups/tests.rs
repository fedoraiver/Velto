use super::*;
use crate::arrangement::tests::document;

#[test]
fn marquee_seeds_real_ids_only_if_it_contains_the_clicked_track() {
    let (mut doc, _) = document();
    let project = doc.project.as_mut().unwrap();
    let mut extra = project.tracks[0].clone();
    extra.id = "third".into();
    project.tracks.push(extra);
    let anchor = &project.tracks[0];
    let mut draft = Draft::new(project, doc.revision, anchor, Some(0..=1));
    assert_eq!(draft.tracks, ["keys", "other"]);
    assert!(!draft.links.contains(&Link::Color));
    let outside = Draft::new(project, doc.revision, &project.tracks[2], Some(0..=1));
    assert_eq!(outside.tracks, ["third"]);
    assert!(outside.change(project).is_none());
    draft.id = "bad id".into();
    assert!(draft.change(project).is_none());
    draft.id = "strings".into();
    draft.links.clear();
    let command = request(doc.revision, draft.change(project).unwrap());
    assert_eq!(
        command,
        json!({"op":"edit_track","action":"group","revision":doc.revision,
        "group":{"action":"create","id":"strings","tracks":["keys","other"],"links":[],"paused":false}})
    );
}

#[test]
fn changing_links_or_pausing_never_replaces_members_or_resets_the_other_field() {
    let (mut doc, _) = document();
    let p = doc.project.as_mut().unwrap();
    p.track_groups.push(TrackGroup {
        id: "pair".into(),
        tracks: vec!["other".into(), "keys".into()],
        links: vec![Link::Mute, Link::Pan],
        paused: true,
        line: 6,
    });
    let mut draft = Draft::new(p, doc.revision, &p.tracks[0], None);
    assert!(draft.change(p).is_none());
    check(&mut draft.links, &Link::Color, true);
    check(&mut draft.links, &Link::Mute, false);
    assert_eq!(
        request(doc.revision, draft.change(p).unwrap())["group"],
        json!({"action":"update","id":"pair","links":["pan","color"]})
    );
    assert_eq!(
        request(doc.revision, pause(&p.track_groups[0]))["group"],
        json!({"action":"update","id":"pair","paused":false})
    );
    assert_eq!(p.other_group_tracks("keys"), ["other"]);
    p.tracks.remove(0);
    assert!(p.other_group_tracks("keys").is_empty());
    assert!(p.other_group_tracks("other").is_empty());
}

fn frame(
    ctx: &Context,
    doc: &Document,
    events: Vec<Event>,
) -> (Option<Value>, Vec<(String, Pos2)>) {
    let mut request = None;
    let mut output = ctx.run_ui(
        RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(760., 590.))),
            events,
            ..Default::default()
        },
        |ui| {
            if let Some(value) = show(
                ui,
                Id::new("groups"),
                doc,
                doc.project.as_ref().unwrap(),
                false,
            ) {
                request = Some(value);
            }
        },
    );
    output.textures_delta.clear();
    let labels = output
        .shapes
        .iter()
        .filter_map(|s| match &s.shape {
            Shape::Text(t) => Some((t.galley.text().to_owned(), t.pos + t.galley.size() * 0.5)),
            _ => None,
        })
        .collect();
    (request, labels)
}

fn click(ctx: &Context, doc: &Document, name: &str) -> Option<Value> {
    frame(ctx, doc, vec![]);
    let (_, labels) = frame(ctx, doc, vec![]);
    let pos = labels
        .iter()
        .rev()
        .find(|(text, _)| text == name)
        .unwrap()
        .1;
    let pointer = |pressed| {
        vec![
            Event::PointerMoved(pos),
            Event::PointerButton {
                pos,
                pressed,
                button: PointerButton::Primary,
                modifiers: Modifiers::NONE,
            },
        ]
    };
    assert!(frame(ctx, doc, pointer(true)).0.is_none());
    frame(ctx, doc, pointer(false)).0
}

#[test]
fn checking_members_and_colors_is_local_until_apply_and_stale_drafts_are_discarded() {
    let (mut doc, _) = document();
    let p = doc.project.as_ref().unwrap();
    let ctx = Context::default();
    let id = Id::new("groups");
    let open = || {
        let draft = Draft::new(p, doc.revision, &p.tracks[0], None);
        ctx.data_mut(|d| d.insert_temp(id, draft));
    };
    open();
    assert!(click(&ctx, &doc, "Keys  ·  other").is_none());
    assert!(click(&ctx, &doc, "Color").is_none());
    let command = click(&ctx, &doc, "Create track group").unwrap();
    assert_eq!(command["revision"], doc.revision);
    assert_eq!(command["group"]["tracks"], json!(["keys", "other"]));
    assert_eq!(
        command["group"]["links"],
        json!(["gain", "pan", "mute", "solo", "color"])
    );
    assert!(frame(&ctx, &doc, vec![]).0.is_none());
    open();
    doc.revision += 1;
    assert!(frame(&ctx, &doc, vec![]).0.is_none());
    assert!(ctx.data(|d| d.get_temp::<Draft>(id)).is_none());
}
