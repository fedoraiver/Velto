use super::super::{Audio, Device, Project, Status};

const RATE: f64 = 8000.;
const SOURCE: &str = r#"velto 1
title "Transport"
tempo 60
meter 4/4
bars 2
pattern p 2
note 1:1 A4 3
note 2:1 B4 1
end
track keys "Keys"
sound square
pan -1
clip c 1:1 p
end
finish"#;

fn open() -> (Project, Status, Audio, Device) {
    let project = crate::format::parse(SOURCE).unwrap();
    let state = Status {
        playing: true,
        ..Default::default()
    };
    let (mut audio, device) = Audio::pair(RATE);
    audio.update(&project, &state).unwrap();
    (project, state, audio, device)
}

fn render(device: &mut Device, n: usize) -> Vec<f32> {
    let mut out = vec![0.; n * 2];
    device.write(&mut out, 2, RATE);
    out.chunks_exact(2).map(|frame| frame[0]).collect()
}

#[test]
fn pause_holds_the_playhead_and_spends_the_remaining_two_seconds_once() {
    let (p, mut s, mut a, mut d) = open();
    let reference = render(&mut open().3, 24000);
    assert_eq!(render(&mut d, 8000), reference[..8000]);
    a.refresh(&mut s, &p);
    assert_eq!(s.beat, 1.);
    s.playing = false;
    a.pause_timeline();
    a.refresh(&mut s, &p);
    assert!(!s.playing);
    assert!(a.draining());
    let held = render(&mut d, 16000);
    assert_eq!(held, reference[8000..]);
    assert!(held[15000].abs() > 0.01);
    assert_eq!(render(&mut d, 512), vec![0.; 512]);
    a.refresh(&mut s, &p);
    assert_eq!(s.beat, 1.);
    assert!(!a.draining());
    assert!(a.resume_timeline());
    s.playing = true;
    a.refresh(&mut s, &p);
    assert!(s.playing);
    assert_eq!(render(&mut d, 24000), vec![0.; 24000]);
    assert!(render(&mut d, 256).iter().any(|x| x.abs() > 0.01));
}

#[test]
fn pause_resume_and_an_idle_stream_replacement_never_retrigger_the_previous_attack() {
    let (p, mut s, mut a, mut d) = open();
    let reference = render(&mut open().3, 24000);
    render(&mut d, 8000);
    a.pause_timeline();
    render(&mut d, 2000);
    assert!(a.resume_timeline());
    assert_eq!(render(&mut d, 4000), reference[10000..14000]);
    a.pause_timeline();
    render(&mut d, 12000);
    a.refresh(&mut s, &p);
    assert_eq!(s.beat, 1.5);
    assert!(!s.playing);
    let (mut replacement, mut device) = Audio::pair(RATE);
    s.playing = true;
    replacement.resume_without_chase();
    replacement.update(&p, &s).unwrap();
    assert_eq!(render(&mut device, 20000), vec![0.; 20000]);
    assert!(render(&mut device, 200).iter().any(|x| x.abs() > 0.01));
}

#[test]
fn stop_sounds_reaches_the_device_during_pause_and_cannot_revive_on_resume() {
    let (p, mut s, mut a, mut d) = open();
    render(&mut d, 8000);
    a.pause_timeline();
    let last = render(&mut d, 123)[122];
    assert!(last.abs() > 0.01);
    a.stop_sounds(None);
    assert!(a.draining());
    let decay = render(&mut d, 256);
    assert!((decay[0] - last).abs() < 0.02);
    assert!(decay[16..].iter().all(|v| *v == 0.));
    a.refresh(&mut s, &p);
    assert!(!s.playing);
    assert_eq!(s.beat, 1.);
    assert!(!a.draining());
    assert!(a.resume_timeline());
    assert_eq!(render(&mut d, 24000), vec![0.; 24000]);
    assert!(render(&mut d, 256).iter().any(|x| x.abs() > 0.01));
}

#[test]
fn stop_sounds_targets_stable_ids_across_a_plan_swap_and_allows_the_next_loop() {
    let (p, mut s, mut a, mut d) = open();
    render(&mut d, 1000);
    s.looping = true;
    s.loop_end = 2.;
    s.beat = 1.;
    a.stop_sounds(Some("keys"));
    a.update(&p, &s).unwrap();
    let empty = render(&mut d, 8000);
    assert!(empty[64..].iter().all(|v| *v == 0.));
    a.refresh(&mut s, &p);
    assert!(s.playing);
    assert_eq!(s.beat, 0.);
    assert!(render(&mut d, 256).iter().any(|x| x.abs() > 0.01));
}
