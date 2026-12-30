use super::*;
use crate::Studio;
use velto_protocol::editor_surface::EditorSurface;

struct Window {
    ctx: Context,
    doc: Document,
    studio: Studio,
    output: egui::FullOutput,
    surface: Option<EditorSurface>,
}

impl Window {
    fn new() -> Self {
        let Rig {
            ctx, doc, mut row, ..
        } = Rig::new();
        ctx.global_style_mut(|style| style.animation_time = 0.);
        let mut studio = Studio::default();
        studio.desktop.wrapper_layout = serde_json::from_value(json!({
            "windows":{"fx":{"zoom":150}}
        }))
        .unwrap();
        row["editor_open"] = true.into();
        studio
            .settings
            .plugins
            .observe_wrapper_hosts(&json!({"ok":true,"result":{
                "revision":42,"failed":[],"hosts":[{"generation":7,"instances":[row]}]
            }}));
        studio.settings.plugins.parameters.sync(&doc);
        studio.wrapper.open("fx", 7, true);
        let mut window = Self {
            ctx,
            doc,
            studio,
            output: Default::default(),
            surface: None,
        };
        window.metrics(7, Some(340));
        for _ in 0..6 {
            window.frame(vec![]);
        }
        window
    }

    fn metrics(&mut self, generation: u64, height: Option<u32>) {
        let metrics = height.map(|height| {
            json!({
                "width":680,"height":height,"dpi":96,"scale":1.5,"scale_status":"unsupported"
            })
        });
        self.studio
            .settings
            .plugins
            .observe_wrapper_editors(&json!({"ok":true,"result":{
                "revision":42,"editors":{"fx":{"generation":generation,"editor_open":true,
                "placement_pending":false,"editor_metrics":metrics}}
            }}));
    }

    fn frame(&mut self, events: Vec<Event>) {
        let screen = Rect::from_min_size(Pos2::ZERO, vec2(1150., 720.));
        self.output = self.ctx.run_ui(
            RawInput {
                screen_rect: Some(screen),
                focused: true,
                events,
                ..Default::default()
            },
            |ui| {
                let mut work = screen;
                assert!(self.studio.wrappers(ui, &mut work, &self.doc).is_none());
                self.surface = self.studio.wrapper.geometry.finish(ui.ctx()).remove("fx");
            },
        );
        self.output.textures_delta.clear();
        assert_eq!(self.studio.wrapper.views.len(), 1);
        let view = &self.studio.wrapper.views["fx"];
        assert!(view.open && view.generation == 7 && view.request.is_none());
        assert!(
            self.ctx
                .data(|d| d.get_temp::<(u64, String)>(Id::new("velto-open-plugin")))
                .is_none()
        );
    }

    fn rect(&self) -> Rect {
        self.ctx
            .memory(|m| m.area_rect(Id::new(("wrapper-window", "fx"))))
            .unwrap()
    }

    fn label(&self, text: &str) -> Option<Pos2> {
        self.output.shapes.iter().find_map(|s| match &s.shape {
            Shape::Text(t) if t.galley.text() == text => {
                Some(t.pos + t.galley.rect.center().to_vec2())
            }
            _ => None,
        })
    }

    // Leave the release frame intact so a later repaint cannot mask a bad fit.
    fn click(&mut self, label: &str) {
        let pos = self
            .label(label)
            .unwrap_or_else(|| panic!("Missing {label}"));
        for pressed in [true, false] {
            self.frame(vec![
                Event::PointerMoved(pos),
                Event::PointerButton {
                    pos,
                    pressed,
                    button: PointerButton::Primary,
                    modifiers: Modifiers::NONE,
                },
            ]);
        }
    }

    fn load_parameters(&mut self) {
        self.click("Parameters");
        assert!(self.surface.is_none());
        let parameters = &mut self.studio.settings.plugins.parameters;
        let (ticket, request) = parameters
            .take_request()
            .expect("Query on the release frame");
        assert_eq!(request["filter"]["instance_id"], "fx");
        let rows: Vec<_> = (0..64).map(|id| json!({
            "instance_id":"fx","class_id":"demo","generation":7,"address":format!("plugin:fx:vst3_{id}"),
            "key":format!("vst3_{id}"),"type":"number","min":0.,"max":1.,"value":0.25,
            "provider":"vst3","source":id,"readable":true,"writable":false,"undoable":false,
            "declared_automatable":false,"automatable":false,"realtime":false
        })).collect();
        parameters.receive(
            ticket,
            json!({"ok":true,"result":{
                "revision":42,"total":rows.len(),"offset":0,"items":rows
            }}),
        );
        self.frame(vec![]);
        assert!(self.label("Automatable").is_some());
    }
}

#[test]
fn native_and_parameters_use_only_the_selected_body_on_release() {
    let mut w = Window::new();
    let original = w.rect();
    let layout = w.studio.desktop.wrapper_layout.clone();
    let client = w.surface.unwrap();
    assert!(client.visible && client.height >= 340);
    w.load_parameters();
    let filter = w.label("Automatable").unwrap();
    w.click("Native");
    for frame in 0..4 {
        assert!(w.label("Automatable").is_none());
        assert_eq!(
            w.studio.desktop.wrapper_layout, layout,
            "Saved layout on frame {frame}"
        );
        assert_eq!(w.rect().min, original.min, "Position on frame {frame}");
        assert_eq!(
            w.rect().height(),
            original.height(),
            "Height on frame {frame}"
        );
        assert_eq!(w.surface, Some(client), "Native slot on frame {frame}");
        let bottom_gap = w.rect().bottom() - (client.y as f32 + client.height as f32);
        assert!(
            (0.0..=12.0).contains(&bottom_gap),
            "Gap on frame {frame}: {bottom_gap}"
        );
        w.frame(vec![]);
    }
    w.click("Parameters");
    for _ in 0..3 {
        assert_eq!(w.label("Automatable"), Some(filter));
        assert!(w.surface.is_none());
        assert_eq!(w.rect(), original);
        w.frame(vec![]);
    }
    w.click("External");
    assert_eq!(w.studio.wrapper.views["fx"].mode, Mode::External);
    assert!(w.surface.is_none() && w.label("Automatable").is_none());
}

#[test]
fn missing_invalid_and_stale_metrics_cannot_place_a_placeholder() {
    let mut w = Window::new();
    let original = w.rect();
    let layout = w.studio.desktop.wrapper_layout.clone();
    let client = w.surface.unwrap();
    w.load_parameters();
    w.studio
        .wrapper
        .views
        .get_mut("fx")
        .unwrap()
        .fallback("Placement failed");
    w.frame(vec![]);
    let warning = "The editor needs a separate window.";
    assert!(w.label(warning).is_some());
    w.metrics(7, None);
    w.click("Native");
    let waiting = |w: &Window| {
        assert_eq!(w.studio.wrapper.views["fx"].mode, Mode::Native);
        assert!(w.label(warning).is_none());
        assert!(w.label("Automatable").is_none() && w.surface.is_none());
        assert_eq!(w.rect(), original);
        assert_eq!(w.studio.desktop.wrapper_layout, layout);
    };
    waiting(&w);
    for (generation, height) in [(7, 0), (6, 600)] {
        w.metrics(generation, Some(height));
        w.frame(vec![]);
        waiting(&w);
    }
    w.metrics(7, Some(340));
    w.frame(vec![]);
    assert_eq!(w.surface, Some(client));
    assert_eq!(w.rect(), original);
    assert_eq!(w.studio.desktop.wrapper_layout, layout);
}

#[test]
fn unsupported_editor_keeps_the_parameter_browser_active() {
    let mut w = Window::new();
    w.load_parameters();
    w.studio
        .settings
        .plugins
        .observe_wrapper_hosts(&json!({"ok":true,"result":{
            "revision":42,"failed":[],"hosts":[{"generation":7,
            "instances":[{"instance":"fx","editor_supported":false,"editor_open":true}]}]
        }}));
    w.frame(vec![]);
    for label in ["Native", "External"] {
        w.click(label);
        assert_eq!(w.studio.wrapper.views["fx"].mode, Mode::Parameters);
        assert!(
            w.label("No native editor. Use the parameter controls.")
                .is_some()
        );
        assert!(w.label("Automatable").is_some() && w.surface.is_none());
    }
}
