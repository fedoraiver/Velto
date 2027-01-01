use super::*;
use serde_json::json;

fn processor(id: &str, operation: Operation) -> Processor {
    Processor {
        id: id.into(),
        operation,
        bypassed: false,
    }
}

#[test]
fn midi_chain_order_rounding_clamping_and_bypass_are_per_stage() {
    let mut chain = [
        processor("up", Operation::Transpose { semitones: 12 }),
        processor(
            "soft",
            Operation::Velocity {
                percent: 75,
                offset: 0,
            },
        ),
        processor(
            "accent",
            Operation::Velocity {
                percent: 100,
                offset: 20,
            },
        ),
    ];
    assert_eq!(note(&chain, 60, 96), (72, 92));
    assert_eq!(note(&chain, 120, 2), (127, 22));
    assert_eq!(note(&chain, 60, 0), (60, 0));
    chain.swap(1, 2);
    assert_eq!(note(&chain, 60, 96), (72, 87));
    assert_eq!(note(&chain, 60, 127), (72, 95));
    chain[0].bypassed = true;
    chain[1].operation = Operation::Velocity {
        percent: 0,
        offset: -127,
    };
    assert_eq!(note(&chain, 10, 110), (10, 1));
    assert_eq!(note(&[], 60, 96), (60, 96));
}

#[test]
fn midi_chain_cc_never_redirects_pedals_or_expression_axes() {
    let step = |id, percent| {
        processor(
            id,
            Operation::ScaleCc {
                controller: 11,
                percent,
            },
        )
    };
    let mut chain = [step("boost", 200), step("cut", 50)];
    assert_eq!(cc(&chain, 11, 101), 64);
    chain.swap(0, 1);
    assert_eq!(cc(&chain, 11, 101), 102);
    chain[1].bypassed = true;
    assert_eq!(cc(&chain, 11, 101), 51);
    assert_eq!(cc(&chain, 11, 0), 0);
    for other in [1, 7, 64, 74, 120, 123] {
        assert_eq!(cc(&chain, other, 101), 101);
    }
}

#[test]
fn midi_chain_rejects_ambiguous_messages_and_invalid_bypassed_rows() {
    let mut raw = json!({"id":"one","operation":{"kind":"transpose","semitones":-12}});
    let p: Processor = serde_json::from_value(raw.clone()).unwrap();
    assert!(!p.bypassed);
    assert!(validate(&[p.clone(), p]).is_err());
    raw["operation"]["target"] = json!("midi:output");
    assert!(serde_json::from_value::<Processor>(raw).is_err());
    for operation in [
        json!({"kind":"transpose","semitones":-128}),
        json!({"kind":"velocity","percent":201,"offset":0}),
        json!({"kind":"velocity","percent":100,"offset":128}),
        json!({"kind":"scale_cc","controller":64,"percent":50}),
    ] {
        let row = json!({"id":"test","bypassed":true,"operation":operation});
        assert!(validate(&[serde_json::from_value(row).unwrap()]).is_err());
    }
    let mut full: Vec<_> = (0..=MAX_PROCESSORS)
        .map(|i| processor(&format!("p{i}"), Operation::Transpose { semitones: 0 }))
        .collect();
    assert!(validate(&full).is_err());
    full.pop();
    validate(&full).unwrap();
    full[0].id = "one\nend".into();
    assert!(validate(&full).is_err());
}
