//! Correlate a worker failure with the exact placed device, including before
//! its first successful poll. The host list is scoped to the current document.
use crate::tr;
use serde_json::Value;

pub(crate) fn detail(
    rows: &Value,
    id: &str,
    generation: Option<u64>,
    class: &str,
    pin: Option<&str>,
    zh: bool,
) -> Option<String> {
    let pin = pin?;
    let row = rows.as_array()?.iter().find(|row| {
        row["instance"] == id && row["class_id"] == class && row["fingerprint"] == pin
    })?;
    let actual = row["generation"].as_u64()?;
    if generation.is_some_and(|n| n != actual && row["retry_of"] != n) {
        return None;
    }
    let flags = u32::try_from(row["flags"].as_u64()?).ok()?;
    let stage = match row["stage"].as_str()? {
        "create" => "Creating plug-in",
        "inspect" => "Checking status",
        "process" => "Processing block",
        "capture" => "Reading plug-in state",
        "restore" => "Restoring plug-in state",
        _ => return None,
    };
    let reason = match row["reason"].as_str()? {
        "latency_changed" => {
            "Latency changed. Check delay compensation before restarting the group."
        }
        "tail_changed" => {
            "Tail length changed. Review the effect settings before restarting the group."
        }
        "io_changed" => {
            "The bus layout changed. Verify the inputs and outputs before restarting the group."
        }
        "routing_changed" => {
            "Plug-in routing changed. Check the connections before restarting the group."
        }
        "reload_requested" => {
            "The plug-in requested a reload. Review the saved state before restarting the group."
        }
        "parameter_mapping_changed" => {
            "Parameter identities or capabilities changed. Check automation before reloading."
        }
        "parameter_metadata" => "Could not refresh parameter names. Check the plug-in version.",
        "wrong_thread" => "Unexpected callback thread. Check for a plug-in update.",
        "invalid_gesture" => "Invalid parameter gesture. Check the controller mapping.",
        "invalid_value" => "Invalid parameter value. Check the parameter and automation.",
        "queue_overflow" => "The event queue overflowed. Reduce simultaneous parameter changes.",
        "exception" => "Plug-in exception. Check the plug-in version and saved state.",
        "invalid_status" => "Invalid plug-in status. Check the plug-in version.",
        "unknown_flags" => "Unrecognized change flags. Check the plug-in and bridge versions.",
        "recheck_failed" => "Configuration check failed. Review the buses and saved state.",
        "processing_failed" => "Processing failed. Review the plug-in configuration.",
        _ => return None,
    };
    Some(format!(
        "{id} · {} {actual} · {} · 0x{flags:08X} · {} {}",
        tr(zh, "Host generation"),
        tr(zh, stage),
        tr(zh, reason),
        tr(zh, "Restarting can discard unsaved plug-in changes.")
    ))
}
