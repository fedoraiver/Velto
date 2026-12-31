//! In-process measurements for tools/benchmark.py. Never start the engine server.
#![cfg(not(test))]

// The engine is a binary crate. Reuse its modules without its entry point or tests.
#[path = "../src"]
#[allow(dead_code)]
mod engine {
    pub mod api;
    pub mod ara_archive;
    pub mod audio;
    pub mod background;
    #[cfg(all(windows, target_arch = "x86_64"))]
    pub mod desktop_focus;
    pub mod edit;
    pub mod format;
    pub mod i18n;
    pub mod identity;
    pub mod media;
    pub mod package;
    pub mod package_workspace;
    pub mod plugin_state;
    #[allow(unused_imports)]
    pub mod plugins;
    pub mod reload;
    pub mod resource_pool;
    pub mod scripts;
    #[allow(unused_imports)]
    pub mod settings;
    pub use velto_local::project_lock;
    #[cfg(all(windows, target_arch = "x86_64"))]
    pub use velto_local::user_data;
}
#[path = "../src/session.rs"]
#[allow(dead_code)]
mod session;
use engine::*;
use serde_json::{Value, json};
use session::Session;
use std::{fmt::Write, fs, hint::black_box, time::Instant};
use velto_protocol as model;

struct Run {
    warmups: usize,
    samples: usize,
}

fn timed<T>(operation: impl FnOnce() -> T) -> (u128, T) {
    let start = Instant::now();
    let result = black_box(operation());
    (start.elapsed().as_nanos(), result)
}

impl Run {
    fn case(&self, name: &str, scale: Value, batch: usize, mut sample: impl FnMut() -> u128) {
        for _ in 0..self.warmups {
            sample();
        }
        let times: Vec<_> = (0..self.samples).map(|_| sample()).collect();
        println!(
            "{}",
            json!({"name":name, "scale":scale, "batch":batch, "batch_ns":times})
        );
    }
}

fn fixture(rows: usize, repeat: usize) -> String {
    let bars = rows / 4;
    let mut source = format!(
        "velto 1\ntitle \"Benchmark\"\ntempo 120\nmeter 4/4\nbars {}\n\
         track t \"Track\"\nclip c 1:1 p",
        bars * repeat
    );
    if repeat > 1 {
        write!(source, " repeat {repeat}").unwrap();
    }
    write!(source, "\nend\npattern p {bars}\n").unwrap();
    for i in 0..rows {
        writeln!(source, "note {}:{} 60 1 80 id n{i}", i / 4 + 1, i % 4 + 1).unwrap();
    }
    source.push_str("end\nfinish\n");
    source
}

fn parsing(run: &Run) {
    for (rows, repeat) in [(64, 1), (1024, 1), (16384, 1), (64, 256)] {
        let source = fixture(rows, repeat);
        let count = rows * repeat;
        run.case(
            &format!("parse/{rows}x{repeat}"),
            json!({"bytes":source.len(),"rows":rows,"repeat":repeat,"notes":count}),
            1,
            || {
                let (ns, parsed) = timed(|| format::parse(black_box(&source)));
                assert_eq!(parsed.unwrap().tracks[0].clips[0].notes.len(), count);
                ns
            },
        );
    }
}

// Measure the same typed command through response serialization as the server.
// Request construction, response decoding and correctness checks stay outside.
fn dispatch(session: &mut Session, request: &Value) -> (u128, Value) {
    let command = serde_json::from_value(request.clone()).unwrap();
    let (ns, text) = timed(|| session.dispatch_socket(1, command, "client", None));
    let mut reply: Value = serde_json::from_str(&text).unwrap();
    assert_eq!(reply["ok"], true, "{}", reply["error"]);
    (ns, reply["result"].take())
}

fn commands(run: &Run) {
    let count = 1024;
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("fixture.velto");
    let source = fixture(count, 1);
    fs::write(&path, &source).unwrap();
    let mut session = Session::open(path.clone(), dir.path().join("settings.json"));
    let (_, original) = dispatch(&mut session, &json!({"op":"source"}));
    assert!(original["error"].is_null());
    let revision = original["revision"].as_u64().unwrap();
    let ids: Vec<_> = format::parse(&source).unwrap().tracks[0].clips[0]
        .notes
        .iter()
        .map(|n| n.id.clone())
        .collect();

    for size in [1, 128] {
        let edits: Vec<_> = ids[..size]
            .iter()
            .map(|id| {
                json!({"op":"edit_note","action":"update","track":"t","clip":"c",
                   "note_id":id,"velocity":100})
            })
            .collect();
        let request = json!({"op":"preview_transaction","revision":revision,"edits":edits});
        run.case(
            &format!("preview/{size}"),
            json!({"notes":count,"edits":size}),
            1,
            || {
                let (ns, result) = dispatch(&mut session, &request);
                assert_eq!(result["count"], size);
                assert_eq!(result["preview"], true);
                assert_eq!(result["changed"], true);
                let notes = result["project"]["tracks"][0]["clips"][0]["notes"]
                    .as_array()
                    .unwrap();
                assert_eq!(notes.len(), count);
                assert!(notes[..size].iter().all(|n| n["velocity"] == 100));
                assert_eq!(notes[size]["velocity"], 80);
                ns
            },
        );
    }
    assert_eq!(dispatch(&mut session, &json!({"op":"source"})).1, original);
    assert_eq!(fs::read_to_string(path).unwrap(), source);

    let selected = &ids[..32];
    let request = json!({"op":"get_context","fields":["selection"],
        "selection":{"track":"t","clip":"c","note_ids":selected}});
    run.case(
        "context/32",
        json!({"notes":count,"selected":selected.len()}),
        1,
        || {
            let (ns, result) = dispatch(&mut session, &request);
            let notes = result["selection"]["notes"].as_array().unwrap();
            assert_eq!(notes.len(), selected.len());
            assert!(notes.iter().zip(selected).all(|(n, id)| n["id"] == *id));
            ns
        },
    );

    let limit = 64;
    for offset in [0, count - limit] {
        let request = json!({"op":"query","entity":"notes","fields":["id","velocity"],
            "offset":offset,"limit":limit});
        run.case(
            &format!("query/{offset}"),
            json!({"notes":count,"offset":offset,"limit":limit}),
            1,
            || {
                let (ns, result) = dispatch(&mut session, &request);
                assert_eq!(result["total"], count);
                let items = result["items"].as_array().unwrap();
                assert_eq!(items.len(), limit);
                assert_eq!(items[0]["id"], ids[offset]);
                assert_eq!(items[limit - 1]["id"], ids[offset + limit - 1]);
                ns
            },
        );
    }
}

fn conditions(run: &Run) {
    let context = json!({"windowFocus":true,"textInputFocus":false,"panel":"piano",
        "notesSelected":true,"grid":0.25,"tool":"draw"});
    let batch = 2048;
    for (name, rule) in [
        ("condition/simple", "windowFocus"),
        (
            "condition/compound",
            "windowFocus && !textInputFocus && panel == 'piano' && (notesSelected || tool == draw) && grid == 0.25",
        ),
    ] {
        run.case(name, json!({"bytes":rule.len()}), batch, || {
            let (ns, matched) = timed(|| {
                let mut matched = 0;
                for _ in 0..batch {
                    let result = model::conditions::evaluate(black_box(rule), black_box(&context));
                    matched += usize::from(black_box(result).unwrap());
                }
                matched
            });
            assert_eq!(matched, batch);
            ns
        });
    }
}

fn main() {
    let mut args = std::env::args().skip(1);
    let run = Run {
        warmups: args.next().expect("missing warmup count").parse().unwrap(),
        samples: args.next().expect("missing sample count").parse().unwrap(),
    };
    parsing(&run);
    commands(&run);
    conditions(&run);
}
