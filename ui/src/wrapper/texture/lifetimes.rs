//! Only the in-memory texture manager is needed. No native stream or renderer.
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
