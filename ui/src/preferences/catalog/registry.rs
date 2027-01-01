use super::super::{AUDIO_DEVICES, HISTORY_SETTINGS, MIDI_PORTS};
use super::{DEFAULTS, Desktop, KEYBOARD, MOUSE, Mode, Setting, Sources, controls};
use crate::theme::{GridDetail, KeyStyle, ZOOM_PERCENT};
use velto_protocol::BackupSettings;

type Group = (usize, &'static str);

const fn link(
    id: &'static str,
    (page, target): Group,
    label: &'static str,
    changed: fn(&Desktop, &Sources<'_>, bool) -> bool,
) -> Setting {
    Setting {
        id,
        page,
        target,
        label,
        help: "",
        mode: Mode::Link(changed),
    }
}

fn informational(_: &Desktop, _: &Sources<'_>, _: bool) -> bool {
    false
}

// Generate the editor, comparison and single-field reset from the same typed
// field access. Only the fields declared here participate in bulk resets.
macro_rules! field {
    ($group:expr, $label:literal, $first:ident $(.$nested:ident)*, $widget:ident($($args:expr),*) $(, $help:literal)?) => {
        Setting {
            id: concat!(stringify!($first), $(".", stringify!($nested)),*),
            page: $group.0,
            target: $group.1,
            label: $label,
            help: concat!($($help)?),
            mode: Mode::Edit {
                draw: |ui, d, _, label, help| controls::$widget(ui, &mut d.$first$(.$nested)*, label, help, $($args),*),
                changed: |d| d.$first$(.$nested)* != DEFAULTS.$first$(.$nested)*,
                reset: |d| d.$first$(.$nested)* = DEFAULTS.$first$(.$nested)*,
            },
        }
    };
}

const NOTIFICATIONS: Group = (0, "Notification duration (seconds)");
const PALETTE: Group = (1, "Palette");
const TYPE: Group = (1, "Type");
const SIZE: Group = (1, "Sizing");
const CANVAS: Group = (1, "Canvas");
const STATES: Group = (1, "States");
const AUDIO: Group = (AUDIO_DEVICES, "Audio devices");
const PORTS: Group = (MIDI_PORTS, "MIDI ports");
const PLUGINS: Group = (7, "Plug-ins");
const FOLDERS: Group = (7, "Plug-in search folders");
const KEYS: Group = (KEYBOARD, "Keyboard & Layers");
const POINTER: Group = (MOUSE, "Mouse");
const EXTENSIONS: Group = (5, "Extensions");
const BACKUPS: Group = (HISTORY_SETTINGS, "Automatic backups");
const PACKAGES: Group = (11, "Project packages");
const SESSIONS: Group = (9, "Sessions");
const COLLABORATION: Group = (10, "Collaboration");

pub(super) static SETTINGS: &[Setting] = &[
    link("language", (0, "Language"), "Language", |_, _, zh| zh),
    field!(
        NOTIFICATIONS,
        "Notification duration (seconds)",
        notification_seconds,
        duration(),
        "Set to 0 to hide message bubbles."
    ),
    link(
        "settings_file",
        (0, "Local settings file"),
        "Local settings file",
        informational,
    ),
    link(
        "piano_scale",
        (1, "Piano roll scale"),
        "Piano roll scale",
        |d, _, _| d.piano_scale != DEFAULTS.piano_scale,
    ),
    link("titlebar", (1, "Title bar"), "Title bar", |d, _, _| {
        d.titlebar != DEFAULTS.titlebar
    }),
    link("palette", PALETTE, "Palette", |d, _, _| {
        let a = &d.theme;
        let b = &DEFAULTS.theme;
        [
            a.bg, a.panel, a.raised, a.line, a.text, a.muted, a.accent, a.success, a.warning,
        ] != [
            b.bg, b.panel, b.raised, b.line, b.text, b.muted, b.accent, b.success, b.warning,
        ]
    }),
    field!(
        PALETTE,
        "Interface zoom",
        theme.base.zoom_percent,
        number(ZOOM_PERCENT),
        "Scale the interface as a percentage."
    ),
    field!(
        PALETTE,
        "Interface animations",
        theme.base.interface_animations,
        switch(),
        "Animate panel movement and reordering."
    ),
    link(
        "source_syntax",
        (1, "Source syntax"),
        "Source syntax",
        |d, _, _| d.theme.source_syntax != DEFAULTS.theme.source_syntax,
    ),
    field!(TYPE, "Font size", theme.base.font, number(10.0..=20.)),
    field!(
        TYPE,
        "Proportional numbers",
        theme.base.typography.proportional_values,
        switch()
    ),
    link("type", TYPE, "Type", |d, _, _| {
        let mut sizes = d.theme.typography;
        sizes.proportional_values = DEFAULTS.theme.typography.proportional_values;
        sizes != DEFAULTS.theme.typography
    }),
    field!(SIZE, "Spacing", theme.base.padding, number(2.0..=12.)),
    field!(SIZE, "Corner radius", theme.base.radius, number(0..=12)),
    field!(SIZE, "Stroke", theme.base.stroke, number(0.0..=3.)),
    field!(SIZE, "Shadow blur", theme.base.shadow, number(0..=32)),
    field!(SIZE, "Track height", theme.base.row, number(38.0..=152.)),
    field!(
        SIZE,
        "Piano row height",
        theme.base.piano_row,
        number(10.0..=30.)
    ),
    field!(SIZE, "Velocity lane", theme.base.velocity_lane, switch()),
    field!(SIZE, "Mixer width", theme.base.strip, number(92.0..=190.)),
    field!(SIZE, "Fader width", theme.base.fader, number(12.0..=40.)),
    Setting {
        id: "theme.base.canvas.grid",
        page: 1,
        target: "Canvas",
        label: "Grid visibility",
        help: "",
        mode: Mode::Edit {
            draw: |ui, d, zh, label, _| {
                controls::choice(
                    ui,
                    &mut d.theme.base.canvas.grid,
                    label,
                    &[
                        (GridDetail::Full, "Subdivisions"),
                        (GridDetail::Beats, "Beat lines"),
                        (GridDetail::Bars, "Bar lines"),
                        (GridDetail::Off, "Off"),
                    ],
                    zh,
                )
            },
            changed: |d| d.theme.canvas.grid != DEFAULTS.theme.canvas.grid,
            reset: |d| d.theme.base.canvas.grid = DEFAULTS.theme.canvas.grid,
        },
    },
    field!(
        CANVAS,
        "Minimum grid spacing",
        theme.base.canvas.min_spacing,
        number(4.0..=40.)
    ),
    field!(
        CANVAS,
        "Drag guides and values",
        theme.base.canvas.guides,
        switch()
    ),
    link("grid_color", CANVAS, "Grid color", |d, _, _| {
        d.theme.canvas.grid_color.is_some()
    }),
    link("waveform_color", CANVAS, "Waveform color", |d, _, _| {
        d.theme.canvas.waveform_color.is_some()
    }),
    link(
        "selection_color",
        CANVAS,
        "Selection and preview",
        |d, _, _| d.theme.canvas.feedback.is_some(),
    ),
    Setting {
        id: "theme.base.canvas.piano_keys.style",
        page: 1,
        target: "Canvas",
        label: "Piano roll keys",
        help: "",
        mode: Mode::Edit {
            draw: |ui, d, zh, label, _| {
                controls::choice(
                    ui,
                    &mut d.theme.base.canvas.piano_keys.style,
                    label,
                    &[
                        (KeyStyle::Realistic, "Realistic"),
                        (KeyStyle::Flat, "Flat"),
                        (KeyStyle::Minimal, "Minimal"),
                    ],
                    zh,
                )
            },
            changed: |d| d.theme.canvas.piano_keys.style != DEFAULTS.theme.canvas.piano_keys.style,
            reset: |d| {
                d.theme.base.canvas.piano_keys.style = DEFAULTS.theme.canvas.piano_keys.style
            },
        },
    },
    field!(
        CANVAS,
        "Keyboard width",
        theme.base.canvas.piano_keys.width,
        number(48.0..=160.)
    ),
    field!(
        CANVAS,
        "Black key length",
        theme.base.canvas.piano_keys.black_percent,
        number(35..=85)
    ),
    field!(
        CANVAS,
        "Piano key corner radius",
        theme.base.canvas.piano_keys.radius,
        number(0..=8)
    ),
    link("key_colors", CANVAS, "Piano key colors", |d, _, _| {
        let a = d.theme.canvas.piano_keys;
        let b = DEFAULTS.theme.canvas.piano_keys;
        (a.white, a.black, a.pressed) != (b.white, b.black, b.pressed)
    }),
    field!(
        CANVAS,
        "Clip gap",
        theme.base.canvas.clip_gap,
        number(0.0..=12.)
    ),
    field!(
        CANVAS,
        "Note gap",
        theme.base.canvas.note_gap,
        number(0.0..=5.)
    ),
    field!(
        CANVAS,
        "Velocity stem width",
        theme.base.canvas.velocity_width,
        number(1.0..=8.)
    ),
    field!(
        CANVAS,
        "Pad gap",
        theme.base.canvas.step_gap,
        number(0.0..=8.)
    ),
    link("velocity_height", CANVAS, "Velocity height", |d, _, _| {
        d.theme.canvas.velocity_height.is_some()
    }),
    link("step_height", CANVAS, "Pad height", |d, _, _| {
        d.theme.canvas.step_height.is_some()
    }),
    link("strip_gap", CANVAS, "Channel gap", |d, _, _| {
        d.theme.canvas.strip_gap.is_some()
    }),
    link("cursor", (1, "Cursors"), "Cursors", |d, _, _| {
        d.theme.cursor != DEFAULTS.theme.cursor
    }),
    link("states", STATES, "States", |d, _, _| {
        d.theme.semantic != DEFAULTS.theme.semantic
    }),
    field!(
        STATES,
        "Disabled opacity",
        theme.base.disabled_alpha,
        number(0.2..=0.9)
    ),
    link("components", (1, "Components"), "Components", |d, _, _| {
        d.theme.components != DEFAULTS.theme.components
    }),
    link("panels", (1, "Panels"), "Panels", |d, _, _| {
        !d.theme.panel_overrides.is_empty()
    }),
    link("theme_json", (1, "JSON"), "Copy theme JSON", informational),
    link("workspace", (3, "Workspace"), "Workspace", |d, _, _| {
        d.workspace != DEFAULTS.workspace || !d.layouts.is_empty()
    }),
    link("toolbar", (3, "Toolbar"), "Toolbar", |d, _, _| {
        d.toolbar != DEFAULTS.toolbar
    }),
    link("audio.output", AUDIO, "Output device", |_, s, _| {
        s.status.devices.settings.output.is_some()
    }),
    link("audio.input", AUDIO, "Input device", |_, s, _| {
        s.status.devices.settings.input.is_some()
    }),
    link("audio.channels", AUDIO, "Channel routing", |_, s, _| {
        let settings = &s.status.devices.settings;
        !settings.output_channels.is_empty()
            || !settings.input_channels.is_empty()
            || !settings.bus_outputs.is_empty()
    }),
    link("audio.sample_rate", AUDIO, "Sample rate", |_, s, _| {
        s.status.devices.settings.sample_rate.is_some()
    }),
    link("audio.buffer_frames", AUDIO, "Buffer size", |_, s, _| {
        s.status.devices.settings.buffer_frames.is_some()
    }),
    link(
        "audio.monitor",
        AUDIO,
        "Monitor through track",
        informational,
    ),
    link("audio.refresh", AUDIO, "Refresh devices", informational),
    link(
        "midi_bindings",
        (MIDI_PORTS, "MIDI Learn"),
        "MIDI Learn",
        |d, _, _| !d.midi_bindings.is_empty(),
    ),
    link(
        "retrospective_midi",
        (MIDI_PORTS, "Retrospective MIDI"),
        "Retrospective MIDI",
        informational,
    ),
    link("midi_ports", PORTS, "MIDI ports", informational),
    link(
        "midi_reconnect",
        PORTS,
        "Reconnect automatically",
        informational,
    ),
    field!(
        PLUGINS,
        "Automatically start plug-ins after adding or replacing them",
        auto_start_plugins,
        switch(),
        "Only start plug-ins you trust."
    ),
    field!(
        PLUGINS,
        "Automatically open the editor after adding or replacing a plug-in",
        auto_open_plugin_editors,
        switch(),
        "Requires automatic plug-in startup."
    ),
    Setting {
        id: "plugin_format_order",
        page: 7,
        target: "Format priority",
        label: "Format priority",
        help: "New devices use the first available format. Existing devices keep their format.",
        mode: Mode::Edit {
            draw: |ui, d, zh, _, _| crate::plugins::format_priority(ui, d, zh),
            changed: crate::plugins::format_priority_changed,
            reset: |d| {
                d.extra.remove("plugin_format_order");
            },
        },
    },
    link(
        "plugin_products",
        (7, "Group plug-in formats"),
        "Group plug-in formats",
        |d, _, _| {
            d.extra
                .get("plugin_products")
                .is_some_and(|v| v.as_array().is_none_or(|a| !a.is_empty()))
        },
    ),
    link(
        "plugin_folders",
        FOLDERS,
        "Plug-in search folders",
        informational,
    ),
    link("plugin_scan", FOLDERS, "Discover plug-ins", informational),
    link(
        "keymaps",
        (KEYBOARD, "Keyboard presets"),
        "Input presets",
        |d, _, _| d.keymaps != DEFAULTS.keymaps,
    ),
    link("keys", KEYS, "All bindings", |d, _, _| {
        d.keys != DEFAULTS.keys
    }),
    link("layers", KEYS, "Layer settings", |d, _, _| {
        d.layers != DEFAULTS.layers
    }),
    field!(
        POINTER,
        "Reverse wheel zoom",
        gestures.reverse_zoom,
        switch(),
        "Reverse the direction of mouse wheel zoom."
    ),
    field!(
        POINTER,
        "Audition note edits",
        gestures.audition_edits,
        switch(),
        "Play notes while drawing, moving or resizing them."
    ),
    field!(
        POINTER,
        "Right-click erases",
        gestures.right_erase,
        switch(),
        "Remove notes with the right mouse button."
    ),
    field!(
        POINTER,
        "Shift bypasses snap",
        gestures.shift_bypass_snap,
        switch(),
        "Temporarily ignore the time grid when dragging."
    ),
    field!(
        POINTER,
        "Drag sensitivity",
        sensitivity,
        number(0.1..=4.),
        "Adjust how quickly dragged values change."
    ),
    link("note_drag", POINTER, "Dragging notes", |d, _, _| {
        d.gestures.note_drag != DEFAULTS.gestures.note_drag
    }),
    link("clip_drag", POINTER, "Dragging clips", |d, _, _| {
        d.gestures.clip_drag != DEFAULTS.gestures.clip_drag
    }),
    link(
        "zoom_bindings",
        (MOUSE, "Zoom and pan gestures"),
        "Zoom and pan gestures",
        |d, _, _| d.zoom_bindings != DEFAULTS.zoom_bindings,
    ),
    link(
        "mouse_bindings",
        (MOUSE, "Mouse bindings"),
        "Mouse actions",
        |d, _, _| d.mouse_bindings != DEFAULTS.mouse_bindings,
    ),
    link("placements", EXTENSIONS, "Scripts and macros", |d, _, _| {
        d.placements.values().any(|p| p != &Default::default())
    }),
    link("jobs", EXTENSIONS, "Jobs and logs", informational),
    link(
        "backups.enabled",
        BACKUPS,
        "Automatic backups",
        |_, s, _| s.backups.enabled != BackupSettings::default().enabled,
    ),
    link(
        "backups.interval_seconds",
        BACKUPS,
        "Interval (seconds)",
        |_, s, _| s.backups.interval_seconds != BackupSettings::default().interval_seconds,
    ),
    link("backups.keep", BACKUPS, "Copies per project", |_, s, _| {
        s.backups.keep != BackupSettings::default().keep
    }),
    link(
        "history.retention",
        (HISTORY_SETTINGS, "History retention"),
        "History retention",
        |d, _, _| d.history.retention_changed(),
    ),
    link(
        "history.storage",
        (HISTORY_SETTINGS, "History storage"),
        "History storage",
        |d, _, _| d.history.storage_changed(),
    ),
    link("package", PACKAGES, "Current package", informational),
    link(
        "package.links",
        PACKAGES,
        "Repair a media link",
        informational,
    ),
    #[cfg(windows)]
    link(
        "package.association",
        PACKAGES,
        "Windows file association (.veltopack)",
        informational,
    ),
    link("session", SESSIONS, "Current session", informational),
    link("session.media", SESSIONS, "Add media folder", informational),
    link(
        "session.access",
        SESSIONS,
        "Participants in this session",
        informational,
    ),
    link(
        "session.follow",
        SESSIONS,
        "Follow selection",
        informational,
    ),
    link("proposals", COLLABORATION, "Proposals", informational),
    link("draft", COLLABORATION, "My draft", informational),
    link(
        "transactions",
        COLLABORATION,
        "Workspace history",
        informational,
    ),
    link("commits", COLLABORATION, "Git snapshots", informational),
    link(
        "undo_change",
        COLLABORATION,
        "Selective undo",
        informational,
    ),
    link("session_mode", COLLABORATION, "Session mode", informational),
];
