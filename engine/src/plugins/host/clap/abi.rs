//! Local names for the generated CLAP types. No native pointer enters the IPC.
#[cfg_attr(test, allow(unused_imports))]
pub(super) use crate::plugins::clap_ffi::{
    self as ffi, clap_audio_buffer as Audio, clap_audio_port_info as AudioPort,
    clap_event_header as Header, clap_event_midi as Midi, clap_event_note as Note,
    clap_event_note_expression as Expression, clap_event_param_value as Value,
    clap_event_transport as Transport, clap_host as Host, clap_host_note_ports as HostNotePorts,
    clap_input_events as Input, clap_istream as Reader, clap_note_port_info as NotePort,
    clap_ostream as Writer, clap_output_events as Output, clap_param_info as ParamInfo,
    clap_plugin as Plugin, clap_plugin_audio_ports as AudioPorts, clap_plugin_latency as Latency,
    clap_plugin_note_ports as NotePorts, clap_plugin_params as Params,
    clap_plugin_render as Render, clap_plugin_state as State, clap_plugin_tail as Tail,
    clap_process as Process,
};

pub(super) type Handle = *const Plugin;

impl Header {
    pub(super) fn new<T>(kind: u16, time: u32) -> Self {
        Self {
            size: size_of::<T>() as u32,
            time,
            space_id: ffi::CLAP_CORE_EVENT_SPACE_ID,
            type_: kind,
            flags: 0,
        }
    }
}
