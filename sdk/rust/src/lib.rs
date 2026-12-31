//! One invocation reads a frozen, permission-filtered snapshot. The engine
//! validates the returned proposal against the original grants and revision.

mod context;
mod proposal;
mod wire;

pub use context::{
    BeatRange, Context, Event, EventPage, Events, Field, Note, Project, Selection, Track, Transport,
};
pub use proposal::{Proposal, Transaction};
pub use wire::{ABI_VERSION, MAX_REPLY_BYTES, MAX_REQUEST_BYTES, dispatch};

#[cfg(target_arch = "wasm32")]
#[doc(hidden)]
pub use wire::allocate;
#[doc(hidden)]
pub use wire::{call, run_process};

/// Return an English explanation suitable for the user on failure.
pub type Result<T> = std::result::Result<T, String>;
pub type Handler = fn(&Context, &mut Proposal<'_>) -> Result<serde_json::Value>;

/// Export a single handler from a cdylib and reuse it in a binary by returning
/// the generated `run_process()` from `main`. Reserve stdout for the SDK.
#[macro_export]
macro_rules! export_extension {
    ($handler:path) => {
        /// # Safety
        /// The host must supply disjoint buffers valid for the indicated
        /// lengths and keep the module loaded until this call returns.
        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn velto_extension_v1(
            input: *const u8,
            input_len: u32,
            output: *mut u8,
            capacity: u32,
        ) -> u32 {
            // SAFETY: The host guarantees the buffer contract above.
            unsafe { $crate::call(input, input_len, output, capacity, $handler) }
        }

        #[cfg(target_arch = "wasm32")]
        #[unsafe(no_mangle)]
        pub extern "C" fn velto_alloc_v1(size: i32) -> i32 {
            $crate::allocate(size)
        }

        pub fn run_process() -> ::std::process::ExitCode {
            $crate::run_process($handler)
        }
    };
}
