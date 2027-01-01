use super::*;
use crate::format::parse;

const TEXT: &str = "\u{feff}velto 1\r\ntitle \"Example\"\r\ntempo 100\r\nbars 2\r\nmeter 4/4\r\n// modulation {}\r\ntrack keys \"Keys\"\r\n  point pan pos 0 0.1 linear\r\nend\r\n  finish // keep";
const DATA: &str = r#"{"nodes":[{"id":"osc","source":{"kind":"lfo","waveform":"sine","rate_hz":2,"phase":0,"amplitude":1}}],"connections":[{"id":"wire","source":"osc","target":"track:keys:pan","depth":0.5,"inverted":false,"bypass":false}]}"#;

#[test]
fn modulation_edit_round_trips_preserving_comments_crlf_and_automation() {
    let p = parse(TEXT).unwrap();
    let graph = serde_json::from_str(DATA).unwrap();
    let first = replace(&p, TEXT, graph).unwrap().source;
    let p = parse(&first).unwrap();
    assert_eq!(p.modulation.connections.len(), 1);
    assert_eq!(p.tracks[0].automation.len(), 1);
    assert!(first.ends_with("\r\n  finish // keep"));
    let inline = TEXT.replace(
        "track keys",
        &format!("  modulation  {DATA}   // retain\r\ntrack keys"),
    );
    let p = parse(&inline).unwrap();
    let edited = set(
        &p,
        &inline,
        "modulation:wire:bypass",
        ParameterValue::Switch(true),
    )
    .unwrap();
    let after = parse(&edited.source).unwrap();
    assert!(after.modulation.connections[0].bypass);
    let new_data = serde_json::to_string(&after.modulation).unwrap();
    assert_eq!(edited.source, inline.replace(DATA, &new_data));
    assert_eq!(after.tracks[0].automation, p.tracks[0].automation);
    assert_eq!(after.tracks[0].pan, p.tracks[0].pan);
}

#[test]
fn modulation_parse_rejects_two_declarations_dangling_ids_or_trailing_input() {
    for row in [
        format!("modulation {DATA}\nmodulation {DATA}"),
        format!("modulation {DATA} garbage"),
        format!("modulation {}", DATA.replace("keys:pan", "gone:pan")),
    ] {
        let text = TEXT.replace("  finish", &format!("{row}\nfinish"));
        assert!(parse(&text).is_err());
    }
}
