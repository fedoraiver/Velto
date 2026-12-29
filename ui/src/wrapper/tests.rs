use super::*;

fn area(x: i32) -> EditorSurface {
    EditorSurface {
        x,
        y: 8,
        width: 320,
        height: 240,
        visible: true,
        scale: 1.25,
    }
}

#[test]
fn coalesced_positions_are_scoped_to_the_revision_and_worker() {
    let mut v = View {
        open: true,
        mode: Mode::Native,
        generation: 7,
        ..Default::default()
    };
    let first = v.desired(10, Some(area(1))).unwrap();
    v.pending = Some((3, first));
    assert!(v.desired(10, Some(area(8))).is_none());
    let ok = json!({"ok":true,"result":{"revision":10,"generation":7,"pending":true}});
    v.acknowledge(2, &ok);
    assert!(v.pending.is_some());
    v.acknowledge(3, &ok);
    assert!(v.desired(10, Some(area(1))).is_none());
    assert!(v.desired(11, Some(area(1))).is_some());
    assert_eq!(v.desired(10, Some(area(9))).unwrap().surface, Some(area(9)));
    assert!(!v.desired(10, None).unwrap().surface.unwrap().visible);
}

#[test]
fn native_failure_falls_back_without_reopening_or_repeating_a_rejection() {
    let mut v = View {
        open: true,
        mode: Mode::Native,
        generation: 7,
        ..Default::default()
    };
    let first = v.desired(10, Some(area(1))).unwrap();
    v.pending = Some((3, first));
    v.acknowledge(
        3,
        &json!({"ok":false,"code":"unsupported","error":"standalone"}),
    );
    assert_eq!(v.mode, Mode::External);
    assert_eq!(v.failure.as_deref(), Some("standalone"));
    assert!(v.desired(10, Some(area(3))).is_none());
    v.open = false;
    assert!(v.desired(11, None).is_none());
}

#[test]
fn workspace_close_restores_only_the_original_view_and_disconnect_forgets_it() {
    let mut wrappers = Wrapper::default();
    wrappers.open("fx", 7, true);
    wrappers.open("fx", 7, true);
    wrappers.open("other", 8, false);
    assert_eq!(wrappers.views.len(), 2);
    wrappers.close("fx", true);
    assert_eq!(wrappers.detached, vec![("fx".to_owned(), 7)]);
    wrappers.close("other", true);
    assert_eq!(wrappers.detached.len(), 1);
    wrappers.clear();
    assert!(wrappers.detached.is_empty() && wrappers.views.is_empty());
}
