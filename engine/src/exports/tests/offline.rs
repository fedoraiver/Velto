//! Queue metadata and publication gates only. No native host or audio writer.
use super::*;

fn media_fixture() -> (tempfile::TempDir, Session) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("source.velto");
    fs::write(
        &path,
        r#"velto 1
title "Drain"
tempo 120
meter 4/4
bars 2
media take "absent.wav" frames 48000 48000
track voice "Voice"
    media_clip later 2:1 take 0 1
end
track other "Other"
end
finish"#,
    )
    .unwrap();
    let s = Session::open(path, dir.path().join("settings.json"));
    assert_eq!(s.doc.error, None);
    (dir, s)
}

#[test]
fn tail_drains_without_admitting_media_at_the_exclusive_end() {
    let (_dir, mut s) = media_fixture();
    s.export.render = |_, job, progress, _| {
        assert_eq!((job.frames, job.tail_frames), (144000, 48000));
        progress.begin_publication()?;
        Ok(None)
    };
    let revision = s.doc.revision;
    let batch = |end: f64| {
        serde_json::from_value(json!({
            "revision":revision,"end":end,"tail_frames":48000,
            "outputs":[{"path":"mix.wav"},{"source":"voice","path":"voice.wav"}]
        }))
        .unwrap()
    };
    let error = s.queue_exports(batch(4. + 1. / 24000.)).unwrap_err();
    assert!(error.1.contains("prepare_media"));
    assert!(s.export.media.is_empty() && s.state.exports.is_empty());
    s.queue_exports(batch(4.)).unwrap();
    wait_for(&mut s, |jobs| jobs.iter().all(|j| j.state.finished()));
    assert!(s.state.exports.iter().all(|j| j.state == Completed));
    assert!(s.export.media.is_empty() && s.audio.is_none());
}

#[test]
fn identical_routes_share_only_within_a_batch_and_retry_keeps_its_load() {
    let (_dir, mut s) = media_fixture();
    s.export.render = |_, _, progress, _| {
        progress.begin_publication()?;
        Ok(None)
    };
    let take = s.project().unwrap().media[0].clone();
    s.media.install_metadata(take.clone());
    let revision = s.doc.revision;
    let batch = |outputs: Value| {
        serde_json::from_value(json!({"revision":revision,"outputs":outputs})).unwrap()
    };
    s.queue_exports(batch(json!([
        {"source":"voice","path":"a.wav"},
        {"source":"voice","path":"b.wav","through_master":false},
        {"source":"voice","path":"c.wav","through_master":true},
        {"source":"other","path":"d.wav"}
    ])))
    .unwrap();
    // The first worker cannot retire until the session polls it.
    let snapshot = s.export.media[&1].clone();
    assert!(Arc::ptr_eq(&snapshot, &s.export.media[&2]));
    for id in [3, 4] {
        assert!(!Arc::ptr_eq(&snapshot, &s.export.media[&id]));
    }
    s.cancel_export(2).unwrap();
    s.media.unload("take");
    let next = || batch(json!([{"source":"voice","path":"e.wav"}]));
    let error = s.queue_exports(next()).unwrap_err();
    assert!(error.1.contains("prepare_media"));
    s.media.install_metadata(take);
    s.queue_exports(next()).unwrap();
    assert!(!Arc::ptr_eq(&snapshot, &s.export.media[&5]));
    s.media.unload("take");
    s.retry_export(2, None, None).unwrap();
    assert!(Arc::ptr_eq(&snapshot, &s.export.media[&2]));
    wait_for(&mut s, |jobs| jobs.iter().all(|j| j.state.finished()));
    assert!(s.state.exports.iter().all(|j| j.state == Completed));
    assert_eq!(Arc::strong_count(&snapshot), 1);
}

#[test]
fn final_worker_failure_blocks_publication_and_waits_for_explicit_retry() {
    let (dir, mut s) = fixture();
    s.export.render = |_, job, progress, _| {
        let path = Path::new(&job.path);
        let temp = tempfile::NamedTempFile::new_in(path.parent().unwrap()).unwrap();
        wav::publish(job, progress, Some(temp), vec![], None, || {
            assert!(!path.exists());
            Err("fx: Plugin processing failed".into())
        })
    };
    submit(&mut s, json!([{"path":"out.wav"}])).unwrap();
    wait_for(&mut s, |jobs| jobs[0].state.finished());
    s.poll_exports();
    let job = &s.state.exports[0];
    assert_eq!((job.state, job.attempt), (Failed, 1));
    assert_eq!(job.error.as_deref(), Some("fx: Plugin processing failed"));
    assert!(s.export.active.is_none() && !dir.path().join("out.wav").exists());
    assert!(s.export.media.contains_key(&job.id));
    let id = job.id;
    s.export.render = fake;
    s.retry_export(id, None, None).unwrap();
    wait_for(&mut s, |jobs| jobs[0].state.finished());
    let job = &s.state.exports[0];
    assert_eq!((job.state, job.attempt), (Completed, 2));
    assert!(job.error.is_none() && s.export.media.is_empty());
}

#[test]
fn cancellation_or_a_new_destination_during_verification_prevents_publication() {
    let (dir, mut s) = fixture();
    submit(&mut s, json!([{"path":"out.wav"}])).unwrap();
    wait_for(&mut s, |jobs| jobs[0].state.finished());
    let job = &s.state.exports[0];
    let path = Path::new(&job.path);
    for cancel in [true, false] {
        let progress = Progress::default();
        let temp = tempfile::NamedTempFile::new_in(dir.path()).unwrap();
        let scratch = temp.path().to_owned();
        let result = wav::publish(job, &progress, Some(temp), vec![], None, || {
            assert!(!path.exists());
            if cancel {
                assert!(progress.cancel());
            } else {
                fs::write(path, b"external marker").unwrap();
            }
            Ok(())
        });
        assert!(result.is_err() && !scratch.exists());
        if cancel {
            assert!(!path.exists());
        } else {
            assert_eq!(fs::read(path).unwrap(), b"external marker");
        }
    }
}
