//! In-memory textures and same-process mailboxes. No capture thread or renderer.
use super::*;
use crate::wrapper::{Mode, Wrapper};

fn retained_image(ctx: &Context, client: &mut Client) -> egui::TextureId {
    let image = egui::ColorImage::new([1, 1], vec![Color32::WHITE]);
    let texture = ctx.load_texture("Mock editor", image, TextureOptions::LINEAR);
    let id = texture.id();
    client.image = Some(texture);
    client.requested = Some([1, 1]);
    client.pass = Some(Pass {
        layer: LayerId::background(),
        rect: Rect::EVERYTHING,
        id: Id::new("mock-editor"),
        hover: false,
        events: vec![Event::PointerGone],
        pointer: None,
        modifiers: Modifiers::NONE,
        time: 0.,
    });
    id
}

#[test]
fn texture_lifetime_reopen_and_project_clear_release_retained_images_and_input() {
    let ctx = Context::default();
    let textures = ctx.tex_manager();
    let baseline = textures.read().num_allocated();
    let mut wrapper = Wrapper::default();
    for generation in 1..=64 {
        wrapper.open("fx", generation, true);
        let view = wrapper.views.get_mut("fx").unwrap();
        let client = &mut view.texture;
        assert!(client.image.is_none() && client.requested.is_none() && client.pass.is_none());
        let id = retained_image(&ctx, client);
        assert!(textures.read().meta(id).is_some());
        match generation % 4 {
            0 => wrapper.clear(),
            1 => wrapper.open("fx", generation + 1, true),
            2 => view.set_mode(Mode::Parameters),
            _ => assert!(client.finish(&ctx, None, true)),
        }
        assert!(textures.read().meta(id).is_none());
        assert_eq!(textures.read().num_allocated(), baseline);
        if let Some(view) = wrapper.views.get("fx") {
            assert!(view.texture.requested.is_none() && view.texture.pass.is_none());
        }
    }
}

#[test]
fn texture_lifetime_hidden_backdrop_expires_when_it_stops_being_painted() {
    let ctx = Context::default();
    let mut client = Client::default();
    let id = retained_image(&ctx, &mut client);
    let mut hidden = EditorSurface {
        x: 0,
        y: 0,
        width: 0,
        height: 0,
        visible: false,
        scroll_x: 0,
        scroll_y: 0,
        scale: 1.,
        occlusions: Default::default(),
        stream: None,
    };
    assert!(client.finish(&ctx, Some(&mut hidden), true));
    assert!(client.pass.is_none() && client.requested.is_none());
    assert_eq!(client.image.as_ref().map(TextureHandle::id), Some(id));
    assert!(client.finish(&ctx, Some(&mut hidden), true));
    assert!(client.image.is_none());
    assert!(ctx.tex_manager().read().meta(id).is_none());
}

fn visible() -> EditorSurface {
    EditorSurface {
        x: 0,
        y: 0,
        width: 1,
        height: 1,
        visible: true,
        scroll_x: 0,
        scroll_y: 0,
        scale: 1.,
        occlusions: Default::default(),
        stream: None,
    }
}

#[test]
fn texture_lifetime_reopen_after_confirmed_close_revokes_the_same_generation() {
    let ctx = Context::default();
    let mut wrapper = Wrapper::default();
    wrapper.open("fx", 7, true);
    let view = wrapper.views.get_mut("fx").unwrap();
    let mut surface = visible();
    view.texture.requested = Some([1, 1]);
    assert!(view.texture.finish(&ctx, Some(&mut surface), true));
    let first = surface.stream.unwrap();
    let peer = Mailbox::connect(first.nonce, [1, 1], std::process::id()).unwrap();
    let image = retained_image(&ctx, &mut view.texture);
    for (generation, pending) in [(6, false), (7, true)] {
        assert!(!view.observe(&serde_json::json!({
            "generation": generation, "editor_open": false, "pending": pending
        })));
        assert!(!peer.closed());
        assert!(ctx.tex_manager().read().meta(image).is_some());
    }
    let closed = serde_json::json!({"generation":7,"editor_open":false,"pending":false});
    assert!(!view.observe(&closed));
    // An open can follow the close observation before the next layout pass.
    wrapper.open("fx", 7, true);
    let client = &mut wrapper.views.get_mut("fx").unwrap().texture;
    assert!(peer.closed());
    assert!(ctx.tex_manager().read().meta(image).is_none());
    assert!(client.pass.is_none() && client.requested.is_none());
    client.requested = Some([1, 1]);
    assert!(client.finish(&ctx, Some(&mut surface), true));
    assert_ne!(first.nonce, surface.stream.unwrap().nonce);
    assert!(!client.presented([1, 1], 1.));
}

#[test]
fn texture_lifetime_tab_switch_preserves_unaffected_streams() {
    switch_tabs([1, 1], 64);
}

#[test]
#[ignore = "Reserves the entire process-wide frame budget. Run this test alone."]
fn texture_lifetime_full_budget_tab_switch_is_independent_of_id_order() {
    switch_tabs([4096, 4096], 3);
}

fn switch_tabs(size: [u32; 2], rounds: usize) {
    let ctx = Context::default();
    let mut wrapper = Wrapper::default();
    for id in ["d", "e", "f", "z", "a"] {
        wrapper.open(id, 7, true);
    }
    let mut retained = None;
    let mut previous: Option<Mailbox> = None;
    for tab in ["z", "a"].into_iter().cycle().take(rounds) {
        let mut areas = std::collections::HashMap::new();
        for id in ["d", "e", "f", tab] {
            wrapper.views.get_mut(id).unwrap().texture.requested = Some(size);
            areas.insert(id.to_owned(), visible());
        }
        wrapper.finish_textures(&ctx, &mut areas);
        let stable = ["d", "e", "f"].map(|id| areas[id].stream.unwrap());
        assert_eq!(*retained.get_or_insert(stable), stable);
        if let Some(peer) = previous.take() {
            assert!(peer.closed());
        }
        let stream = areas[tab].stream.expect("the active tab must fit");
        previous = Some(Mailbox::connect(stream.nonce, size, std::process::id()).unwrap());
    }
    wrapper.clear();
    assert!(previous.unwrap().closed());
}
