//! Inspect only the synthetic frame, including the immediate child viewport.
use super::pixels::Pixels;
use super::*;
use crate::layout::{Op, Panel};
use accesskit::{Action, ActionRequest, NodeId, Role, Toggled, TreeId, TreeUpdate};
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

fn control(output: &FullOutput, caption: &str, role: Role) -> NodeId {
    let (id, node) = tree(output)
        .nodes
        .iter()
        .find(|(_, node)| node.role() == role && node.label() == Some(caption))
        .unwrap_or_else(|| panic!("Missing accessible {role:?} {caption:?}"));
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

fn snapshot(h: &Harness, name: &str, output: FullOutput, size: Vec2, captions: &[String]) -> Value {
    let ctx = &h.ctx;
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
        "unnamed_buttons": buttons.clone().filter(|(_, node)| node.label().is_none_or(str::is_empty)).count(),
        "unnamed_button_bounds": buttons
            .filter(|(_, node)| node.label().is_none_or(str::is_empty))
            .filter_map(|(_, node)| node.bounds().map(|r| [r.x0, r.y0, r.x1, r.y1]))
            .collect::<Vec<_>>(),
    });
    let meshes = if let Some(pixels) = &h.pixels {
        let meshes = ctx.tessellate(output.shapes.clone(), output.pixels_per_point);
        if h.studio.desktop.workspace.windows.is_empty() {
            let textures = ctx.tex_manager();
            let textures = textures.read();
            assert!(
                meshes.iter().any(|job| matches!(&job.primitive,
                epaint::Primitive::Mesh(mesh) if textures.meta(mesh.texture_id)
                    .is_some_and(|meta| meta.name == "velto-f-icon"))),
                "Missing studio icon in {name}"
            );
        }
        result["pixels"] = pixels.capture(ctx, name, output, size, captions, &meshes);
        meshes
    } else {
        ctx.tessellate(output.shapes, output.pixels_per_point)
    };
    // A local change detector for the clipped meshes, never a pixel or GPU checksum.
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

fn docked(size: Vec2, dpi: f32, zh: bool, name: &str, pixels: &Option<Pixels>) -> Value {
    let mut h = Harness::new(size, dpi, zh);
    h.pixels = pixels.clone();
    h.ctx.enable_accesskit();
    let caption = tr(zh, "Piano roll");
    assert_eq!(caption != "Piano roll", zh);
    let mut output = FullOutput::default();
    for _ in 0..4 {
        let sample = h.frame(vec![], true);
        assert!(sample.command.is_none());
        output = sample.output;
    }
    let id = control(&output, &caption, Role::Button);
    let frame = h.frame(vec![request(id, Action::Focus)], true);
    assert!(frame.command.is_none());
    assert_eq!(tree(&frame.output).focus, id);
    let mut labels = vec![tr(zh, "File"), tr(zh, "Arrangement"), caption];
    if pixels.is_some() {
        labels.extend(["Settings", "Inspector", "Browser"].map(|key| tr(zh, key)));
    }
    let mut result = snapshot(&h, name, frame.output, size, &labels);
    if pixels.is_some() && size.x == 780. {
        result["optional_elisions"] = json!([tr(zh, "Inspector"), tr(zh, "Browser")]);
    }
    let click = h.frame(vec![request(id, Action::Click)], true);
    assert!(click.command.is_none());
    assert_eq!(h.studio.focus, Some(Panel::Piano));
    assert_eq!(h.studio.views[0]["pianoRollFocus"], true);
    result
}

fn long_labels(zh: bool, name: &str, pixels: &Pixels) -> Value {
    let size = vec2(780., 540.);
    let mut h = Harness::new(size, 1., zh);
    h.pixels = Some(pixels.clone());
    h.ctx.enable_accesskit();
    let track = format!(
        "{} 01 / {} / {}",
        tr(zh, "Piano roll"),
        tr(zh, "Arrangement"),
        tr(zh, "Mixer")
    );
    let title = format!("{track} - ").repeat(4);
    let project = h.studio.doc.as_mut().unwrap().project.as_mut().unwrap();
    project.title = title.clone();
    project.tracks[1].name = track.clone();
    let mut output = FullOutput::default();
    for _ in 0..4 {
        let sample = h.frame(vec![], true);
        assert!(sample.command.is_none());
        output = sample.output;
    }
    let settings = tr(zh, "Settings");
    let browser = control(&output, &tr(zh, "Browser"), Role::Button);
    assert!(label(&output, &title).right() < label(&output, &settings).left());
    let mut result = snapshot(
        &h,
        name,
        output,
        size,
        &[title.clone(), track.clone(), settings],
    );
    result["expected_elisions"] = json!([title, track]);
    let click = h.frame(vec![request(browser, Action::Click)], true);
    assert!(click.command.is_none());
    assert_eq!(h.studio.focus, Some(Panel::Browser));
    assert!(h.studio.desktop.workspace.active(Panel::Browser));
    result
}

fn detached(zh: bool, locale: &str, pixels: &Option<Pixels>, snapshots: &mut Value) {
    let mut h = Harness::new(SIZE, 1., zh);
    h.pixels = pixels.clone();
    h.ctx.enable_accesskit();
    h.ctx.set_embed_viewports(false);
    h.studio.desktop.keys.clear();
    h.studio.desktop.workspace.apply(Op::Detach(Panel::Piano));
    let size = vec2(640., 420.);
    let pos = pos2(-720., 60.);
    h.studio.desktop.workspace.windows[0].size = size;
    let focus = Rc::new(Cell::new(false));
    let events = Rc::new(RefCell::new(Vec::new()));
    let child = Rc::new(RefCell::new(FullOutput::default()));
    let scale = Rc::new(Cell::new(2.));
    let dpi = scale.clone();
    let builder = Rc::new(RefCell::new(ViewportBuilder::default()));
    let captured = builder.clone();
    let child_pixels = pixels.clone();
    let (focused, queue, output) = (focus.clone(), events.clone(), child.clone());
    Context::set_immediate_viewport_renderer(move |ctx, viewport| {
        let id = viewport.ids.this;
        assert_eq!(id, Panel::Piano.viewport());
        if let Some(initial_size) = viewport.builder.inner_size {
            assert_eq!(initial_size, size);
        }
        captured.replace(viewport.builder);
        let mut raw = input(id, size, dpi.get(), ctx.input(|i| i.time), focused.get());
        let info = raw.viewports.get_mut(&id).unwrap();
        info.parent = Some(ViewportId::ROOT);
        info.inner_rect = Some(Rect::from_min_size(pos + vec2(8., 30.), size));
        info.outer_rect = Some(Rect::from_min_size(pos, size + vec2(16., 38.)));
        raw.events = queue.take();
        let mut frame = ctx.run_ui(raw, viewport.viewport_ui_cb);
        if let Some(pixels) = &child_pixels {
            pixels.upload(&frame.textures_delta);
        }
        frame.textures_delta.clear();
        assert_eq!(frame.pixels_per_point, dpi.get());
        output.replace(frame);
    });
    for active in [false, false, true, true] {
        focus.set(active);
        h.tick += 6;
        assert!(h.frame(vec![], !active).command.is_none());
        let views = &h.studio.views;
        assert_eq!(views.len(), 2);
        assert_eq!(views[0]["window"], "main");
        assert_eq!(views[0]["windowFocus"], !active);
        assert_eq!(views[1]["window"], "detached:piano");
        assert_eq!(views[1]["windowFocus"], active);
        assert_eq!(views[1]["pianoRollFocus"], true);
    }
    assert_eq!(builder.borrow().window_level, Some(WindowLevel::Normal));
    let pin = tr(zh, "Always on top");
    assert_eq!(pin != "Always on top", zh);
    let id = control(&child.borrow(), &pin, Role::CheckBox);
    events.replace(vec![request(id, Action::Focus)]);
    assert!(h.frame(vec![], false).command.is_none());
    assert_eq!(tree(&child.borrow()).focus, id);
    h.studio.saved = Some(h.studio.desktop.clone());
    assert!(!h.studio.can_save());
    events.replace(vec![request(id, Action::Click)]);
    let pinned = h.frame(vec![], false);
    assert!(pinned.command.is_none());
    assert!(h.studio.can_save());
    assert!(h.studio.desktop.workspace.windows[0].pinned);
    assert!(
        pinned.output.viewport_output[&Panel::Piano.viewport()]
            .commands
            .iter()
            .any(|cmd| matches!(cmd, ViewportCommand::WindowLevel(WindowLevel::AlwaysOnTop)))
    );

    // Recreate both the studio and egui memory. Only desktop JSON survives.
    let saved = serde_json::to_value(&h.studio.desktop).unwrap();
    let mut h = Harness::new(SIZE, 1., zh);
    h.pixels = pixels.clone();
    h.ctx.enable_accesskit();
    h.ctx.set_embed_viewports(false);
    h.studio.desktop = crate::Desktop::load(saved).unwrap();
    assert!(h.studio.desktop.keys.is_empty());
    let restarted = h.frame(vec![], false);
    assert!(restarted.command.is_none());
    assert_eq!(
        builder.borrow().window_level,
        Some(WindowLevel::AlwaysOnTop)
    );
    assert_eq!(
        builder.borrow().position,
        if cfg!(windows) { None } else { Some(pos) }
    );
    assert_eq!(
        restarted.output.viewport_output[&Panel::Piano.viewport()]
            .commands
            .iter()
            .filter(|cmd| matches!(cmd, ViewportCommand::OuterPosition(_)))
            .count(),
        usize::from(cfg!(windows))
    );
    let restored = h.studio.desktop.workspace.windows[0].clone();
    assert!(h.frame(vec![], false).command.is_none());
    let id = control(&child.borrow(), &pin, Role::CheckBox);
    assert!(
        tree(&child.borrow())
            .nodes
            .iter()
            .any(|(key, node)| *key == id && node.toggled() == Some(Toggled::True))
    );
    scale.set(1.25);
    assert!(h.frame(vec![], false).command.is_none());
    let dock = tr(zh, "Dock");
    assert_eq!(dock != "Dock", zh);
    let labels = [dock.clone(), pin.clone(), "C4".into()];
    if pixels.is_some() {
        let name = format!("{locale}/restored-pinned@1.25");
        snapshots[&name] = snapshot(&h, &name, child.borrow().clone(), size, &labels);
    }
    let id = control(&child.borrow(), &pin, Role::CheckBox);
    events.replace(vec![request(id, Action::Click)]);
    let unpinned = h.frame(vec![], false);
    assert!(unpinned.command.is_none());
    let window = &h.studio.desktop.workspace.windows[0];
    assert_eq!(
        (window.size, window.pos, window.pinned),
        (size, Some(pos), false)
    );
    assert!(
        unpinned.output.viewport_output[&Panel::Piano.viewport()]
            .commands
            .iter()
            .any(|cmd| matches!(cmd, ViewportCommand::WindowLevel(WindowLevel::Normal)))
    );
    scale.set(2.);
    assert!(h.frame(vec![], false).command.is_none());
    let id = control(&child.borrow(), &dock, Role::Button);
    events.replace(vec![request(id, Action::Focus)]);
    assert!(h.frame(vec![], false).command.is_none());
    assert_eq!(tree(&child.borrow()).focus, id);
    let name = format!("{locale}/detached");
    let mut result = snapshot(&h, &name, child.take(), size, &labels);
    result["restored_position_pt"] = json!(restored.pos);
    result["restored_pinned"] = json!(restored.pinned);
    events.replace(vec![request(id, Action::Click)]);
    assert!(h.frame(vec![], false).command.is_none());
    assert!(h.studio.desktop.workspace.windows.is_empty());
    assert!(h.frame(vec![], true).command.is_none());
    assert_eq!(h.studio.views.len(), 1);
    assert_eq!(h.studio.views[0]["pianoRollFocus"], true);
    assert_eq!(h.studio.views[0]["windowFocus"], true);
    snapshots[name] = result;
}

#[test]
#[ignore = "Run with python tools/gui_benchmark.py --check-only"]
fn visual_acceptance() {
    let mut snapshots = json!({});
    let pixels = Pixels::from_env();
    for (locale, zh) in [("en", false), ("zh-CN", true)] {
        for (size, dpi) in [
            (vec2(780., 540.), 1.),
            (SIZE, 1.),
            (SIZE, 1.25),
            (SIZE, 2.),
            (vec2(1920., 1080.), 2.),
        ] {
            let name = format!("{locale}/{}x{}@{dpi}", size.x, size.y);
            snapshots[&name] = docked(size, dpi, zh, &name, &pixels);
        }
        detached(zh, locale, &pixels, &mut snapshots);
        if let Some(pixels) = &pixels {
            let name = format!("{locale}/long-labels");
            snapshots[&name] = long_labels(zh, &name, pixels);
        }
    }
    println!("VELTO_GUI {snapshots}");
}
