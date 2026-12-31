//! Only compile timed control data. No graph, host, device or sample output.
use crate::audio::controls::Compiler;
use crate::format;

const SOURCE: &str = r#"velto 1 id chain
title "Chain"
tempo 120
meter 4/4
bars 3
pattern p 1
  note 1:1 C4 1 40 id one
end
track keys "Keys"
  midi_processor octave transpose 12
  midi_processor soft velocity 50 2
  midi_processor depth scale_cc 11 50
  clip a 1:1 p repeat 2 transpose 1
end
curve_source full 2
curve_point full high 0 1 hold
curve_point full last 2 1 hold
curve_instance accent full 0 2 track:keys:velocity v 1 96
curve_instance pedal full 0 2 midi:keys:1:cc:64 s 0 127
curve_instance volume full 0 2 midi:keys:1:cc:11 a 0 100
finish"#;

#[test]
fn midi_chain_after_automation_preserves_occurrences_pedal_and_private_expression() {
    let base = format::parse(SOURCE).unwrap();
    let id = &base.tracks[0].clips[0].notes[0].id;
    let source = SOURCE.replace(
        "finish",
        &format!(
            "curve_instance local full note {id} midi:keys:1:cc:11 b 0 80\n\
             curve_instance slide full note {id} midi:keys:1:cc:74 c 0 90\nfinish"
        ),
    );
    let p = format::parse(&source).unwrap();
    let rate = 48000.;
    let mut c = Compiler::new(&p, rate)
        .unwrap()
        .track(0, &p.routing().unwrap())
        .unwrap();
    let clip = &p.tracks[0].clips[0];
    let first = c.take_onset(&p, rate, clip, &clip.notes[0]);
    let repeat = c.take_onset(&p, rate, clip, &clip.notes[1]);
    assert_eq!(first.id, id);
    assert_ne!(first.id, repeat.id);
    assert_eq!((first.midi, first.velocity), (73, 50));
    assert_eq!((repeat.midi, repeat.velocity), (73, 22));
    assert_eq!(first.end, p.frame_at(2., rate) + 1);
    assert_eq!(repeat.end, p.frame_at(5., rate));
    assert_eq!((clip.notes[0].midi, clip.notes[0].velocity), (61, 40));
    assert!(repeat.expression.is_none());
    let mut private = Vec::new();
    first.expression.unwrap().dispatch(0, 1, |_, _, event| {
        private.push(event.value);
    });
    assert_eq!(private, [Some(40), Some(90)]);
    let boundary = p.frame_at(2., rate);
    for start in [Some(boundary), None, Some(0), Some(boundary)] {
        let mut events = Vec::new();
        c.midi.dispatch(start, 2, |ch, _, span, event| {
            assert_eq!(ch, 1);
            events.push((span, event.value));
        });
        if start == Some(boundary) {
            assert_eq!(
                events,
                [
                    (0..1, Some(50)),
                    (1..2, None),
                    (0..1, Some(127)),
                    (1..2, None)
                ]
            );
        } else if start.is_none() {
            assert_eq!(events, [(0..2, None), (0..2, None)]);
        } else {
            assert_eq!(events, [(0..2, Some(50)), (0..2, Some(127))]);
        }
    }
}
