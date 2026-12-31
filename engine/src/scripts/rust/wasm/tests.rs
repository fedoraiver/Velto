use std::sync::atomic::AtomicBool;
use std::time::{Duration, Instant};

const REQUEST: &str = r#"{"abi":1,"id":"user.example","context":{},"args":{}}"#;
const MEMORY: &str = r#"(memory (export "memory") 17)"#;
const ALLOC: &str = r#"
    global.get $cursor
    (global.set $cursor (i32.add (global.get $cursor) (local.get $size)))
"#;

fn module(declarations: &str, alloc: &str, entry: &str) -> Vec<u8> {
    wat::parse_str(format!(
        r#"(module
            {declarations}
            (global $cursor (mut i32) (i32.const 1024))
            (func (export "velto_alloc_v1") (param $size i32) (result i32)
                {alloc})
            (func (export "velto_extension_v1")
                (param $input i32) (param $len i32) (param $output i32) (param $cap i32)
                (result i32)
                {entry}))"#
    ))
    .unwrap()
}

fn deadline() -> Instant {
    Instant::now() + Duration::from_secs(10)
}

fn run(image: &[u8]) -> Result<Vec<u8>, String> {
    super::run(
        image,
        REQUEST.as_bytes(),
        &AtomicBool::new(false),
        deadline(),
    )
}

#[test]
fn returns_exact_reply_bytes_with_request_as_result_in_a_fresh_instance() {
    let head = r#"{"abi":1,"ok":true,"reply":{"result":"#;
    let tail = r#","edits":[],"actions":[],"logs":[]}}"#;
    let image = module(
        &format!(r#"{MEMORY} (data (i32.const 0) {head:?}) (data (i32.const 128) {tail:?})"#),
        ALLOC,
        &format!(
            r#"
            (if (i32.ne (local.get $input) (i32.const 1024)) (then unreachable))
            (if (i32.ne (i32.add (local.get $input) (local.get $len)) (local.get $output))
                (then unreachable))
            (if (i32.ne (local.get $cap) (i32.const 1048576)) (then unreachable))
            (if (i32.ne (i32.add (local.get $output) (local.get $cap)) (global.get $cursor))
                (then unreachable))
            (drop (memory.grow (i32.const 1)))
            (memory.copy (local.get $output) (i32.const 0) (i32.const {prefix}))
            (local.set $output (i32.add (local.get $output) (i32.const {prefix})))
            (memory.copy (local.get $output) (local.get $input) (local.get $len))
            (memory.copy (i32.add (local.get $output) (local.get $len))
                (i32.const 128) (i32.const {suffix}))
            (i32.add (local.get $len) (i32.const {extra}))
            "#,
            prefix = head.len(),
            suffix = tail.len(),
            extra = head.len() + tail.len(),
        ),
    );
    let expected = format!("{head}{REQUEST}{tail}");
    assert_eq!(run(&image).unwrap(), expected.as_bytes());
    assert_eq!(run(&image).unwrap(), expected.as_bytes());
}

#[test]
fn rejects_even_unused_imports_and_implicit_start_functions() {
    for import in [
        r#"(import "wasi_snapshot_preview1" "fd_write" (func))"#,
        r#"(import "env" "callback" (func))"#,
        r#"(import "env" "data" (global i32))"#,
        r#"(import "env" "memory" (memory 1))"#,
        r#"(import "env" "table" (table 1 funcref))"#,
    ] {
        let image = module(import, ALLOC, "i32.const 1");
        assert!(run(&image).unwrap_err().contains("imports"), "{import}");
    }
    let start = format!("{MEMORY} (func $init) (start $init)");
    assert!(run(&module(&start, ALLOC, "i32.const 1")).is_err());
}

#[test]
fn rejects_malformed_images_and_wrong_export_signatures() {
    assert!(run(b"\0asm\x01\0\0\0\x01").is_err());
    assert!(run(b"(module)").is_err());
    let image = wat::parse_str(
        r#"(module
            (memory (export "memory") 17)
            (func (export "velto_alloc_v1") (param i32) (result i32) unreachable)
            (func (export "velto_extension_v1") (param i32 i32 i32) (result i32) i32.const 1))"#,
    )
    .unwrap();
    assert!(run(&image).unwrap_err().contains("velto_extension_v1"));
}

#[test]
fn rejects_missing_memory_and_invalid_or_overlapping_allocations_before_entry() {
    let missing = module("", ALLOC, "unreachable");
    assert!(run(&missing).unwrap_err().contains("memory"));
    for (memory, alloc, reason) in [
        (MEMORY, "i32.const 0", "allocation"),
        (MEMORY, "i32.const -1", "allocation"),
        (MEMORY, "i32.const 1024", "overlap"),
        (r#"(memory (export "memory") 16)"#, ALLOC, "allocation"),
        (
            MEMORY,
            "global.get $cursor (global.set $cursor (i32.const 1025))",
            "overlap",
        ),
    ] {
        let error = run(&module(memory, alloc, "unreachable")).unwrap_err();
        assert!(error.contains(reason), "{alloc}: {error}");
    }
}

#[test]
fn enforces_store_limits_at_instantiation_and_during_calls() {
    for declarations in [
        r#"(memory (export "memory") 2049)"#.to_owned(),
        format!("{MEMORY} (table 65537 funcref)"),
        format!("{MEMORY} (memory 1)"),
    ] {
        assert!(run(&module(&declarations, ALLOC, "i32.const 1")).is_err());
    }
    let grow = "(drop (memory.grow (i32.const 2048))) i32.const 1";
    assert!(run(&module(MEMORY, ALLOC, grow)).is_err());
}

#[test]
fn rejects_empty_negative_and_oversized_replies_and_propagates_traps() {
    for size in [0, -1, 1_048_577] {
        let image = module(MEMORY, ALLOC, &format!("i32.const {size}"));
        assert!(run(&image).unwrap_err().contains("response length"));
    }
    assert!(run(&module(MEMORY, ALLOC, "unreachable")).is_err());
}

#[test]
fn bounds_infinite_loops_in_both_allocator_and_entry_across_fuel_slices() {
    let spin = "(loop $spin (br $spin)) unreachable";
    for (alloc, entry) in [(spin, "i32.const 1"), (ALLOC, spin)] {
        let image = module(MEMORY, alloc, entry);
        let budget = super::Budget {
            cancelled: &AtomicBool::new(false),
            deadline: deadline(),
            unissued: super::FUEL_SLICE + 1_000,
        };
        let error = super::execute(&image, REQUEST.as_bytes(), budget).unwrap_err();
        assert!(error.contains("fuel budget"), "{error}");
    }
}

#[test]
fn resumes_a_finite_loop_without_restarting_the_entry() {
    let entry = r#"
        (local $n i32)
        (if (i32.load8_u (local.get $output)) (then unreachable))
        (i32.store8 (local.get $output) (i32.const 42))
        (local.set $n (i32.const 100001))
        (loop $count
            (br_if $count (local.tee $n (i32.sub (local.get $n) (i32.const 1)))))
        i32.const 1
    "#;
    assert_eq!(run(&module(MEMORY, ALLOC, entry)).unwrap(), [42]);
}

#[test]
fn rejects_cancelled_or_expired_jobs_before_parsing_the_image() {
    let request = REQUEST.as_bytes();
    let cancelled = super::run(&[], request, &AtomicBool::new(true), deadline()).unwrap_err();
    assert!(cancelled.contains("cancelled"));
    let expired = super::run(&[], request, &AtomicBool::new(false), Instant::now()).unwrap_err();
    assert!(expired.contains("timed out"));
}
