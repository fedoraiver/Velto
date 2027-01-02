use super::super::FramePixels;
use super::*;
use crate::plugins::host::{EditorActivity::*, pointer::Pointer};
use std::time::{Duration, Instant};

fn window(id: usize) -> HWND {
    // Opaque identities only. No native windows or system input.
    std::ptr::without_provenance_mut(id)
}

fn event(kind: u8, code: u16, x: i16) -> Input {
    Input {
        kind,
        code,
        x,
        y: 12,
        modifiers: 0,
    }
}

fn click(x: i16) -> [Input; 2] {
    [event(Input::DOWN, 0, x), event(Input::UP, 0, x)]
}

const STUDIO: usize = 100;

struct Sim {
    first: usize,
    pixels: FramePixels,
    active: bool,
    capture: HWND,
    gone: HWND,
    disabled: HWND,
    callback: Option<fn(&mut Sim, u32)>,
    sent: Vec<(usize, u32, usize, isize)>,
    released: Vec<usize>,
    reset: bool,
    pointer: Pointer,
    now: Instant,
}

impl Sim {
    fn new(first: usize) -> Self {
        Self {
            first,
            pixels: FramePixels::new((100, 60), (100, 60)).unwrap(),
            active: true,
            capture: null_mut(),
            gone: null_mut(),
            disabled: null_mut(),
            callback: None,
            sent: vec![],
            released: vec![],
            reset: false,
            pointer: Pointer::default(),
            now: Instant::now(),
        }
    }

    fn run(&mut self, dispatch: &mut Dispatch, events: &[Input]) -> bool {
        let reset = Cell::new(false);
        let interaction = dispatch.pump(
            self,
            [100, 60],
            |apply| {
                for &ev in events {
                    apply(Some(ev));
                }
            },
            || reset.set(true),
        );
        self.reset = reset.get();
        interaction
    }

    fn messages(&self) -> Vec<(usize, u32, usize)> {
        self.sent.iter().map(|&(t, m, w, _)| (t, m, w)).collect()
    }
}

impl Windows for Sim {
    fn active_owner(&self) -> Option<HWND> {
        self.active.then_some(window(STUDIO))
    }

    fn owns(&self, target: HWND) -> bool {
        target != self.gone && [self.first, self.first + 1].contains(&(target as usize))
    }

    fn usable(&self, target: HWND) -> bool {
        self.owns(target) && target != self.disabled
    }

    fn capture(&self) -> HWND {
        self.capture
    }

    fn release(&mut self, target: HWND) {
        assert!(self.owns(target));
        assert_eq!(self.capture, target);
        self.released.push(target as usize);
        self.capture = null_mut();
    }

    fn hit(&self, ev: Input) -> Option<HWND> {
        assert!((0..100).contains(&ev.x));
        let [x, _] = self.pixels.point(ev.x, ev.y);
        Some(window(self.first + usize::from(x >= 50)))
    }

    fn point(&self, target: HWND, ev: Input) -> Option<[i32; 2]> {
        assert!(self.usable(target));
        let [x, y] = self.pixels.point(ev.x, ev.y);
        Some(if wheel(ev) {
            [x - 300, y + 200]
        } else {
            let origin = if target == window(self.first) { 5 } else { 50 };
            [x - origin, y - 10]
        })
    }

    fn scan(&self, key: u16) -> u32 {
        if key == 37 { 0xe04b } else { key.into() }
    }

    fn send(&mut self, target: HWND, message: u32, wp: usize, lp: isize) {
        assert!(self.owns(target));
        if !matches!(message, WM_KEYUP | WM_MOUSELEAVE | WM_CANCELMODE) {
            assert!(self.active && self.usable(target));
        }
        self.sent.push((target as usize, message, wp, lp));
        if let Some(callback) = self.callback {
            callback(self, message);
        }
    }

    fn preview(&mut self, down: bool) {
        self.pointer.button(self.now, true, down);
    }
}

#[test]
fn texture_relay_shared_gpu_frame_accepts_drag_and_keys_until_retirement() {
    let size = [100, 60];
    let (nonce, desktop) = Mailbox::create(size).unwrap();
    let worker = Mailbox::connect(nonce, size, std::process::id()).unwrap();
    let mut ui = Sim::new(1);
    let mut dispatch = Dispatch::default();
    let mut pump = |ui: &mut Sim, published| {
        ui.active = live_frame(&worker, published);
        dispatch.pump(ui, size, |apply| worker.drain(apply), || worker.cancel())
    };
    assert!(desktop.offer_texture(1));
    assert!(worker.accept_texture(1));
    // Writable also describes a slot that has never carried a frame.
    assert!(desktop.send(click(10)[0]));
    assert!(!pump(&mut ui, 0));
    assert!(ui.sent.is_empty());
    assert!(worker.publish_texture());
    assert!(desktop.begin_texture_read());
    assert!(desktop.finish_texture_read());
    assert_eq!(worker.sequence(), 0);

    ui.capture = window(STUDIO);
    let [down, up] = click(10);
    assert!(desktop.send(down));
    assert!(pump(&mut ui, 1));
    assert!(worker.publish_texture());
    assert!(desktop.send(Input {
        y: -6,
        ..event(Input::MOVE, 0, 10)
    }));
    assert!(pump(&mut ui, 2));
    assert!(desktop.begin_texture_read());
    ui.capture = null_mut();
    for input in [up, event(Input::KEY_DOWN, 65, 0), event(Input::CHAR, 97, 0)] {
        assert!(desktop.send(input));
    }
    assert!(pump(&mut ui, 2));
    assert_eq!(ui.sent[1].3, packed([5, -16]));
    assert_eq!(
        ui.messages(),
        [
            (1, WM_LBUTTONDOWN, 1),
            (1, WM_MOUSEMOVE, 1),
            (1, WM_LBUTTONUP, 0),
            (1, WM_KEYDOWN, 65),
            (1, WM_CHAR, 97),
        ]
    );
    ui.sent.clear();
    assert!(desktop.send(click(80)[0]));
    worker.retire_texture();
    assert!(!pump(&mut ui, 2));
    assert_eq!(ui.messages(), [(1, WM_MOUSELEAVE, 0), (1, WM_KEYUP, 65)]);

    // CPU fallback can resume only after a full publication and a new click.
    assert!(worker.publish(&[1; 100 * 60 * 4], 400));
    ui.sent.clear();
    assert!(desktop.send(event(Input::CHAR, 97, 0)));
    assert!(!pump(&mut ui, 3));
    assert!(ui.sent.is_empty());
    assert!(desktop.send(click(80)[0]));
    assert!(pump(&mut ui, 3));
    desktop.cancel();
    assert!(!pump(&mut ui, 3));
    assert_eq!(
        ui.messages(),
        [
            (2, WM_LBUTTONDOWN, 1),
            (2, WM_CANCELMODE, 0),
            (2, WM_MOUSELEAVE, 0)
        ]
    );
    drop(desktop);
    assert!(!live_frame(&worker, 3));
}

#[test]
fn texture_relay_studio_capture_keeps_the_gesture_on_the_pressed_child() {
    let mut d = Dispatch::default();
    let mut ui = Sim::new(1);
    let [down, up] = click(10);
    ui.capture = window(STUDIO);
    assert!(ui.run(&mut d, &[down]));
    assert!(ui.run(&mut d, &[event(Input::MOVE, 0, 80)]));
    assert_eq!(ui.capture, window(STUDIO));
    ui.capture = null_mut();
    assert!(!ui.run(&mut d, &[Input { x: 80, ..up }]));
    assert_eq!(
        ui.sent,
        [
            (1, WM_LBUTTONDOWN, 1, packed([5, 2])),
            (1, WM_MOUSEMOVE, 1, packed([75, 2])),
            (1, WM_LBUTTONUP, 0, packed([75, 2])),
        ]
    );
    assert!(!ui.reset && ui.released.is_empty() && !ui.pointer.held());
}

#[test]
fn texture_relay_child_capture_spans_pumps_only_while_queues_are_isolated() {
    use super::super::super::surface::{capture_style, isolated};
    let mut d = Dispatch::default();
    let mut ui = Sim::new(1);
    let style = capture_style(0);
    ui.active = isolated(false, style);
    ui.callback = Some(|ui, msg| match msg {
        WM_LBUTTONDOWN => ui.capture = window(1),
        WM_LBUTTONUP => ui.capture = null_mut(),
        _ => {}
    });
    let [down, up] = click(10);
    assert!(ui.run(&mut d, &[down]));
    assert_eq!(ui.capture, window(1));
    assert!(!ui.run(&mut d, &[]));
    let drag = Input {
        y: -10,
        ..event(Input::MOVE, 0, 10)
    };
    assert!(ui.run(&mut d, &[drag]));
    assert!(!ui.run(&mut d, &[Input { y: -10, ..up }]));
    assert!(ui.capture.is_null());
    assert!(!ui.reset && ui.released.is_empty());
    assert_eq!(
        ui.sent,
        [
            (1, WM_LBUTTONDOWN, 1, packed([5, 2])),
            (1, WM_MOUSEMOVE, 1, packed([5, -20])),
            (1, WM_LBUTTONUP, 0, packed([5, -20])),
        ]
    );

    assert!(ui.run(&mut d, &[down]));
    ui.sent.clear();
    ui.active = isolated(true, style);
    assert!(!ui.run(&mut d, &[drag, up]));
    assert!(ui.reset);
    assert_eq!(ui.released, [1]);
    assert_eq!(
        ui.messages(),
        [(1, WM_CANCELMODE, 0), (1, WM_MOUSELEAVE, 0)]
    );
}

#[test]
fn texture_relay_drag_stays_with_press_and_ignores_duplicate_edges() {
    let mut d = Dispatch::default();
    let mut ui = Sim::new(1);
    let [down, up] = click(10);
    assert!(ui.run(&mut d, &[down]));
    assert_eq!(ui.pointer.poll(ui.now, true), Press);
    ui.now += Duration::from_millis(250);
    assert!(!ui.run(
        &mut d,
        &[
            down,
            event(Input::DOUBLE, 0, 80),
            event(Input::UP, 1, 80),
            event(Input::LEAVE, 0, 0),
        ],
    ));
    assert_eq!(ui.pointer.poll(ui.now, true), Renew);
    assert!(ui.run(&mut d, &[event(Input::MOVE, 0, 80)]));
    assert!(!ui.run(&mut d, &[Input { x: -20, ..up }, up]));
    assert_eq!(
        ui.sent,
        [
            (1, WM_LBUTTONDOWN, 1, packed([5, 2])),
            (1, WM_MOUSEMOVE, 1, packed([75, 2])),
            (1, WM_LBUTTONUP, 0, packed([-25, 2])),
        ]
    );
    assert!(!ui.pointer.held());
    assert!(!ui.run(&mut d, &[event(Input::MOVE, 0, 80)]));
    assert_eq!(
        ui.messages()[3..],
        [(1, WM_MOUSELEAVE, 0), (2, WM_MOUSEMOVE, 0)]
    );
}

#[test]
fn texture_relay_capture_transfer_changes_coordinates_without_stealing_keys() {
    let mut d = Dispatch::default();
    let mut ui = Sim::new(1);
    ui.callback = Some(|ui, msg| {
        if msg == WM_LBUTTONDOWN {
            ui.capture = window(2);
        }
    });
    assert!(ui.run(
        &mut d,
        &[
            event(Input::DOWN, 0, 10),
            event(Input::MOVE, 0, -5),
            event(Input::DOWN, 1, 10),
            event(Input::UP, 0, 10),
            event(Input::KEY_DOWN, 65, 0),
        ],
    ));
    assert_eq!(ui.capture, window(2));
    assert!(ui.released.is_empty());
    assert!(!ui.pointer.held());
    assert!(!ui.run(&mut d, &[event(Input::UP, 1, 105)]));
    assert_eq!(ui.released, [2]);
    assert_eq!(ui.sent[2].3, packed([-55, 2]));
    assert_eq!(ui.sent[6].3, packed([55, 2]));
    assert_eq!(
        ui.messages(),
        [
            (1, WM_LBUTTONDOWN, 1),
            (1, WM_MOUSELEAVE, 0),
            (2, WM_MOUSEMOVE, 1),
            (2, WM_RBUTTONDOWN, 3),
            (2, WM_LBUTTONUP, 2),
            (1, WM_KEYDOWN, 65),
            (2, WM_RBUTTONUP, 0),
        ]
    );
}

#[test]
fn texture_relay_foreground_loss_cancels_capture_and_keys_even_on_an_empty_pump() {
    let mut d = Dispatch::default();
    let mut ui = Sim::new(1);
    let key = Input {
        modifiers: Input::CTRL,
        ..event(Input::KEY_DOWN, 65, 0)
    };
    assert!(ui.run(&mut d, &[event(Input::DOWN, 0, 10), key]));
    ui.capture = window(2);
    assert!(ui.run(&mut d, &[event(Input::MOVE, 0, 80)]));
    ui.sent.clear();
    ui.active = false;
    assert!(!ui.run(&mut d, &[]));
    assert!(ui.reset);
    assert_eq!(ui.released, [2]);
    assert_eq!(
        ui.messages(),
        [
            (2, WM_CANCELMODE, 0),
            (1, WM_CANCELMODE, 0),
            (2, WM_MOUSELEAVE, 0),
            (1, WM_KEYUP, 65),
            (1, WM_KEYUP, VK_CONTROL as usize),
        ]
    );
    assert!(!ui.pointer.held());
    ui.sent.clear();
    d.cancel(&mut ui);
    ui.active = true;
    assert!(!ui.run(
        &mut d,
        &[
            key,
            event(Input::KEY_UP, 65, 0),
            event(Input::CHAR, 65, 0),
            event(Input::UP, 0, 10),
        ],
    ));
    assert!(ui.sent.is_empty());
}

#[test]
fn texture_relay_inactive_or_invalid_target_never_starts_an_audition() {
    for case in ["foreground", "reparented", "disabled", "foreign capture"] {
        let mut d = Dispatch::default();
        let mut ui = Sim::new(1);
        match case {
            "foreground" => ui.active = false,
            "reparented" => ui.gone = window(1),
            "disabled" => ui.disabled = window(1),
            _ => ui.capture = window(3),
        }
        assert!(!ui.run(&mut d, &click(10)));
        assert!(ui.reset && ui.sent.is_empty() && ui.released.is_empty());
        assert_eq!(ui.pointer.poll(ui.now, true), Idle);
    }
}

#[test]
fn texture_relay_lost_capture_never_falls_back_to_a_stale_drag() {
    for next in [null_mut(), window(STUDIO), window(3)] {
        let mut d = Dispatch::default();
        let mut ui = Sim::new(1);
        assert!(ui.run(&mut d, &[click(10)[0]]));
        ui.capture = window(2);
        assert!(!ui.run(&mut d, &[]));
        ui.capture = next;
        ui.sent.clear();
        assert!(!ui.run(&mut d, &[event(Input::MOVE, 0, 80), click(80)[1]]));
        assert!(ui.reset && ui.released.is_empty());
        assert_eq!(ui.capture, next);
        assert!(!ui.pointer.held());
        assert_eq!(
            ui.messages(),
            [
                (2, WM_CANCELMODE, 0),
                (1, WM_CANCELMODE, 0),
                (1, WM_MOUSELEAVE, 0),
            ]
        );
    }
}

#[test]
fn texture_relay_reset_rechecks_capture_after_cancel_and_discards_the_batch() {
    let mut d = Dispatch::default();
    let mut ui = Sim::new(1);
    assert!(ui.run(&mut d, &[click(10)[0]]));
    ui.capture = window(1);
    ui.callback = Some(|ui, msg| {
        if msg == WM_CANCELMODE {
            ui.capture = window(3);
        }
    });
    assert!(!d.pump(
        &mut ui,
        [100, 60],
        |apply| {
            apply(None);
            apply(Some(click(80)[0]));
        },
        || panic!("already reset"),
    ));
    assert_eq!(ui.capture, window(3));
    assert!(ui.released.is_empty());
    assert!(!ui.pointer.held());
    assert_eq!(
        ui.messages(),
        [
            (1, WM_LBUTTONDOWN, 1),
            (1, WM_CANCELMODE, 0),
            (1, WM_MOUSELEAVE, 0),
        ]
    );
}

#[test]
fn texture_relay_leave_and_up_callbacks_can_replace_the_next_target_or_capture() {
    let mut d = Dispatch::default();
    let mut ui = Sim::new(1);
    assert!(!ui.run(&mut d, &[event(Input::MOVE, 0, 10)]));
    ui.callback = Some(|ui, msg| {
        if msg == WM_MOUSELEAVE {
            ui.gone = window(2);
        }
    });
    assert!(!ui.run(&mut d, &click(80)));
    assert!(ui.reset);
    assert_eq!(ui.pointer.poll(ui.now, true), Idle);
    assert_eq!(ui.messages(), [(1, WM_MOUSEMOVE, 0), (1, WM_MOUSELEAVE, 0)]);

    ui.gone = null_mut();
    ui.callback = Some(|ui, msg| match msg {
        WM_LBUTTONDOWN => ui.capture = window(1),
        WM_LBUTTONUP => ui.capture = window(2),
        _ => {}
    });
    assert!(ui.run(&mut d, &click(10)));
    assert_eq!(ui.capture, window(2));
    assert!(ui.released.is_empty());
}

#[test]
fn texture_relay_rechecks_between_vendor_callbacks_and_suppresses_late_text() {
    for destroy in [false, true] {
        let mut d = Dispatch::default();
        let mut ui = Sim::new(1);
        assert!(ui.run(&mut d, &click(10)));
        ui.sent.clear();
        ui.callback = if destroy {
            Some(|ui, _| ui.gone = window(1))
        } else {
            Some(|ui, _| ui.active = false)
        };
        assert!(!ui.run(
            &mut d,
            &[
                event(Input::KEY_DOWN, 13, 0),
                event(Input::CHAR, 65, 0),
                click(80)[0],
            ],
        ));
        assert!(ui.reset);
        if destroy {
            assert_eq!(ui.messages(), [(1, WM_KEYDOWN, 13)]);
        } else {
            assert_eq!(
                ui.messages(),
                [
                    (1, WM_KEYDOWN, 13),
                    (1, WM_MOUSELEAVE, 0),
                    (1, WM_KEYUP, 13),
                ]
            );
        }
    }
}

#[test]
fn texture_relay_focus_change_balances_repeats_and_rejects_stale_modifier_edges() {
    let mut d = Dispatch::default();
    let mut ui = Sim::new(1);
    let key = Input {
        modifiers: Input::SHIFT,
        ..event(Input::KEY_DOWN, 37, 0)
    };
    assert!(ui.run(&mut d, &click(10)));
    ui.sent.clear();
    assert!(ui.run(&mut d, &[key, key]));
    assert_eq!(ui.sent[1].3 as u32, 0x014b0001);
    assert_eq!(ui.sent[2].3 as u32, 0x414b0001);
    assert!(ui.run(&mut d, &click(80)));
    assert_eq!(ui.sent[4].3 as u32, 0xc14b0001);
    assert!(!ui.run(
        &mut d,
        &[
            Input {
                kind: Input::KEY_UP,
                ..key
            },
            event(Input::CHAR, 122, 0),
        ],
    ));
    assert_eq!(
        ui.messages(),
        [
            (1, WM_KEYDOWN, VK_SHIFT as usize),
            (1, WM_KEYDOWN, 37),
            (1, WM_KEYDOWN, 37),
            (1, WM_MOUSELEAVE, 0),
            (1, WM_KEYUP, 37),
            (1, WM_KEYUP, VK_SHIFT as usize),
            (2, WM_LBUTTONDOWN, 1),
            (2, WM_LBUTTONUP, 0),
            (2, WM_CHAR, 122),
        ]
    );
}

#[test]
fn texture_relay_explicit_modifiers_and_control_characters_are_sent_once() {
    let mut d = Dispatch::default();
    let mut ui = Sim::new(1);
    assert!(ui.run(&mut d, &click(10)));
    ui.sent.clear();
    let ctrl = |kind, code| Input {
        modifiers: Input::CTRL,
        ..event(kind, code, 0)
    };
    assert!(ui.run(
        &mut d,
        &[
            ctrl(Input::MODIFIERS, 0),
            ctrl(Input::MODIFIERS, 0),
            ctrl(Input::KEY_DOWN, 13),
            ctrl(Input::KEY_UP, 13),
            event(Input::MODIFIERS, 0, 0),
            event(Input::KEY_DOWN, 13, 0),
            event(Input::KEY_UP, 13, 0),
            ctrl(Input::KEY_UP, 13),
        ],
    ));
    assert_eq!(
        ui.messages(),
        [
            (1, WM_KEYDOWN, VK_CONTROL as usize),
            (1, WM_KEYDOWN, 13),
            (1, WM_KEYUP, 13),
            (1, WM_KEYUP, VK_CONTROL as usize),
            (1, WM_KEYDOWN, 13),
            (1, WM_CHAR, 13),
            (1, WM_KEYUP, 13),
        ]
    );
}

#[test]
fn texture_relay_two_instances_on_one_thread_cannot_share_keyboard_focus() {
    let (mut a, mut b) = (Dispatch::default(), Dispatch::default());
    let (mut first, mut second) = (Sim::new(1), Sim::new(3));
    let key = event(Input::KEY_DOWN, 65, 0);
    let text = event(Input::CHAR, 97, 0);
    assert!(first.run(&mut a, &click(10)));
    assert!(first.run(&mut a, &[key]));
    first.sent.clear();
    assert!(second.run(&mut b, &click(80)));
    second.sent.clear();
    assert!(!first.run(&mut a, &[key, text]));
    assert!(first.reset);
    assert_eq!(first.messages(), [(1, WM_MOUSELEAVE, 0), (1, WM_KEYUP, 65)]);
    assert!(second.run(&mut b, &[key, text, event(Input::KEY_UP, 65, 0)]));
    assert_eq!(
        second.messages(),
        [(4, WM_KEYDOWN, 65), (4, WM_CHAR, 97), (4, WM_KEYUP, 65)]
    );
    first.sent.clear();
    assert!(!first.run(&mut a, &[text, event(Input::KEY_UP, 65, 0)]));
    assert!(first.sent.is_empty());
}

#[test]
fn texture_relay_virtualized_hits_drags_and_wheels_use_the_same_frame_units() {
    let pixels = FramePixels::new((1920, 1329), (1280, 886)).unwrap();
    assert_eq!(pixels.point(220, 870), [147, 580]);
    assert_eq!(pixels.point(1919, 1328), [1279, 885]);
    assert_eq!(pixels.point(-1, -2), [-1, -1]);
    let mut d = Dispatch::default();
    let mut ui = Sim::new(1);
    ui.pixels = FramePixels::new((100, 60), (67, 40)).unwrap();
    assert!(ui.run(
        &mut d,
        &[
            event(Input::DOWN, 0, 72),
            event(Input::MOVE, 0, -15),
            event(Input::UP, 0, 90),
            event(Input::WHEEL, 120, 72),
            event(Input::HORIZONTAL, 120, 72),
            event(Input::KEY_DOWN, 65, 0),
            event(Input::KEY_UP, 65, 0),
        ]
    ));
    assert_eq!(
        ui.sent,
        [
            (1, WM_LBUTTONDOWN, 1, packed([43, -2])),
            (1, WM_MOUSEMOVE, 1, packed([-15, -2])),
            (1, WM_LBUTTONUP, 0, packed([55, -2])),
            (1, WM_MOUSEWHEEL, 120 << 16, packed([-252, 208])),
            (1, WM_MOUSEHWHEEL, 120 << 16, packed([-252, 208])),
            (1, WM_KEYDOWN, 65, key_data(65, false, false)),
            (1, WM_KEYUP, 65, key_data(65, true, true)),
        ]
    );
}

#[test]
fn texture_relay_wheel_keeps_signed_screen_position_and_preview_is_bounded() {
    let mut d = Dispatch::default();
    let mut ui = Sim::new(1);
    let wheel = Input {
        modifiers: Input::CTRL | Input::SHIFT,
        ..event(Input::HORIZONTAL, (-120i16) as u16, 75)
    };
    assert!(ui.run(&mut d, &[wheel]));
    assert_eq!(ui.sent, [(2, WM_MOUSEHWHEEL, 0xff88000c, 0x00d4ff1f)]);
    assert_eq!(ui.pointer.poll(ui.now, true), Idle);
    assert!(ui.run(&mut d, &[event(Input::DOUBLE, 0, 75)]));
    assert_eq!(ui.pointer.poll(ui.now, true), Press);
    ui.now += Duration::from_secs(30);
    assert!(!ui.run(&mut d, &[click(75)[0]]));
    assert_eq!(ui.pointer.poll(ui.now, true), Idle);
    assert!(!ui.pointer.held());
    assert!(!ui.run(&mut d, &[click(75)[1]]));
    assert!(ui.run(&mut d, &click(10)));
    assert_eq!(ui.pointer.poll(ui.now, false), Press);
}
