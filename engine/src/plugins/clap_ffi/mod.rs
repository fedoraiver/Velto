//! Shared by discovery, the isolated worker and the standalone scanner fixture.
#[allow(dead_code, non_camel_case_types)]
mod generated;
pub(super) use generated::*;

pub(super) const VERSION: clap_version = clap_version {
    major: CLAP_VERSION_MAJOR,
    minor: CLAP_VERSION_MINOR,
    revision: CLAP_VERSION_REVISION,
};

// Pin the assumptions that must survive regeneration. Bindgen also checks
// size, alignment and every field offset against each target's C layout.
const _: () = {
    use std::mem::offset_of;
    assert!(VERSION.major == 1 && VERSION.minor == 2 && VERSION.revision == 11);
    assert!(size_of::<clap_plugin_entry>() == 40 && size_of::<clap_plugin_factory>() == 24);
    assert!(size_of::<clap_plugin_descriptor>() == 88);
    assert!(size_of::<clap_host>() == 88 && size_of::<clap_plugin>() == 96);
    assert!(offset_of!(clap_plugin, reset) == 64 && offset_of!(clap_plugin, process) == 72);
    assert!(size_of::<clap_event_header>() == 16 && CLAP_CORE_EVENT_SPACE_ID == 0);
    assert!(offset_of!(clap_event_note, header) == 0);
    assert!(offset_of!(clap_event_note_expression, header) == 0);
    assert!(offset_of!(clap_event_midi, header) == 0);
    assert!(offset_of!(clap_event_param_value, header) == 0);
    assert!(size_of::<clap_process>() == 64 && offset_of!(clap_process, in_events) == 48);
    assert!(size_of::<clap_window>() == 16 && size_of::<clap_plugin_gui>() == 120);
    assert!(CLAP_PROCESS_CONTINUE == 1 && CLAP_PROCESS_SLEEP == 4);
    assert!(CLAP_RENDER_REALTIME == 0 && CLAP_RENDER_OFFLINE == 1);
};
