//! Exercise AU06 ownership without opening an endpoint or polling a port.
use super::*;

#[test]
fn midi_chain_keeps_the_raw_reply_and_rejects_an_unapproved_fanout_atomically() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("input.velto");
    std::fs::write(
        &path,
        "velto 1 id input\ntitle \"Input\"\ntempo 120\nmeter 4/4\nbars 1\n\
         track keys \"Keys\"\nmidi_processor shift transpose 12\nend\nfinish",
    )
    .unwrap();
    let mut s = Session::open(path, dir.path().join("test.json"));
    let mut audio = Audio::input_only();
    audio.live.reconcile(s.project().unwrap());
    s.audio = Some(audio);
    let key: MidiInput = serde_json::from_value(json!({
        "action":"note_on","source":"keys","window":"main","trigger_id":"one",
        "target":"keys","note":60,"velocity":96,"channel":1
    }))
    .unwrap();
    let mut mixed = key.clone();
    mixed.target = None;
    mixed.targets = Some(vec!["keys".into(), "midi:unapproved".into()]);
    assert!(s.route_midi(1, mixed, false).is_err());
    assert_eq!(s.live_input().len(), 0);
    for (owner, repeated) in [(1, false), (1, true), (2, false)] {
        let Routed::Started(raw, again) = s.route_midi(owner, key.clone(), false).unwrap() else {
            panic!("Missing raw reply");
        };
        assert_eq!(again, repeated);
        assert_eq!((raw.note, raw.velocity), (Some(60), Some(96)));
    }
    assert_eq!(s.live_input().len(), 2);
    s.disconnect(1);
    assert_eq!(s.live_input().len(), 1);
    assert!(s.live_input().repeated(2, &key).is_some());
    s.disconnect(2);
    assert!(!s.live_input().has_notes());
}
