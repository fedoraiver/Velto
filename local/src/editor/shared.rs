//! Optional, single-slot GPU transport for one authenticated editor mailbox.
//! No peer-supplied pointers, handles, names, dimensions or fence values.
use super::Mailbox;
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering::*};

#[repr(C, align(64))]
pub(super) struct Control {
    state: AtomicU32,
    adapter: AtomicU64,
    #[cfg(windows)]
    view: velto_plugin_view::Presentation,
    #[cfg(windows)]
    demand: velto_plugin_view::PreviewDemand,
}

// A freshly zeroed section needs no renderer or capability exchange.
const CPU: u32 = 0;
const OFFER: u32 = 1;
const WRITE: u32 = 2;
const READY: u32 = 3;
const READ: u32 = 4;
const RETIRED: u32 = 5;
const NATIVE_HIDDEN: u32 = 6;
const NATIVE_VISIBLE: u32 = 7;

#[derive(Debug, PartialEq, Eq)]
pub enum Slot {
    Cpu,
    Offered,
    Writable,
    Ready,
    Reading,
    Native,
}

/// Both sides derive this from the same single-use placement nonce. The
/// desktop creates the resource before sending that placement to the worker.
pub fn texture_name(nonce: [u8; 16]) -> Vec<u16> {
    format!("Local\\VeltoEditor_{:032x}\0", u128::from_le_bytes(nonce))
        .encode_utf16()
        .collect()
}

pub fn adapter_id(low: u32, high: i32) -> u64 {
    u64::from(low) | (high as u64) << 32
}

impl Mailbox {
    fn advance(&self, desktop: bool, from: u32, to: u32) -> bool {
        self.section.desktop.is_some() == desktop
            && !self.closed()
            && self
                .header()
                .shared
                .state
                .compare_exchange(from, to, AcqRel, Acquire)
                .is_ok()
    }

    /// Called before exposing the nonce. A rejected offer stays on CPU for
    /// this entire placement, including after a late completion callback.
    pub fn offer_texture(&self, adapter: u64) -> bool {
        if adapter == 0 || self.section.desktop.is_none() || self.closed() {
            return false;
        }
        let control = &self.header().shared;
        control
            .adapter
            .compare_exchange(0, adapter, Relaxed, Relaxed)
            .is_ok()
            && self.advance(true, CPU, OFFER)
    }

    pub fn texture_slot(&self) -> Slot {
        if self.closed() {
            return Slot::Cpu;
        }
        match self.header().shared.state.load(Acquire) {
            OFFER => Slot::Offered,
            WRITE => Slot::Writable,
            READY => Slot::Ready,
            READ => Slot::Reading,
            NATIVE_HIDDEN | NATIVE_VISIBLE => Slot::Native,
            _ => Slot::Cpu,
        }
    }

    /// The desktop can request a preview before the worker binds, but cannot
    /// use the request as a placement grant or extend a closed mapping.
    #[cfg(windows)]
    pub fn request_preview(&self, wanted: bool) {
        if self.section.desktop.is_some() && !self.closed() {
            self.header()
                .shared
                .demand
                .request(wanted, velto_plugin_view::win32::tick_ms());
        }
    }

    #[cfg(windows)]
    pub fn preview_requested(&self) -> bool {
        !self.closed()
            && self
                .header()
                .shared
                .demand
                .active(velto_plugin_view::win32::tick_ms())
    }

    /// Bind before any frame publication. Only the worker claims a stream.
    #[cfg(windows)]
    pub fn request_native(&self) -> bool {
        self.section.desktop.is_none()
            && !self.closed()
            && self.sequence() == 0
            && matches!(self.texture_slot(), Slot::Offered | Slot::Cpu)
            && self.header().shared.view.bind()
    }

    #[cfg(windows)]
    pub fn native_requested(&self) -> bool {
        !self.closed() && self.header().shared.view.bound()
    }

    #[cfg(windows)]
    pub fn present_layout(&self, layout: velto_plugin_view::Layout) {
        if self.section.desktop.is_some() && !self.closed() {
            self.header()
                .shared
                .view
                .layout(layout.native(), layout.image);
        }
    }

    #[cfg(windows)]
    pub fn native_permitted(&self) -> bool {
        !self.closed() && self.header().shared.view.permitted()
    }

    #[cfg(windows)]
    pub fn can_composite(&self) -> bool {
        !self.closed() && self.header().shared.view.can_composite()
    }

    #[cfg(windows)]
    pub fn presented_native(&self, visible: bool) -> bool {
        self.section.desktop.is_none()
            && !self.closed()
            && self.header().shared.view.presented(visible)
    }

    #[cfg(windows)]
    pub fn native_visible(&self) -> bool {
        !self.closed() && self.header().shared.view.mode() == velto_plugin_view::Mode::Native
    }

    /// Only the verified worker can choose native presentation, before any
    /// GPU transfer. It starts hidden until the desktop confirms placement.
    #[cfg(not(windows))]
    pub fn request_native(&self) -> bool {
        self.sequence() == 0
            && (self.advance(false, CPU, NATIVE_HIDDEN)
                || self.advance(false, OFFER, NATIVE_HIDDEN))
    }

    /// Revoke the old rectangle before sending a replacement, even when
    /// the old and new placements share the same private mapping.
    #[cfg(not(windows))]
    pub fn permit_native(&self, visible: bool) {
        if visible {
            self.advance(true, NATIVE_HIDDEN, NATIVE_VISIBLE);
        } else {
            self.advance(true, NATIVE_VISIBLE, NATIVE_HIDDEN);
        }
    }

    #[cfg(not(windows))]
    pub fn native_permitted(&self) -> bool {
        !self.closed() && self.header().shared.state.load(Acquire) == NATIVE_VISIBLE
    }

    /// Only the mailbox's capture thread can claim the single producer slot.
    pub fn accept_texture(&self, adapter: u64) -> bool {
        adapter != 0
            && self.texture_slot() == Slot::Offered
            && self.header().shared.adapter.load(Relaxed) == adapter
            && self.advance(false, OFFER, WRITE)
    }

    /// Reopen the same resource on a new capture device. Only the sole
    /// producer can do this after the prior task exits. Never change an
    /// outstanding reader's ownership or resurrect a retired offer.
    #[cfg(windows)]
    pub fn resume_texture(&self, adapter: u64) -> bool {
        self.section.desktop.is_none()
            && adapter != 0
            && self.header().shared.adapter.load(Acquire) == adapter
            && matches!(
                self.texture_slot(),
                Slot::Writable | Slot::Ready | Slot::Reading
            )
    }

    /// Publish only after the D3D11 copy has completed on the GPU.
    pub fn publish_texture(&self) -> bool {
        self.advance(false, WRITE, READY)
    }

    pub fn begin_texture_read(&self) -> bool {
        self.advance(true, READY, READ)
    }

    /// Only the completion of the desktop GPU copy authorizes another write.
    pub fn finish_texture_read(&self) -> bool {
        self.advance(true, READ, WRITE)
    }

    /// A timed-out frame can feed the CPU path only if the desktop has not
    /// started reading it. Never touch a resource still on its GPU queue.
    pub fn reclaim_texture(&self) -> bool {
        self.advance(false, READY, RETIRED)
    }

    pub fn retire_texture(&self) {
        self.header().shared.state.store(RETIRED, Release);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::editor::{CAPACITY, Header, Input, MAGIC};
    use std::mem::offset_of;

    const SIZE: [u32; 2] = [3, 2];

    fn pair() -> (Mailbox, Mailbox) {
        let (nonce, ui) = Mailbox::create(SIZE).unwrap();
        let worker = Mailbox::connect(nonce, SIZE, std::process::id()).unwrap();
        (ui, worker)
    }

    #[cfg(windows)]
    #[test]
    fn preview_demand_is_desktop_only_and_restarting_does_not_steal_a_reader() {
        let (ui, worker) = pair();
        assert!(!worker.preview_requested());
        worker.request_preview(true);
        assert!(!ui.preview_requested());
        ui.request_preview(true);
        assert!(worker.preview_requested());
        assert!(!worker.native_permitted());
        assert!(ui.offer_texture(5));
        assert!(worker.request_native());
        assert!(worker.accept_texture(5));
        assert!(worker.publish_texture());
        assert!(ui.begin_texture_read());
        ui.request_preview(false);
        assert!(!worker.preview_requested());
        ui.request_preview(true);
        assert!(!ui.resume_texture(5));
        assert!(!worker.resume_texture(6));
        assert!(worker.resume_texture(5));
        assert!(!worker.publish_texture());
        assert!(ui.finish_texture_read());
        assert!(worker.resume_texture(5));
        assert!(worker.publish_texture());
        ui.retire_texture();
        assert!(!worker.resume_texture(5));
    }

    #[cfg(windows)]
    #[test]
    fn native_layout_and_gpu_fence_are_independent_and_role_checked() {
        use velto_plugin_view::Layout;
        let (ui, worker) = pair();
        let steady = Layout {
            confirmed: true,
            interactive: true,
            moving: false,
            image: true,
        };
        assert!(ui.offer_texture(17));
        assert!(!ui.request_native());
        ui.present_layout(steady);
        assert!(worker.request_native());
        assert!(ui.native_requested());
        worker.present_layout(steady);
        assert!(!worker.native_permitted());
        assert!(worker.accept_texture(17));
        ui.present_layout(steady);
        assert!(!ui.presented_native(true));
        assert!(worker.presented_native(true));
        assert!(worker.publish_texture());
        assert!(ui.native_visible());
        assert!(ui.begin_texture_read());
        ui.present_layout(Layout {
            moving: true,
            ..steady
        });
        assert!(worker.can_composite());
        assert!(!ui.send(crate::editor::Input {
            kind: crate::editor::Input::DOWN,
            code: 0,
            x: 0,
            y: 0,
            modifiers: 0
        }));
        worker.drain(|_| panic!("read-only previews must never send input"));
        assert!(ui.finish_texture_read());
        assert!(!worker.native_permitted());
        assert!(!worker.presented_native(true));
        assert!(worker.publish_texture());
        ui.present_layout(steady);
        assert!(!ui.native_visible());
        assert!(worker.presented_native(true));
        ui.retire_texture();
        assert!(ui.native_visible());
        drop(ui);
        assert!(!worker.native_permitted() && !worker.can_composite());
        assert!(!worker.presented_native(true));
    }

    #[cfg(not(windows))]
    #[test]
    fn native_window_needs_both_peers_and_never_claims_a_published_texture() {
        for gpu in [false, true] {
            let (ui, worker) = pair();
            if gpu {
                assert!(ui.offer_texture(17));
            }
            assert!(!ui.request_native());
            ui.permit_native(true);
            assert!(worker.request_native());
            worker.permit_native(true);
            assert_eq!(ui.texture_slot(), Slot::Native);
            assert!(!worker.native_permitted());
            assert!(!worker.accept_texture(17));
            assert!(!ui.begin_texture_read());
            ui.permit_native(true);
            assert!(worker.native_permitted());
            assert_eq!(worker.sequence(), 0);
            ui.permit_native(false);
            assert!(!worker.native_permitted());
            ui.permit_native(true);
            drop(ui);
            assert!(!worker.native_permitted());
        }
        let (ui, worker) = pair();
        assert!(ui.offer_texture(17));
        assert!(worker.accept_texture(17));
        assert!(!worker.request_native());
        let (_ui, worker) = pair();
        assert!(worker.publish(&[1; 24], 12));
        assert!(!worker.request_native());
    }

    #[test]
    fn shared_texture_layout_rejects_the_old_pixel_offset_before_claiming() {
        assert_eq!(offset_of!(Header, input), 64);
        assert_eq!(offset_of!(Header, shared), 64 + CAPACITY * 8);
        assert_eq!(size_of::<Control>(), 64);
        assert_eq!(size_of::<Header>(), 128 + CAPACITY * 8);
        let (nonce, ui) = Mailbox::create(SIZE).unwrap();
        let pid = std::process::id();
        ui.header().magic.store(0x5654_5802, Release);
        assert!(Mailbox::connect(nonce, SIZE, pid).is_none());
        assert_eq!(ui.header().worker.load(Relaxed), 0);
        ui.header().magic.store(MAGIC, Release);
        let worker = Mailbox::connect(nonce, SIZE, pid).unwrap();
        for view in [&ui, &worker] {
            let offset = view.pixels() as usize - view.ptr.as_ptr() as usize;
            assert_eq!(offset + 24, 128 + CAPACITY * 8 + 24);
        }
        assert_eq!(ui.section.desktop.as_ref().unwrap().bytes, 24);
        assert!(worker.publish(&[41; 24], 12));
        let mut bytes = vec![];
        assert_eq!(ui.read(0, &mut bytes).unwrap().size, [3, 2]);
        assert_eq!(bytes, [41; 24]);
        assert_eq!(ui.texture_slot(), Slot::Cpu);
    }

    #[test]
    fn shared_texture_requires_both_luid_halves_and_one_reader_per_completed_copy() {
        let (ui, worker) = pair();
        let adapter = adapter_id(17, -2);
        assert!(!worker.offer_texture(adapter));
        assert!(!ui.offer_texture(0));
        assert!(ui.offer_texture(adapter));
        assert!(!ui.offer_texture(1));
        assert!(!ui.accept_texture(adapter));
        assert!(!worker.accept_texture(adapter_id(17, -1)));
        assert!(!worker.accept_texture(adapter_id(18, -2)));
        assert!(worker.accept_texture(adapter));
        assert!(!worker.accept_texture(adapter));
        for _ in 0..64 {
            assert_eq!(worker.texture_slot(), Slot::Writable);
            assert!(!ui.begin_texture_read());
            assert!(!ui.publish_texture());
            assert!(worker.publish_texture());
            assert!(!worker.publish_texture());
            assert!(!worker.begin_texture_read());
            assert!(ui.begin_texture_read());
            assert!(!ui.begin_texture_read());
            assert!(!worker.reclaim_texture());
            assert!(!worker.publish_texture());
            assert!(!worker.finish_texture_read());
            assert!(ui.finish_texture_read());
            assert!(!ui.finish_texture_read());
        }
        assert_eq!(ui.sequence(), 0);
        assert!(worker.publish_texture());
        assert!(ui.begin_texture_read());
        worker.retire_texture();
        assert!(!ui.finish_texture_read());
        assert!(!ui.offer_texture(adapter));
        assert_eq!(worker.texture_slot(), Slot::Cpu);
        assert!(worker.publish(&[1; 24], 12));
        assert_eq!(ui.sequence(), 1);
    }

    #[test]
    fn shared_texture_timeout_reclaims_only_an_unread_frame_and_preserves_cpu_damage() {
        let (ui, worker) = pair();
        assert!(ui.offer_texture(1));
        assert!(worker.accept_texture(1));
        assert!(worker.publish_texture());
        assert!(worker.reclaim_texture());
        assert!(!ui.begin_texture_read());
        assert!(!worker.publish_texture());
        let mut frame = [3; 24];
        assert!(worker.publish(&frame, 12));
        let mut bytes = Vec::new();
        let full = ui.read(0, &mut bytes).unwrap();
        assert_eq!(bytes, frame);
        frame[23] = 9;
        assert!(worker.publish(&frame, 12));
        let patch = ui.read(full.sequence, &mut bytes).unwrap();
        assert_eq!((patch.origin, patch.size), ([2, 1], [1, 1]));
        assert_eq!(bytes, [3, 3, 3, 9]);
    }

    #[test]
    fn shared_texture_disconnect_and_bad_control_cannot_grant_input_or_recycle_a_slot() {
        let (ui, worker) = pair();
        assert_ne!(texture_name([1; 16]), texture_name([2; 16]));
        assert!(ui.offer_texture(1));
        assert!(worker.accept_texture(1));
        ui.cancel();
        assert!(worker.publish_texture());
        assert!(ui.begin_texture_read());
        assert!(ui.finish_texture_read());
        assert!(!ui.send(Input {
            kind: Input::DOWN,
            modifiers: 0,
            code: 0,
            x: 0,
            y: 0,
        }));
        ui.header().shared.state.store(u32::MAX, Release);
        assert_eq!(worker.texture_slot(), Slot::Cpu);
        assert!(!worker.publish_texture());
        drop(ui);
        assert!(worker.closed());
        assert!(!worker.publish_texture());
    }
}
