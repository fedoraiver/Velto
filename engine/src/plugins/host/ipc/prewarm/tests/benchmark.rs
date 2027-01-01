//! Run explicitly on a quiet Windows host. Report raw observations, with no
//! pass/fail thresholds for scheduler noise or machine-specific resource use.
use super::*;
use windows_sys::Win32::{
    Foundation::FILETIME,
    System::{
        ProcessStatus::{K32GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS_EX},
        Threading::{GetProcessHandleCount, GetProcessTimes},
    },
};

struct Usage {
    cpu: Duration,
    handles: u32,
    working_set: usize,
    private_commit: usize,
}

fn usage(process: &OwnedHandle) -> Usage {
    let process = process.as_raw_handle();
    let mut start = FILETIME::default();
    let mut exit = FILETIME::default();
    let mut kernel = FILETIME::default();
    let mut user = FILETIME::default();
    let mut handles = 0;
    let mut memory = PROCESS_MEMORY_COUNTERS_EX::default();
    memory.cb = std::mem::size_of_val(&memory) as u32;
    // SAFETY: this owned handle refers to our empty fixture. The extended
    // counter buffer has the documented base prefix and its full byte size.
    unsafe {
        assert_ne!(
            GetProcessTimes(process, &mut start, &mut exit, &mut kernel, &mut user),
            0
        );
        assert_ne!(GetProcessHandleCount(process, &mut handles), 0);
        assert_ne!(
            K32GetProcessMemoryInfo(process, (&raw mut memory).cast(), memory.cb),
            0
        );
    }
    let ticks = |t: FILETIME| (u64::from(t.dwHighDateTime) << 32) | u64::from(t.dwLowDateTime);
    Usage {
        cpu: Duration::from_nanos(100 * (ticks(kernel) + ticks(user))),
        handles,
        working_set: memory.WorkingSetSize,
        private_commit: memory.PrivateUsage,
    }
}

fn at_first_frame(child: &mut Child) -> bool {
    let mut data = [0u8; 1024];
    let mut read = 0;
    // SAFETY: this bounded peek preserves the test banner for transfer().
    let ok = unsafe {
        PeekNamedPipe(
            child.stdout.as_ref().unwrap().as_raw_handle(),
            data.as_mut_ptr().cast(),
            data.len() as u32,
            &mut read,
            null_mut(),
            null_mut(),
        )
    };
    assert_ne!(ok, 0);
    data[..read as usize].ends_with(b"VTH1")
}

fn measure_idle() -> (Pending, u32) {
    static GATE: AtomicBool = AtomicBool::new(false);
    let start = Instant::now();
    let pending = Pending::start(&GATE, LIFETIME, spawn).unwrap();
    let (process, pid) = published(&pending, |child| (handle(child), child.id()));
    let created = start.elapsed();
    while !published(&pending, at_first_frame) {
        assert!(start.elapsed() < LIMIT);
        thread::sleep(Duration::from_millis(1));
    }
    let idle = Instant::now();
    let before = usage(&process);
    thread::sleep(Duration::from_millis(250));
    let after = usage(&process);
    eprintln!(
        "empty fixture creation={created:?} first_frame_wait={:?} idle={:?} idle_cpu={:?} handles={}..{} working_set_bytes={}..{} private_commit_bytes={}..{}",
        idle - start,
        idle.elapsed(),
        after.cpu - before.cpu,
        before.handles,
        after.handles,
        before.working_set,
        after.working_set,
        before.private_commit,
        after.private_commit,
    );
    (pending, pid)
}

#[test]
#[ignore = "silent empty worker resource and checkout measurements"]
fn prewarm_wait_and_idle_resources() {
    let (project, manager) = fixture();
    let chain = Hosts::default()
        .requested_chain(&project, &Index::new(), &manager, "one", true, None)
        .unwrap();
    let dir = tempfile::tempdir().unwrap();
    for mode in ["cold", "immediate", "ready", "ready", "immediate", "cold"] {
        let store = Store::beside(&dir.path().join("silent.velto"));
        let mut checks = Vec::with_capacity(3);
        let request = Instant::now();
        let (pending, pid) = match mode {
            "ready" => {
                let (pending, pid) = measure_idle();
                (Some(pending), Some(pid))
            }
            "immediate" => (Some(Pending::begin(17).unwrap()), None),
            _ => (None, None),
        };
        let start = Instant::now();
        let mut worker = Worker::launch_live(
            17,
            48000,
            &chain.devices,
            store,
            vec![],
            pending,
            || {
                checks.push(Instant::now());
                Ok(())
            },
            crate::plugins::trust::Permit::once(),
        )
        .unwrap();
        let sent = Instant::now();
        assert!(worker.wait().unwrap());
        let ready = Instant::now();
        if let Some(pid) = pid {
            assert_eq!(pid, worker.child.id());
        }
        let fallback = (checks.len() == 4).then(|| checks[2] - checks[1]);
        eprintln!(
            "silent mode={mode} preparation={:?} acquire_wait={:?} cold_fallback={fallback:?} dispatch={:?} first_reply={:?}",
            start - request,
            checks[1] - checks[0],
            sent - start,
            ready - start
        );
        if mode == "immediate" {
            released(&OCCUPIED);
        }
    }
}
