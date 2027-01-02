use super::*;

#[test]
fn vst3_editor_result_distinguishes_refusal_stages_and_legacy_bridges() {
    assert_eq!(editor_result("open", 0), Ok(()));
    let mut unique = std::collections::BTreeSet::new();
    for code in 11..=33 {
        let error = editor_result("open", code).unwrap_err();
        assert!(!error.contains("unknown") && !error.contains("restart"));
        assert!(unique.insert(error));
    }
    for (code, expected) in [
        (10, "did not report the stage"),
        (12, "createView"),
        (17, "setFrame"),
        (18, "attached"),
        (19, "getSize"),
        (26, "onSize"),
        (99, "99"),
    ] {
        assert!(editor_result("open", code).unwrap_err().contains(expected));
    }
    assert!(editor_result("focus", 10).unwrap_err().contains("focus"));
    assert!(editor_result("close", 31).unwrap_err().contains("removed"));
}

const IO_TITLES: u32 = 1 << 7;

struct Fake {
    current: Status,
    actual: Status,
    fault: i32,
    during: u32,
    echo_once: bool,
    params: Vec<Param>,
    operations: Vec<Query>,
}

fn parameter(id: u32) -> Param {
    Param {
        id,
        value: 0.25,
        steps: 0,
        automatable: true,
        declared_automatable: true,
        title: format!("Parameter {id}"),
    }
}

impl Default for Fake {
    fn default() -> Self {
        let current = Status {
            audio_inputs: 2,
            audio_outputs: 3,
            latency: 10,
            tail: 37,
            ..Status::default()
        };
        Self {
            current,
            actual: current,
            fault: 0,
            during: 0,
            echo_once: false,
            params: vec![parameter(11), parameter(12)],
            operations: vec![],
        }
    }
}

impl Source for Fake {
    fn query(&mut self, query: Query) -> (i32, Status) {
        self.operations.push(query);
        let mut status = self.current;
        let mut code = 0;
        match query {
            Query::Poll | Query::View => {}
            Query::Refresh | Query::Recheck | Query::Negotiate => {
                if query != Query::Refresh {
                    assert_eq!(status.processing, 0);
                    status = self.actual;
                    status.flags = self.current.flags;
                }
                self.current.flags = self.during;
                if self.echo_once {
                    self.during = 0;
                }
                code = self.fault;
            }
            Query::Reject => {}
        }
        (code, status)
    }

    fn parameters(&mut self) -> Result<Vec<Param>, i32> {
        Ok(self.params.clone())
    }
}

fn started() -> (Runtime, Fake) {
    let mut source = Fake::default();
    let mut runtime = Runtime::default();
    runtime.initialize(&mut source).unwrap();
    let (_, table) = runtime.inspect(&mut source).unwrap();
    assert_eq!(table.len(), 2);
    source.operations.clear();
    (runtime, source)
}

#[test]
fn stop_sounds_reactivates_vst3_once_and_preserves_the_parameter_baseline() {
    let (mut runtime, mut source) = started();
    source.params[0].value = 0.85;
    source.during = IO | VALUES;
    source.echo_once = true;
    assert!(runtime.reactivate(&mut source));
    assert_eq!(
        source.operations,
        [
            Query::Poll,
            Query::Negotiate,
            Query::Poll,
            Query::Recheck,
            Query::Poll,
        ]
    );
    assert_eq!(source.params[0].value, 0.85);
    assert_eq!(runtime.parameters[0].value, 0.25);
    assert!(runtime.inspect(&mut source).unwrap().1.is_empty());
}

#[test]
fn stop_sounds_rejects_vst3_reactivation_while_processing_or_after_timing_drift() {
    for processing in [0, 1] {
        let (mut runtime, mut source) = started();
        source.current.processing = processing;
        source.actual.latency += 1;
        assert!(!runtime.reactivate(&mut source));
        assert_eq!(
            source.operations.contains(&Query::Negotiate),
            processing == 0
        );
        assert_eq!(source.operations.last(), Some(&Query::Reject));
        let error = runtime.inspect(&mut source).err().unwrap();
        assert!(error.contains("stage=stop_sounds"));
        assert!(error.contains(if processing == 0 {
            "latency_changed"
        } else {
            "recheck_failed"
        }));
    }
}

#[test]
fn vst3_status_accepts_large_controllers_without_truncating_or_renumbering() {
    for count in [4145, 4814, 8192] {
        let mut source = Fake {
            params: (0..count).map(|i| parameter(10_000 + i)).collect(),
            ..Fake::default()
        };
        let mut runtime = Runtime::default();
        runtime.initialize(&mut source).unwrap();
        let (_, table) = runtime.inspect(&mut source).unwrap();
        assert_eq!(table.len(), count as usize);
        let last = 10_000 + count - 1;
        assert_eq!(table.last().unwrap().id, last);
        assert_eq!(runtime.indices[&last], count as i32 - 1);

        source.params.reverse();
        source.params[0].title = "Renamed".into();
        source.current.flags = PARAM_TITLES;
        let (_, update) = runtime.inspect(&mut source).unwrap();
        assert_eq!(update.len(), count as usize);
        assert_eq!(update[0].id, last);
        assert_eq!(runtime.indices[&last], 0);
    }
    for (count, last) in [(8193, 8192), (4814, 0), (4814, u32::MAX)] {
        let mut source = Fake {
            params: (0..count - 1).chain([last]).map(parameter).collect(),
            ..Fake::default()
        };
        let mut runtime = Runtime::default();
        let error = runtime.initialize(&mut source).unwrap_err();
        assert!(error.contains("stage=create reason=parameter_metadata"));
        assert!(runtime.indices.is_empty());
    }
}

#[test]
fn vst3_status_keeps_out_of_range_startup_ids_private_across_updates_and_restore() {
    let mut source = Fake {
        params: (0..1103).map(parameter).collect(),
        ..Fake::default()
    };
    source.params.swap(25, 26);
    source.params[26].value = -0.010101010091602802;
    let mut runtime = Runtime::default();
    runtime.initialize(&mut source).unwrap();
    let (_, table) = runtime.inspect(&mut source).unwrap();
    assert_eq!(table.len(), 1102);
    assert!(table.iter().all(|p| p.id != 25));
    assert_eq!(runtime.mapped_index(25), None);
    assert_eq!(runtime.mapped_index(27), Some(27));
    assert_eq!(runtime.mapped_index(28), Some(28));

    // A restored preset can reorder the native rows without a notification.
    source.params[26].value = 0.5;
    source.params.swap(26, 28);
    runtime.after_restore(&mut source).unwrap();
    assert_eq!(runtime.mapped_index(28), Some(26));
    assert_eq!(runtime.mapped_index(25), None);
    assert!(runtime.inspect(&mut source).unwrap().1.is_empty());

    source.current.flags = PARAM_TITLES | VALUES;
    source.params[26].title = "New".into();
    source.params[26].value = 1.;
    source.params[28].value = -0.5;
    let (_, update) = runtime.inspect(&mut source).unwrap();
    assert_eq!(update.len(), 1102);
    assert!(update.iter().all(|p| p.id != 25));
    let renamed = update.iter().find(|p| p.id == 28).unwrap();
    assert_eq!(renamed.title, "New");
    assert_eq!(renamed.value, 0.25);
}

#[test]
fn vst3_status_rechecks_private_rows_and_rejects_new_invalid_values() {
    for value in [f64::NAN, f64::NEG_INFINITY, f64::INFINITY] {
        let mut source = Fake::default();
        source.params[0].value = value;
        assert!(Runtime::default().initialize(&mut source).is_err());
    }
    for restore in [true, false] {
        for case in 0..8 {
            let mut source = Fake::default();
            source.params[0].value = 1.25;
            let mut runtime = Runtime::default();
            runtime.initialize(&mut source).unwrap();
            assert_eq!(runtime.inspect(&mut source).unwrap().1.len(), 1);
            assert_eq!(runtime.mapped_index(11), None);
            match case {
                0 => source.params[0].id = 12,
                1 => source.params[0].id = 13,
                2 => source.params[0].steps = 1,
                3 => source.params[0].automatable = false,
                4 => source.params[0].declared_automatable = false,
                5 => source.params[0].value = f64::NAN,
                6 => source.params[1].value = -0.01,
                _ => {
                    source.params.remove(0);
                }
            }
            let stage = if restore { "restore" } else { "inspect" };
            let error = if restore {
                runtime.after_restore(&mut source).unwrap_err()
            } else {
                source.current.flags = VALUES;
                runtime.inspect(&mut source).err().unwrap()
            };
            assert!(error.contains(&format!("stage={stage} reason=parameter_metadata")));
            assert!(source.operations.contains(&Query::Reject));
            assert_eq!(runtime.inspect(&mut source).err().unwrap(), error);
            assert_eq!(runtime.mapped_index(12), None);
        }
    }
}

#[test]
fn vst3_status_titles_preserve_startup_values_and_reindex_by_id() {
    let (mut runtime, mut source) = started();
    source.current.flags = PARAM_TITLES | IO_TITLES | VALUES;
    source.current.processing = 1;
    source.params.reverse();
    source.params[1].title = "New".into();
    source.params[1].value = 0.75;
    runtime.service(&mut source);
    assert!(!source.operations.contains(&Query::View));
    let (_, table) = runtime.inspect(&mut source).unwrap();
    assert_eq!(runtime.indices[&11], 1);
    assert_eq!(table[1].title, "New");
    assert_eq!(table[1].value, 0.25);
    assert!(runtime.inspect(&mut source).unwrap().1.is_empty());
    for flags in [VALUES, IO_TITLES, 1 << 5, 1 << 6, 1 << 8, 1 << 10] {
        source.current.flags = flags;
        assert!(runtime.inspect(&mut source).unwrap().1.is_empty());
        assert_eq!(source.current.flags, 0);
    }
    assert!(!source.operations.contains(&Query::Negotiate));
}

#[test]
fn vst3_status_defers_until_stopped_and_checks_combined_flags() {
    for flags in [LATENCY, ROUTING, IO, LATENCY | IO | ROUTING | PARAM_TITLES] {
        let (mut runtime, mut source) = started();
        source.current.flags = flags;
        source.current.processing = 1;
        runtime.service(&mut source);
        assert_eq!(source.operations, [Query::Poll]);
        assert_eq!(source.current.flags, flags);
        source.current.processing = 0;
        runtime.service(&mut source);
        assert_eq!(source.current.flags, 0);
        assert_eq!(
            source.operations.contains(&Query::Negotiate),
            flags & IO != 0
        );
        assert_eq!(source.operations.contains(&Query::Recheck), flags & IO == 0);
        assert_eq!(runtime.inspect(&mut source).unwrap().0.latency, 10);
    }
}

#[test]
fn vst3_status_rejects_incompatible_readback_and_sticky_faults_per_instance() {
    for (flags, reason) in [
        (IO | LATENCY | PARAM_TITLES, "latency_changed"),
        (ROUTING, "routing_changed"),
        (IO, "io_changed"),
        (LATENCY, "tail_changed"),
        (IO | RELOAD, "reload_requested"),
        (PARAM_TITLES | MAPPING, "parameter_mapping_changed"),
        (IO_TITLES | (1 << 31), "unknown_flags"),
    ] {
        let (mut runtime, mut source) = started();
        source.current.flags = flags;
        match reason {
            "latency_changed" => source.actual.latency += 1,
            "tail_changed" => source.actual.tail += 1,
            "io_changed" => source.actual.audio_outputs -= 1,
            "routing_changed" => source.fault = 9,
            _ => {}
        }
        runtime.service(&mut source);
        let message = runtime.inspect(&mut source).err().unwrap();
        assert!(message.contains(&format!(
            "stage=inspect reason={reason} flags=0x{flags:08X}"
        )));
        assert!(source.operations.contains(&Query::Reject));
        let calls = source.operations.len();
        source.current.flags = 0;
        assert_eq!(runtime.inspect(&mut source).err().unwrap(), message);
        assert_eq!(source.operations.len(), calls);
        let (mut other, mut independent) = started();
        assert!(other.inspect(&mut independent).is_ok());
        let mut replacement = Runtime::default();
        replacement.initialize(&mut Fake::default()).unwrap();
    }
}

#[test]
fn vst3_status_exceptions_gestures_queue_and_corrupt_replies_are_distinct() {
    for (code, reason) in [
        (1, "wrong_thread"),
        (2, "invalid_gesture"),
        (3, "invalid_value"),
        (4, "queue_overflow"),
        (5, "exception"),
        (6, "processing_failed"),
        (7, "exception"),
        (8, "io_changed"),
        (9, "routing_changed"),
        (10, "recheck_failed"),
        (-99, "invalid_status"),
    ] {
        let (mut runtime, mut source) = started();
        source.current.flags = IO | PARAM_TITLES;
        source.fault = code;
        let err = runtime.inspect(&mut source).err().unwrap();
        assert!(err.contains(&format!("reason={reason} flags=0x00000012")));
        assert_eq!(err.contains("stage=process"), matches!(code, 6 | 7));
    }
    let (mut runtime, mut source) = started();
    source.current.count = 2;
    let err = runtime.inspect(&mut source).err().unwrap();
    assert!(err.contains("reason=invalid_status"));
}

#[test]
fn vst3_status_rejects_parameter_drift_and_bounds_reentrant_callbacks() {
    for case in 0..6 {
        let (mut runtime, mut source) = started();
        source.current.flags = PARAM_TITLES;
        match case {
            0 => source.params[0].steps = 3,
            1 => source.params[0].id = 12,
            2 => source.params[0].id = 13,
            3 => source.params[0].automatable = false,
            4 => source.params[0].value = f64::NAN,
            _ => source.params.clear(),
        }
        let err = runtime.inspect(&mut source).err().unwrap();
        assert!(err.contains("reason=parameter_metadata"));
        assert_eq!(runtime.indices[&11], 0);
    }
    let (mut runtime, mut source) = started();
    source.current.flags = LATENCY;
    source.during = IO;
    let err = runtime.inspect(&mut source).err().unwrap();
    assert!(err.contains("reason=recheck_failed flags=0x0000000A"));
    assert!(source.operations.len() <= 7);
}

#[test]
fn vst3_status_activation_echo_is_checked_without_repeated_negotiation() {
    let (mut runtime, mut source) = started();
    source.current.flags = IO;
    source.during = IO | LATENCY;
    source.echo_once = true;
    runtime.service(&mut source);
    assert_eq!(
        source.operations,
        [
            Query::Poll,
            Query::Negotiate,
            Query::Poll,
            Query::Recheck,
            Query::Poll
        ]
    );
    assert!(runtime.inspect(&mut source).is_ok());
}

#[test]
fn vst3_status_preserves_startup_and_state_failure_context() {
    let mut runtime = Runtime::default();
    let mut source = Fake::default();
    source.current.flags = RELOAD | IO;
    let err = runtime.initialize(&mut source).unwrap_err();
    assert!(err.contains("stage=create reason=reload_requested flags=0x00000003"));
    let err = runtime.state_error(&mut source, "restore", "Readback failed");
    assert!(err.contains("stage=restore reason=reload_requested flags=0x00000003"));
    source.current.flags = VALUES;
    let err = runtime.state_error(&mut source, "capture", "Readback failed");
    assert!(err.contains("stage=capture reason=recheck_failed flags=0x00000004"));
    assert!(err.contains("Readback failed."));
}

#[test]
fn vst3_status_checks_every_known_combination_before_renegotiating() {
    for flags in 0..4096 {
        let (mut runtime, mut source) = started();
        source.current.flags = flags;
        let result = runtime.inspect(&mut source);
        let fatal = flags & (RELOAD | MAPPING) != 0;
        assert_eq!(result.is_err(), fatal, "flags {flags:#x}");
        assert_eq!(
            source.operations.contains(&Query::Negotiate),
            !fatal && flags & IO != 0
        );
        if let Err(error) = result {
            assert!(error.contains(&format!("flags=0x{flags:08X}]")));
            assert!(!source.operations.contains(&Query::View));
        } else {
            assert_eq!(source.current.flags, 0);
        }
    }
}
