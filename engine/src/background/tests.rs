//! In-memory worker lifetimes only. No files, plug-ins, devices or rendering.
use super::{Scheduler, Ticket, Work, Work::*};
use std::{
    panic::catch_unwind,
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    thread,
    time::Duration,
};

fn start(scheduler: &Scheduler, work: Work) -> Ticket {
    scheduler.try_start(work, &mut None).unwrap()
}

#[test]
fn pressure_coalesces_each_class_and_keeps_sessions_independent() {
    let session = Scheduler::default();
    let other = Scheduler::default();
    let _export = start(&session, Export);
    let _backup = start(&session, Backup);
    let mut pending = None;
    for _ in 0..4096 {
        assert!(session.try_start(Discovery, &mut pending).is_none());
        for duplicate in [Export, Backup, Discovery] {
            assert!(session.try_start(duplicate, &mut None).is_none());
        }
    }
    assert_eq!(&*session.order(), &[Export, Backup, Discovery]);
    let _other_export = start(&other, Export);
    let _other_scan = other.wait_for_discovery(|| false).unwrap();
    assert_eq!(&*other.order(), &[Export, Discovery]);
}

#[test]
fn a_replenished_queue_cannot_pass_an_older_class_between_control_polls() {
    let scheduler = Scheduler::default();
    for [first, long, waiting] in [
        [Export, Discovery, Backup],
        [Backup, Export, Discovery],
        [Discovery, Backup, Export],
    ] {
        let busy = start(&scheduler, first);
        let _long = start(&scheduler, long);
        let mut older = None;
        assert!(scheduler.try_start(waiting, &mut older).is_none());
        drop(busy);
        let mut newer = None;
        assert!(scheduler.try_start(first, &mut newer).is_none());
        let turn = scheduler.try_start(waiting, &mut older).unwrap();
        assert!(older.is_none());
        assert!(!newer.as_ref().unwrap().ready());
        drop(turn);
        let _next = scheduler.try_start(first, &mut newer).unwrap();
        assert_eq!(&*scheduler.order(), &[long, first]);
    }
}

#[test]
fn cancelling_a_reserved_turn_wakes_the_next_class_without_finishing_other_work() {
    let scheduler = Scheduler::default();
    let _long = start(&scheduler, Discovery);
    let backup = start(&scheduler, Backup);
    let mut export = None;
    assert!(scheduler.try_start(Export, &mut export).is_none());
    drop(backup);
    let mut next_backup = None;
    assert!(scheduler.try_start(Backup, &mut next_backup).is_none());
    drop(export);
    let _turn = scheduler.try_start(Backup, &mut next_backup).unwrap();
    assert_eq!(&*scheduler.order(), &[Discovery, Backup]);
}

#[test]
fn discovery_can_cancel_while_both_slots_remain_occupied() {
    let scheduler = Scheduler::default();
    let _backup = start(&scheduler, Backup);
    let export = start(&scheduler, Export);
    let cancelled = AtomicBool::new(false);
    let (checked, waiting) = mpsc::sync_channel(1);
    let (finished, result) = mpsc::sync_channel(1);
    let timeout = Duration::from_secs(5);
    thread::scope(|scope| {
        scope.spawn(|| {
            let permit = scheduler.wait_for_discovery(|| {
                let stop = cancelled.load(Ordering::Acquire);
                let _ = checked.try_send(());
                stop
            });
            finished.send(permit.is_none()).unwrap();
        });
        let started = waiting.recv_timeout(timeout);
        cancelled.store(true, Ordering::Release);
        scheduler.discovery_cancelled();
        let withdrawn = result.recv_timeout(timeout);
        // Release a slot even on failure so a missed notification cannot hang
        // the scoped join.
        drop(export);
        started.unwrap();
        assert_eq!(withdrawn, Ok(true));
    });
    assert_eq!(&*scheduler.order(), &[Backup]);
}

#[test]
fn refused_spawn_worker_error_and_unwind_all_release_capacity() {
    let scheduler = Scheduler::default();
    let _long = start(&scheduler, Discovery);
    let refused = start(&scheduler, Export).guard(|| panic!("A refused worker cannot run"));
    let mut backup = None;
    assert!(scheduler.try_start(Backup, &mut backup).is_none());
    drop(refused);
    let turn = scheduler.try_start(Backup, &mut backup).unwrap();
    let failed = turn.guard(|| {
        assert!(scheduler.try_start(Export, &mut None).is_none());
        Err::<(), _>("Simulated write error")
    });
    assert_eq!(failed(), Err("Simulated write error"));
    let crashed = start(&scheduler, Export).guard(|| panic!("Simulated worker panic"));
    assert!(catch_unwind(crashed).is_err());
    let _retry = start(&scheduler, Export);
    assert_eq!(&*scheduler.order(), &[Discovery, Export]);
}
