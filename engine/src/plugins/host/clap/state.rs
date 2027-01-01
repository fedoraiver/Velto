//! CLAP has a single opaque stream. A controller stream must never be discarded.
use super::{Instance, Snapshot, abi::*};

struct Buffer {
    data: Vec<u8>,
    failed: bool,
}

unsafe extern "C" fn write(stream: *const Writer, data: *const u8, count: u64) -> i64 {
    // SAFETY: save lends a readable span. The worker exclusively owns the
    // context until save returns, including across short or repeated writes.
    unsafe {
        let buffer = &mut *(*stream).ctx.cast::<Buffer>();
        if count == 0 {
            return 0;
        }
        if data.is_null() || count > (64 * 1024 * 1024 - buffer.data.len()) as u64 {
            buffer.failed = true;
            return -1;
        }
        buffer
            .data
            .extend_from_slice(std::slice::from_raw_parts(data, count as usize));
        count as i64
    }
}

unsafe extern "C" fn read(stream: *const Reader, data: *mut u8, count: u64) -> i64 {
    // SAFETY: load lends a writable span. Return a short read at EOF.
    unsafe {
        let bytes = &mut *(*stream).ctx.cast::<&[u8]>();
        let n = bytes.len().min(count as usize);
        if n == 0 {
            return 0;
        }
        if data.is_null() {
            return -1;
        }
        std::ptr::copy_nonoverlapping(bytes.as_ptr(), data, n);
        *bytes = &bytes[n..];
        n as i64
    }
}

impl Instance {
    pub(in super::super) fn capture(&self, mode: u32) -> Result<Option<Snapshot>, String> {
        // CLAP uses explicit state capture. Idle polls cannot create history.
        if mode == 1 {
            return Ok(None);
        }
        let mut buffer = Buffer {
            data: vec![],
            failed: false,
        };
        let stream = Writer {
            ctx: (&raw mut buffer).cast(),
            write,
        };
        // SAFETY: serialized on the worker main thread while the stream is live.
        unsafe {
            let state = self
                .extension::<State>(c"clap.state")
                .ok_or("CLAP state unavailable")?;
            if !(state.save)(self.handle, &stream) || buffer.failed {
                return Err("CLAP state save failed or exceeded 64 MiB".into());
            }
        }
        Ok(Some(Snapshot {
            component: buffer.data,
            controller: None,
        }))
    }

    pub(in super::super) fn restore(&mut self, snapshot: &Snapshot) -> Result<(), String> {
        if snapshot.controller.is_some() {
            return Err("CLAP does not accept controller streams".into());
        }
        // A hidden view may still display the old program after a state load.
        #[cfg(windows)]
        self.frame.discard_hidden();
        let mut bytes = snapshot.component.as_slice();
        let stream = Reader {
            ctx: (&raw mut bytes).cast(),
            read,
        };
        // SAFETY: main thread only, with processing excluded by the worker.
        unsafe {
            let state = self
                .extension::<State>(c"clap.state")
                .ok_or("CLAP state unavailable")?;
            if !(state.load)(self.handle, &stream) || !bytes.is_empty() {
                return Err("CLAP state restore failed or left unread bytes".into());
            }
        }
        Ok(())
    }
}
