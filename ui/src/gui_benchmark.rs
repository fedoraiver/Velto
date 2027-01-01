//! Opt-in, in-memory studio experiments. No Application, Remote or keyboard worker.
mod acceptance;
mod pixels;

use super::{Document, Status, Studio, style, tr};
use egui::*;
use serde_json::{Value, json};
use std::time::Instant;
use velto_protocol::{Clip, Note, Project, Sound, Track};

const TRACKS: usize = 24;
const CLIPS: usize = 12;
const NOTES: usize = 64;
const SIZE: Vec2 = vec2(1360., 850.);

fn document() -> Document {
    let tracks = (0..TRACKS)
        .map(|row| Track {
            mix_uid: None,
            key_maps: Default::default(),
            midi_chain: Vec::new(),
            frozen_clips: vec![],
            versions: vec![],
            inserts: vec![],
            sends: vec![],
            midi_channel: None,
            id: format!("t{row}"),
            name: format!("Track {row:02}"),
            color: [80 + row as u8 * 4, 160, 202],
            sound: Sound::Sine,
            gain_db: 0.,
            pan: 0.,
            mute: false,
            solo: false,
            output: None,
            automation: vec![],
            line: 0,
            clips: (0..CLIPS)
                .map(|col| Clip {
                    media: None,
                    uid: format!("t{row}-c{col}"),
                    id: format!("c{col}"),
                    pattern: format!("p{row}"),
                    start: col as f64 * 16.,
                    length: 16.,
                    line: 0,
                    pattern_line: 0,
                    notes: (0..NOTES)
                        .map(|i| Note {
                            id: format!("t{row}-c{col}-n{i}"),
                            source_id: format!("p{row}-n{i}"),
                            start: i as f64 * 0.25,
                            length: 0.1875,
                            midi: 54 + ((i * 5 + row) % 13) as u8,
                            velocity: 64 + i as u8,
                        })
                        .collect(),
                })
                .collect(),
        })
        .collect();
    Document {
        file: "synthetic.velto".into(),
        revision: 7,
        source: String::new(),
        error: None,
        project: Some(Project {
            media: vec![],
            id: "synthetic".into(),
            id_persisted: true,
            title: "Dense fixture".into(),
            tempo: 120.,
            meter: (4, 4),
            bars: CLIPS as u32 * 4,
            time_map: Default::default(),
            track_groups: Vec::new(),
            instrument_parts: Vec::new(),
            mix_snapshots: Vec::new(),
            parameter_macros: Vec::new(),
            modulation: Default::default(),
            vcas: Vec::new(),
            curves: Default::default(),
            sections: vec![],
            tracks,
        }),
    }
}

fn input(id: ViewportId, size: Vec2, dpi: f32, time: f64, focused: bool) -> RawInput {
    let mut raw = RawInput {
        viewport_id: id,
        screen_rect: Some(Rect::from_min_size(Pos2::ZERO, size)),
        time: Some(time),
        focused,
        ..Default::default()
    };
    let info = raw.viewports.entry(id).or_default();
    info.native_pixels_per_point = Some(dpi);
    info.inner_rect = raw.screen_rect;
    info.focused = Some(focused);
    raw
}

struct Harness {
    ctx: Context,
    studio: Studio,
    pixels: Option<pixels::Pixels>,
    size: Vec2,
    dpi: f32,
    tick: u32,
}

struct Sample {
    output: FullOutput,
    command: Option<Value>,
    ui_ns: u128,
    texture_updates: usize,
}

impl Harness {
    fn new(size: Vec2, dpi: f32, zh: bool) -> Self {
        let ctx = Context::default();
        style(&ctx);
        let mut studio = Studio {
            doc: Some(Box::new(document())),
            state: Status {
                track: Some("t0".into()),
                clip: Some("c0".into()),
                ..Default::default()
            },
            ..Default::default()
        };
        studio.settings.zh = zh;
        Self {
            ctx,
            studio,
            pixels: None,
            size,
            dpi,
            tick: 0,
        }
    }

    fn frame(&mut self, events: Vec<Event>, focused: bool) -> Sample {
        let mut raw = input(
            ViewportId::ROOT,
            self.size,
            self.dpi,
            self.tick as f64 / 60.,
            focused,
        );
        self.tick += 1;
        raw.events = events;
        let mut command = None;
        let start = Instant::now();
        let mut output = self.ctx.run_ui(raw, |ui| {
            let request = CentralPanel::default()
                .frame(Frame::new().fill(self.studio.desktop.theme.bg))
                .show(ui, |ui| self.studio.draw(ui, 0))
                .inner;
            if let Some(request) = request {
                assert!(command.replace(request).is_none(), "Duplicate command");
            }
        });
        let ui_ns = start.elapsed().as_nanos();
        let texture_updates = output.textures_delta.set.len();
        if let Some(pixels) = &self.pixels {
            pixels.upload(&output.textures_delta);
        }
        output.textures_delta.clear();
        assert_eq!(output.pixels_per_point, self.dpi);
        assert!(!self.studio.state.playing);
        Sample {
            output,
            command,
            ui_ns,
            texture_updates,
        }
    }
}

fn label(output: &FullOutput, name: &str) -> Rect {
    label_shape(output, name).1
}

fn label_shape(output: &FullOutput, name: &str) -> (usize, Rect) {
    output
        .shapes
        .iter()
        .enumerate()
        .find_map(|(index, shape)| {
            if let Shape::Text(text) = &shape.shape
                && text.galley.text() == name
            {
                let rect = text.galley.rect.translate(text.pos.to_vec2());
                return shape
                    .clip_rect
                    .contains(rect.center())
                    .then_some((index, rect));
            }
            None
        })
        .unwrap_or_else(|| panic!("Missing visible label {name:?}"))
}

fn button(pos: Pos2, pressed: bool) -> Vec<Event> {
    vec![
        Event::PointerMoved(pos),
        Event::PointerButton {
            pos,
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        },
    ]
}

impl Sample {
    fn measure(self, ctx: &Context) -> Value {
        let shape_count = self.output.shapes.len();
        let start = Instant::now();
        let primitives = ctx.tessellate(self.output.shapes, self.output.pixels_per_point);
        let tessellation_ns = start.elapsed().as_nanos();
        let mut vertices = 0;
        let mut indices = 0;
        let mut mesh_bytes = 0;
        for primitive in &primitives {
            if let epaint::Primitive::Mesh(mesh) = &primitive.primitive {
                vertices += mesh.vertices.len();
                indices += mesh.indices.len();
                mesh_bytes += mesh.bytes_used();
            }
        }
        assert!(vertices > 0 && indices > 0);
        let textures = ctx.tex_manager();
        let textures = textures.read();
        json!({
            "ui_ns": self.ui_ns, "tessellation_ns": tessellation_ns,
            "shapes": shape_count, "primitives": primitives.len(),
            "vertices": vertices, "indices": indices, "mesh_bytes": mesh_bytes,
            "textures": textures.num_allocated(), "texture_updates": self.texture_updates,
            "texture_bytes": textures.allocated().map(|(_, t)| t.bytes_used()).sum::<usize>(),
        })
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Gesture {
    Scroll,
    Zoom,
    Drag,
}

fn measure(gesture: Gesture, warmups: usize, samples: usize) -> Vec<Value> {
    let mut h = Harness::new(SIZE, 1., false);
    let mut settled = FullOutput::default();
    for _ in 0..4 {
        let frame = h.frame(vec![], true);
        assert!(frame.command.is_none());
        settled = frame.output;
    }
    let origin = match gesture {
        Gesture::Zoom => label(&settled, "C4").center() + vec2(220., 0.),
        _ => label(&settled, "c1").center(),
    };
    let down = if gesture == Gesture::Drag {
        button(origin, true)
    } else {
        vec![Event::PointerMoved(origin)]
    };
    assert!(h.frame(down, true).command.is_none());

    let mut frames = Vec::with_capacity(samples);
    let mut pos = origin;
    let mut changed = false;
    for i in 0..warmups + samples {
        let forward = i % 20 < 10;
        let event = match gesture {
            Gesture::Scroll => Event::MouseWheel {
                unit: MouseWheelUnit::Point,
                delta: vec2(0., if forward { -32. } else { 32. }),
                phase: TouchPhase::Move,
                modifiers: Modifiers::NONE,
            },
            Gesture::Zoom => Event::Zoom(if forward { 1.1 } else { 1. / 1.1 }),
            Gesture::Drag => {
                pos = origin + vec2(16. + 9. * (i % 20).abs_diff(10) as f32, 0.);
                Event::PointerMoved(pos)
            }
        };
        let frame = h.frame(vec![event], true);
        assert!(frame.command.is_none(), "Unexpected command during gesture");
        if i >= warmups {
            let view = h
                .studio
                .canvas
                .context(h.studio.doc.as_ref().unwrap(), &h.studio.state);
            changed |= match gesture {
                Gesture::Scroll => {
                    view["panel"] == "arrangement"
                        && view["mouse"]["track"].is_string()
                        && view["mouse"]["track"] != "t0"
                }
                Gesture::Zoom => view["panel"] == "piano" && view["zoom"].as_f64().unwrap() > 1.2,
                Gesture::Drag => frame.output.platform_output.cursor_icon == CursorIcon::Grabbing,
            };
        }
        let data = frame.measure(&h.ctx);
        if i >= warmups {
            frames.push(data);
        }
    }
    assert!(changed, "Input did not reach the intended canvas");
    if gesture == Gesture::Drag {
        let cmd = h
            .frame(button(pos, false), true)
            .command
            .expect("Missing release command");
        assert_eq!(cmd["op"], "edit_clip");
        assert_eq!(cmd["action"], "update");
        assert_eq!(cmd["revision"], 7);
        assert_eq!(cmd["track"], "t0");
        assert_eq!(cmd["clip"], "c1");
        assert!(cmd["start"].as_f64().unwrap() > 16.);
    }
    frames
}

#[test]
#[ignore = "Run with python tools/gui_benchmark.py"]
fn frame_times() {
    let count = |name| {
        std::env::var(name)
            .expect("Use tools/gui_benchmark.py")
            .parse::<usize>()
            .unwrap()
    };
    let warmups = count("VELTO_GUI_WARMUPS");
    let samples = count("VELTO_GUI_SAMPLES");
    assert!(warmups > 0 && samples >= 20);
    let result = json!({
        "scale": {"tracks": TRACKS, "clips_per_track": CLIPS, "notes_per_clip": NOTES,
                  "width_pt": SIZE.x, "height_pt": SIZE.y, "dpi_scale": 1, "locale": "en"},
        "frames": {
            "arrangement/scroll": measure(Gesture::Scroll, warmups, samples),
            "piano/zoom": measure(Gesture::Zoom, warmups, samples),
            "arrangement/drag": measure(Gesture::Drag, warmups, samples),
        }
    });
    println!("VELTO_GUI {result}");
}
