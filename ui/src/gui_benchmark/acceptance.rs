//! Inspect only the synthetic frame, including the immediate child viewport.
use super::*;
use crate::layout::{Op, Panel};
use accesskit::{Action, ActionRequest, NodeId, Role, TreeId, TreeUpdate};
use std::{
    cell::{Cell, RefCell},
    hash::{DefaultHasher, Hash, Hasher},
    rc::Rc,
};

fn tree(output: &FullOutput) -> &TreeUpdate {
    output
        .platform_output
        .accesskit_update
        .as_ref()
        .expect("Missing AccessKit tree")
}

fn control(output: &FullOutput, caption: &str) -> NodeId {
    let (id, node) = tree(output)
        .nodes
        .iter()
        .find(|(_, node)| node.role() == Role::Button && node.label() == Some(caption))
        .unwrap_or_else(|| panic!("Missing accessible button {caption:?}"));
    assert!(node.supports_action(Action::Focus) && node.supports_action(Action::Click));
    let bounds = node.bounds().unwrap();
    let center = label(output, caption).center();
    assert!((bounds.x0..=bounds.x1).contains(&f64::from(center.x)));
    assert!((bounds.y0..=bounds.y1).contains(&f64::from(center.y)));
    *id
}

fn request(target_node: NodeId, action: Action) -> Event {
    Event::AccessKitActionRequest(ActionRequest {
        target_tree: TreeId::ROOT,
        target_node,
        action,
        data: None,
    })
}

fn snapshot(ctx: &Context, output: FullOutput, size: Vec2, captions: &[String]) -> Value {
    let mut labels = json!({});
    for caption in captions {
        let rect = label(&output, caption);
        assert!(
            Rect::from_min_size(Pos2::ZERO, size).contains_rect(rect),
            "{caption:?} outside viewport"
        );
        labels[caption] = json!(rect);
    }
    let glyphs = ctx.fonts_mut(|fonts| {
        captions
            .iter()
            .all(|s| fonts.has_glyphs(&FontId::proportional(13.), s))
    });
    let nodes = &tree(&output).nodes;
    let buttons = nodes.iter().filter(|(_, node)| node.role() == Role::Button);
    let mut result = json!({
        "size_pt": size, "pixels_per_point": output.pixels_per_point, "labels": labels,
        "glyphs_available": glyphs, "accesskit_nodes": nodes.len(),
        "buttons": buttons.clone().count(),
        "unnamed_buttons": buttons.filter(|(_, node)| node.label().is_none_or(str::is_empty)).count(),
    });
    // A local change detector for the clipped meshes, never a pixel or GPU checksum.
    let meshes = ctx.tessellate(output.shapes, output.pixels_per_point);
    assert!(!meshes.is_empty());
    let mut hash = DefaultHasher::new();
    let bits = |p: Pos2| [p.x.to_bits(), p.y.to_bits()];
    for item in &meshes {
        assert!(item.clip_rect.is_finite());
        let epaint::Primitive::Mesh(mesh) = &item.primitive else {
            panic!("Unexpected paint callback");
        };
        assert!(mesh.is_valid());
        for point in [item.clip_rect.min, item.clip_rect.max] {
            bits(point).hash(&mut hash);
        }
        mesh.texture_id.hash(&mut hash);
        mesh.indices.hash(&mut hash);
        for vertex in &mesh.vertices {
            assert!(vertex.pos.is_finite() && vertex.uv.is_finite());
            bits(vertex.pos).hash(&mut hash);
            bits(vertex.uv).hash(&mut hash);
            vertex.color.hash(&mut hash);
        }
    }
    result["primitives"] = json!(meshes.len());
    result["mesh_hash"] = json!(format!("{:016x}", hash.finish()));
    result
}

fn docked(size: Vec2, dpi: f32, zh: bool) -> Value {
    let mut h = Harness::new(size, dpi, zh);
    h.ctx.enable_accesskit();
    let caption = tr(zh, "Piano roll");
    assert_eq!(caption != "Piano roll", zh);
    let mut output = FullOutput::default();
    for _ in 0..4 {
        let sample = h.frame(vec![], true);
        assert!(sample.command.is_none());
        output = sample.output;
    }
    let id = control(&output, &caption);
    let frame = h.frame(vec![request(id, Action::Focus)], true);
    assert!(frame.command.is_none());
    assert_eq!(tree(&frame.output).focus, id);
    let result = snapshot(
        &h.ctx,
        frame.output,
        size,
        &[tr(zh, "File"), tr(zh, "Arrangement"), caption],
    );
    let click = h.frame(vec![request(id, Action::Click)], true);
    assert!(click.command.is_none());
    assert_eq!(h.studio.focus, Some(Panel::Piano));
    assert_eq!(h.studio.views[0]["pianoRollFocus"], true);
    result
}

fn detached(zh: bool) -> Value {
    let mut h = Harness::new(SIZE, 1., zh);
    h.ctx.enable_accesskit();
    h.ctx.set_embed_viewports(false);
    h.studio.desktop.workspace.apply(Op::Detach(Panel::Piano));
    let size = vec2(640., 420.);
    h.studio.desktop.workspace.windows[0].size = size;
    let focus = Rc::new(Cell::new(false));
    let events = Rc::new(RefCell::new(Vec::new()));
    let child = Rc::new(RefCell::new(FullOutput::default()));
    let (focused, queue, output) = (focus.clone(), events.clone(), child.clone());
    Context::set_immediate_viewport_renderer(move |ctx, viewport| {
        let id = viewport.ids.this;
        assert_eq!(id, Panel::Piano.viewport());
        assert_eq!(viewport.builder.inner_size, Some(size));
        let mut raw = input(id, size, 2., ctx.input(|i| i.time), focused.get());
        raw.viewports.get_mut(&id).unwrap().parent = Some(ViewportId::ROOT);
        raw.events = queue.take();
        let mut frame = ctx.run_ui(raw, viewport.viewport_ui_cb);
        frame.textures_delta.clear();
        assert_eq!(frame.pixels_per_point, 2.);
        output.replace(frame);
    });
    for active in [false, false, true, true] {
        focus.set(active);
        assert!(h.frame(vec![], !active).command.is_none());
        let views = &h.studio.views;
        assert_eq!(views.len(), 2);
        assert_eq!(views[0]["window"], "main");
        assert_eq!(views[0]["windowFocus"], !active);
        assert_eq!(views[1]["window"], "detached:piano");
        assert_eq!(views[1]["windowFocus"], active);
        assert_eq!(views[1]["pianoRollFocus"], true);
    }
    let dock = tr(zh, "Dock");
    let id = control(&child.borrow(), &dock);
    events.replace(vec![request(id, Action::Focus)]);
    assert!(h.frame(vec![], false).command.is_none());
    assert_eq!(tree(&child.borrow()).focus, id);
    let result = snapshot(
        &h.ctx,
        child.take(),
        size,
        &[dock, tr(zh, "Always on top"), "C4".into()],
    );
    events.replace(vec![request(id, Action::Click)]);
    assert!(h.frame(vec![], false).command.is_none());
    assert!(h.studio.desktop.workspace.windows.is_empty());
    assert!(h.frame(vec![], true).command.is_none());
    assert_eq!(h.studio.views.len(), 1);
    assert_eq!(h.studio.views[0]["pianoRollFocus"], true);
    assert_eq!(h.studio.views[0]["windowFocus"], true);
    result
}

#[test]
#[ignore = "Run with python tools/gui_benchmark.py --check-only"]
fn visual_acceptance() {
    let mut snapshots = json!({});
    for (locale, zh) in [("en", false), ("zh-CN", true)] {
        for (size, dpi) in [
            (vec2(780., 540.), 1.),
            (SIZE, 1.),
            (SIZE, 1.25),
            (SIZE, 2.),
            (vec2(1920., 1080.), 2.),
        ] {
            let name = format!("{locale}/{}x{}@{dpi}", size.x, size.y);
            snapshots[name] = docked(size, dpi, zh);
        }
        snapshots[format!("{locale}/detached")] = detached(zh);
    }
    println!("VELTO_GUI {snapshots}");
}
