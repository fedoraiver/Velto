use super::*;
use crate::preferences::Desktop;
use serde_json::json;

const EDITORS: [Panel; 6] = [Piano, Mixer, Steps, Source, Api, Curves];

fn tabs(workspace: &mut Workspace, panel: Panel) -> &[Panel] {
    let node = workspace.root.as_mut().unwrap().containing(panel).unwrap();
    let Node::Group { tabs, .. } = node else {
        unreachable!()
    };
    tabs
}

#[test]
fn first_middle_and_last_slots_survive_detach_reload_and_return() {
    for (index, &panel) in EDITORS.iter().enumerate() {
        let mut d = Workspace::default();
        d.apply(Op::Detach(panel));
        let origin = d.windows[0].origin.unwrap();
        assert_eq!(origin.index, index);
        assert_eq!(origin.previous, index.checked_sub(1).map(|i| EDITORS[i]));
        assert_eq!(origin.next, EDITORS.get(index + 1).copied());
        let mut d: Workspace = serde_json::from_value(json!(d)).unwrap();
        d.apply(Op::Return(panel));
        assert_eq!(tabs(&mut d, panel), EDITORS);
        assert!(d.active(panel) && d.windows.is_empty() && d.valid(&Library::default()));
    }
}

#[test]
fn only_neighbors_in_the_original_group_override_the_clamped_index() {
    let mut d = Workspace::default();
    d.apply(Op::Detach(Steps));
    d.apply(Op::Hide(Transport)); // Collapse a split above the original group.
    d.apply(Op::Move(Resources, Some(Piano), Side::Tab(0)));

    let mut left = d.clone();
    left.apply(Op::Move(Source, Some(Inspector), Side::Center));
    left.apply(Op::Return(Steps));
    assert_eq!(
        tabs(&mut left, Steps),
        [Resources, Piano, Mixer, Steps, Api, Curves]
    );

    d.apply(Op::Move(Mixer, Some(Inspector), Side::Center));
    d.apply(Op::Hide(Resources));
    let mut right = d.clone();
    right.apply(Op::Return(Steps));
    assert_eq!(tabs(&mut right, Steps), [Piano, Steps, Source, Api, Curves]);

    d.apply(Op::Move(Source, Some(Mixer), Side::Center));
    let mut neither = d.clone();
    neither.apply(Op::Return(Steps));
    assert_eq!(tabs(&mut neither, Steps), [Piano, Api, Steps, Curves]);
    d.apply(Op::Hide(Api));
    d.apply(Op::Hide(Curves));
    d.apply(Op::Return(Steps));
    assert_eq!(tabs(&mut d, Steps), [Piano, Steps]);
    assert_eq!(tabs(&mut d, Mixer), [Inspector, Browser, Mixer, Source]);
}

#[test]
fn collapsed_group_is_not_reused_by_a_moved_neighbor_or_new_window() {
    let mut d = Workspace::default();
    d.apply(Op::Detach(Browser));
    assert!(!d.toggle(Browser));
    d.apply(Op::Move(Inspector, Some(Arrangement), Side::Center));
    d.apply(Op::Detach(Arrangement));
    assert!(d.toggle(Browser));
    d.apply(Op::Return(Browser));
    assert_eq!(tabs(&mut d, Browser), [Browser]);
    assert!(
        matches!(d.root.as_ref(), Some(Node::Split { vertical: false, first, .. })
        if first.contains(Browser))
    );
    d.apply(Op::Return(Arrangement));
    assert_eq!(tabs(&mut d, Arrangement), [Arrangement, Inspector]);
    assert!(d.valid(&Library::default()));
}

#[test]
fn adjacent_windows_follow_the_surviving_outer_neighbor() {
    for close in [[Mixer, Steps], [Steps, Mixer]] {
        let mut d = Workspace::default();
        d.apply(Op::Detach(Mixer));
        d.apply(Op::Detach(Steps));
        d.apply(Op::Move(Piano, Some(Inspector), Side::Center));
        d.apply(Op::Return(close[0]));
        assert_eq!(tabs(&mut d, close[0]), [close[0], Source, Api, Curves]);
        d.apply(Op::Return(close[1]));
        assert_eq!(tabs(&mut d, Steps), [Mixer, Steps, Source, Api, Curves]);
    }
}

#[test]
fn adjacent_windows_reunite_in_any_order_even_after_the_last_tab_leaves() {
    let permutations = [
        [Mixer, Steps, Source],
        [Mixer, Source, Steps],
        [Steps, Mixer, Source],
        [Steps, Source, Mixer],
        [Source, Mixer, Steps],
        [Source, Steps, Mixer],
    ];
    for original in [&EDITORS[..], &EDITORS[1..4]] {
        for detach in permutations {
            for close in permutations {
                let mut d = Workspace {
                    root: Some(Node::tabs(original)),
                    ..Workspace::default()
                };
                for p in detach {
                    d.apply(Op::Detach(p));
                }
                for p in close {
                    d.apply(Op::Return(p));
                    assert!(d.active(p) && d.valid(&Library::default()));
                    let visible: Vec<_> = original
                        .iter()
                        .copied()
                        .filter(|&tab| !d.windows.iter().any(|w| w.panel == tab))
                        .collect();
                    assert_eq!(
                        tabs(&mut d, p),
                        visible,
                        "detach {detach:?}, close {close:?}"
                    );
                }
            }
        }
    }
}

#[test]
fn custom_and_hidden_windows_keep_independent_origins_in_named_layouts() {
    let mut desktop = Desktop::load(json!({
        "panels": {"last_id": 9, "items": {
            "9": {"name": "Notes", "columns": 1, "base": null, "last_control": 0, "controls": []}
        }}
    }))
    .unwrap();
    let note = Custom(9);
    let d = &mut desktop.workspace;
    d.apply(Op::Move(note, Some(Piano), Side::Tab(2)));
    d.apply(Op::Detach(note));
    d.windows[0].pinned = true;
    assert!(!d.toggle(note));
    d.apply(Op::Detach(Mixer));
    desktop.layouts.insert("Edit".into(), d.clone());
    assert!(d.toggle(note));
    d.apply(Op::Move(note, Some(Browser), Side::Tab(1)));
    d.apply(Op::Detach(note));

    let mut restored = Desktop::load(json!(desktop)).unwrap();
    let d = &mut restored.workspace;
    d.apply(Op::Return(note));
    d.apply(Op::Return(Mixer));
    assert_eq!(tabs(d, note), [Inspector, note, Browser]);
    assert_eq!(tabs(d, Mixer), EDITORS);

    restored.workspace = restored.layouts["Edit"].clone();
    let d = &mut restored.workspace;
    d.apply(Op::Return(Mixer));
    assert!(!d.visible(note));
    assert!(d.toggle(note) && d.windows[0].pinned);
    d.apply(Op::Return(note));
    assert_eq!(
        tabs(d, note),
        [Piano, Mixer, note, Steps, Source, Api, Curves]
    );
    assert!(d.valid(&restored.panels));
}

#[test]
fn stale_close_cannot_override_a_drop_hide_or_disable() {
    let mut d = Workspace::default();
    d.apply(Op::Detach(Steps));
    d.apply(Op::Move(Steps, Some(Browser), Side::Tab(0)));
    d.apply(Op::Return(Steps));
    assert_eq!(tabs(&mut d, Steps), [Steps, Inspector, Browser]);
    d.apply(Op::Detach(Steps));
    assert!(!d.toggle(Steps));
    d.apply(Op::Return(Steps));
    assert!(!d.visible(Steps));
    assert!(d.toggle(Steps));
    d.apply(Op::Return(Steps));
    assert_eq!(tabs(&mut d, Steps), [Steps, Inspector, Browser]);
    d.apply(Op::Hide(Steps));
    d.apply(Op::Return(Steps));
    assert!(!d.visible(Steps));
    d.apply(Op::Detach(Steps));
    d.apply(Op::Hide(Steps));
    d.disabled.push(Steps);
    d.apply(Op::Return(Steps));
    assert!(!d.visible(Steps) && d.valid(&Library::default()));
}

#[test]
fn duplicate_group_ids_and_invalid_neighbors_fail_layout_validation() {
    let mut d = Workspace::default();
    d.apply(Op::Detach(Mixer));
    let origin = d.windows[0].origin.unwrap();
    let library = Library::default();
    for bad in [Mixer, Steps, Custom(77)] {
        d.windows[0].origin.as_mut().unwrap().previous = Some(bad);
        assert!(!d.valid(&library));
    }
    d.windows[0].origin = Some(origin);
    let Some(Node::Group { id, .. }) = d.root.as_mut().unwrap().containing(Browser) else {
        unreachable!()
    };
    *id = Some(origin.group);
    assert!(!d.valid(&library));
}

#[test]
fn older_layouts_with_one_anchor_still_return_to_the_saved_group() {
    let mut d: Workspace = serde_json::from_value(json!({
        "root": {"Group": {"tabs": ["Inspector", "Browser"], "active": "Browser"}},
        "windows": [{"panel": "Mixer", "pinned": false, "size": vec2(420., 320.),
            "pos": null, "previous_tab": "Inspector"}]
    }))
    .unwrap();
    assert!(d.valid(&Library::default()));
    d.apply(Op::Return(Mixer));
    assert_eq!(tabs(&mut d, Mixer), [Inspector, Browser, Mixer]);
}
