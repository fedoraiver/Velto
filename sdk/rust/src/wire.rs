use crate::{Context, Handler, Proposal, Result, proposal::Reply};
use serde::Serialize;
use serde_json::{Value, json};
use std::io::{self, Read, Write};
use std::process::ExitCode;

#[cfg(test)]
mod tests;

pub const ABI_VERSION: u32 = 1;
pub const MAX_REQUEST_BYTES: usize = 32 * 1024 * 1024;
pub const MAX_REPLY_BYTES: usize = 1024 * 1024;

fn execute(input: &[u8], handler: Handler) -> Result<Vec<u8>> {
    if input.len() > MAX_REQUEST_BYTES {
        return Err("Extension request exceeds 32 MiB.".into());
    }
    // Serde also accepts positional arrays for structs. Require a named envelope.
    if input.iter().find(|b| !b.is_ascii_whitespace()) != Some(&b'{') {
        return Err("Expected a JSON request object.".into());
    }
    let context: Context =
        serde_json::from_slice(input).map_err(|_| "Invalid extension request.")?;
    if context.abi != ABI_VERSION {
        return Err("Unsupported extension ABI version.".into());
    }
    if !context.id.starts_with("user.")
        || !(6..=96).contains(&context.id.len())
        || !context
            .id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
    {
        return Err("Expected a user action ID.".into());
    }
    if !context.args.is_object() {
        return Err("Expected an action arguments object.".into());
    }
    if let Some(grants) = context.snapshot.get("capabilities")
        && !grants
            .as_array()
            .is_some_and(|items| items.iter().all(Value::is_string))
    {
        return Err("Expected a list of granted permissions.".into());
    }
    let mut proposal = Proposal {
        context: &context,
        reply: Reply::default(),
    };
    proposal.reply.result = handler(&context, &mut proposal)?;

    #[derive(Serialize)]
    struct Success {
        abi: u32,
        ok: bool,
        reply: Reply,
    }
    let envelope = Success {
        abi: ABI_VERSION,
        ok: true,
        reply: proposal.reply,
    };
    // Bound serialization itself, including string escaping and envelope bytes.
    let mut bytes = vec![0; MAX_REPLY_BYTES];
    let mut writer = io::Cursor::new(bytes.as_mut_slice());
    serde_json::to_writer(&mut writer, &envelope).map_err(|_| "Extension reply exceeds 1 MiB.")?;
    let written = writer.position() as usize;
    bytes.truncate(written);
    Ok(bytes)
}

fn failure(message: &str) -> Vec<u8> {
    let reason: String = message.trim().chars().take(1024).collect();
    let reason = if reason.is_empty() {
        "Extension failed."
    } else {
        &reason
    };
    json!({"abi": ABI_VERSION, "ok": false, "error": reason})
        .to_string()
        .into_bytes()
}

/// Handle one unframed request. Only successful handlers can return proposals.
/// A panic on an unwinding target produces a generic error without its payload.
pub fn dispatch(input: &[u8], handler: Handler) -> Vec<u8> {
    match std::panic::catch_unwind(|| execute(input, handler)) {
        Ok(Ok(bytes)) => bytes,
        Ok(Err(message)) => failure(&message),
        Err(payload) => {
            // Release normal payloads. Never unwind across the ABI even if a
            // user-defined payload panics again during Drop.
            let cleanup = std::panic::AssertUnwindSafe(|| drop(payload));
            if let Err(second) = std::panic::catch_unwind(cleanup) {
                std::mem::forget(second);
            }
            failure("Extension panicked.")
        }
    }
}

/// # Safety
/// The caller supplies readable input and writable output in distinct live
/// buffers of the specified lengths. Neither pointer is retained.
pub unsafe fn call(
    input: *const u8,
    input_len: u32,
    output: *mut u8,
    capacity: u32,
    handler: Handler,
) -> u32 {
    let len = input_len as usize;
    if input.is_null()
        || output.is_null()
        || !(1..=MAX_REQUEST_BYTES).contains(&len)
        || capacity == 0
    {
        return 0;
    }
    // SAFETY: The caller provides initialized input for the duration of this call.
    let request = unsafe { std::slice::from_raw_parts(input, len) };
    let response = dispatch(request, handler);
    if response.len() > capacity as usize {
        return 0;
    }
    // SAFETY: A fresh SDK allocation cannot overlap the caller's live output.
    unsafe { std::ptr::copy_nonoverlapping(response.as_ptr(), output, response.len()) };
    response.len() as u32
}

#[cfg(target_arch = "wasm32")]
pub fn allocate(size: i32) -> i32 {
    use std::sync::atomic::{AtomicUsize, Ordering};

    // A new instance serves exactly one request and one fixed-size reply.
    // The host may allocate these two regions in either order.
    static FIRST_SIZE: AtomicUsize = AtomicUsize::new(0);
    if !(1..=MAX_REQUEST_BYTES as i32).contains(&size) {
        return 0;
    }
    let size = size as usize;
    let Ok(layout) = std::alloc::Layout::array::<u8>(size) else {
        return 0;
    };
    let first = FIRST_SIZE.load(Ordering::Relaxed);
    let next = match first {
        0 => size,
        usize::MAX => return 0,
        _ if first == MAX_REPLY_BYTES || size == MAX_REPLY_BYTES => usize::MAX,
        _ => return 0,
    };
    if FIRST_SIZE
        .compare_exchange(first, next, Ordering::Relaxed, Ordering::Relaxed)
        .is_err()
    {
        return 0;
    }
    // SAFETY: Both allocations have nonzero size and remain live until the
    // host drops this single-use instance. A null allocation signals failure.
    unsafe { std::alloc::alloc(layout) as i32 }
}

fn exchange(mut input: impl Read, mut output: impl Write, handler: Handler) -> io::Result<()> {
    let mut header = [0; 4];
    input.read_exact(&mut header)?;
    let len = u32::from_le_bytes(header) as usize;
    if !(1..=MAX_REQUEST_BYTES).contains(&len) {
        return Err(io::Error::other("Invalid extension request length."));
    }
    let mut request = vec![0; len];
    input.read_exact(&mut request)?;
    if input.read(&mut [0])? != 0 {
        return Err(io::Error::other("Expected EOF after the request."));
    }
    let response = dispatch(&request, handler);
    output.write_all(&(response.len() as u32).to_le_bytes())?;
    output.write_all(&response)?;
    output.flush()
}

pub fn run_process(handler: Handler) -> ExitCode {
    if std::env::args_os().len() != 1 {
        return ExitCode::FAILURE;
    }
    match exchange(io::stdin().lock(), io::stdout().lock(), handler) {
        Ok(()) => ExitCode::SUCCESS,
        Err(_) => ExitCode::FAILURE,
    }
}
