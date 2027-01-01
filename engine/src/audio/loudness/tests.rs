//! Numeric fixtures and an in-memory encoder sink. No project or device.
use super::*;
use cpal::FromSample;
use meter::{Meter, integrated_lufs};
use std::{f64::consts::TAU, sync::atomic::Ordering};

const RATE: u32 = 48000;
const TARGET: ExportLoudness = ExportLoudness {
    target_lufs: Some(-23.),
    true_peak_dbtp: None,
};
const CEILING: ExportLoudness = ExportLoudness {
    target_lufs: None,
    true_peak_dbtp: Some(-6.),
};

#[test]
fn loudness_final_count_requires_successful_flush_and_no_cancellation() {
    for total in [1, 128, 129, 1 << 30] {
        let progress = Progress::default();
        progress.record_encoded(total - 1, total);
        progress.record_encoded(total, total);
        assert_eq!(progress.written.load(Ordering::Relaxed), total - 1);
        let error = io::Error::other("Final flush failed");
        let result = progress.finish_encoding(total, Err(error));
        assert_eq!(result.unwrap_err().to_string(), "Final flush failed");
        assert_eq!(progress.written.load(Ordering::Relaxed), total - 1);
        assert!(progress.cancel());
        assert_eq!(
            progress.finish_encoding(total, Ok(())).unwrap_err().kind(),
            io::ErrorKind::Interrupted
        );
        assert_eq!(progress.written.load(Ordering::Relaxed), total - 1);
        assert!(progress.begin_publication().is_err());

        let success = Progress::default();
        success.record_encoded(total, total);
        assert_eq!(success.written.load(Ordering::Relaxed), 0);
        success.finish_encoding(total, Ok(())).unwrap();
        assert_eq!(success.written.load(Ordering::Relaxed), total);
        assert!(success.cancel());
    }
}

fn measure(rate: u32, input: &[Stereo]) -> (Vec<f64>, f64) {
    let mut meter = Meter::new(rate);
    let blocks = input
        .iter()
        .filter_map(|&frame| meter.push(frame))
        .collect();
    (blocks, meter.finish())
}

fn process(settings: ExportLoudness, bits: u8, input: &[Stereo]) -> Vec<Stereo> {
    let total = input.len() as u64;
    let progress = Progress::default();
    let mut output = Vec::new();
    let mut pcm = Pcm::new(Some(settings), RATE, bits, total, &progress, |block| {
        output.extend_from_slice(block);
        Ok(())
    })
    .unwrap();
    for part in input.chunks(73) {
        pcm.write_block(part).unwrap();
    }
    assert_eq!(progress.written.load(Ordering::Relaxed), 0);
    pcm.finish().unwrap();
    assert!(progress.written.load(Ordering::Relaxed) < total);
    progress.finish_encoding(total, Ok(())).unwrap();
    assert_eq!(progress.written.load(Ordering::Relaxed), total);
    assert_eq!(output.len(), input.len());
    // Publication still belongs to the caller, even after the last frame.
    assert!(progress.cancel());
    assert!(progress.begin_publication().is_err());
    output
}

#[test]
fn loudness_reference_997_hz_stereo_power_and_complete_windows_at_every_rate() {
    for rate in EXPORT_SAMPLE_RATES {
        // BS.1770 Annex 1 reference, 1 frame short of the third window.
        let mono: Vec<_> = (0..rate * 6 / 10 - 1)
            .map(|i| {
                let x = (TAU * 997. * f64::from(i) / f64::from(rate)).sin() as f32;
                [x, 0.]
            })
            .collect();
        let (blocks, _) = measure(rate, &mono);
        assert_eq!(blocks.len(), 2);
        let level = integrated_lufs(&blocks).unwrap();
        assert!((level + 3.01).abs() < 0.1, "{rate} Hz measured {level}");
        let stereo: Vec<_> = mono.iter().map(|&[x, _]| [x, -x]).collect();
        let (both, _) = measure(rate, &stereo);
        let increase = integrated_lufs(&both).unwrap() - level;
        assert!((increase - 10. * 2f64.log10()).abs() < 1e-8);
    }
}

#[test]
fn loudness_absolute_then_relative_gates_average_power_and_exclude_silence() {
    let power = |lufs: f64| 10f64.powf((lufs + 0.691) / 10.);
    assert_eq!(integrated_lufs(&[]), None);
    assert_eq!(integrated_lufs(&[0., power(-71.), power(-70.)]), None);
    let barely_audible = integrated_lufs(&[power(-69.), power(-72.)]).unwrap();
    assert!((barely_audible + 69.).abs() < 1e-8);
    let blocks = [power(-20.), power(-23.), power(-40.), 0.];
    let expected = 10. * ((blocks[0] + blocks[1]) / 2.).log10() - 0.691;
    assert!((integrated_lufs(&blocks).unwrap() - expected).abs() < 1e-8);
}

#[test]
fn loudness_replay_preserves_balance_and_matches_the_target_before_quantization() {
    let input: Vec<_> = (0..RATE / 2)
        .map(|i| {
            let x = (TAU * 997. * f64::from(i) / f64::from(RATE)).sin() as f32 * 0.003;
            [x, -0.5 * x]
        })
        .collect();
    let output = process(TARGET, 16, &input);
    let (blocks, peak) = measure(RATE, &output);
    assert!((integrated_lufs(&blocks).unwrap() + 23.).abs() < 0.001);
    assert!(peak < 1.);
    assert!(output.iter().all(|&[l, r]| r == -0.5 * l));
    assert!(output[1][0] > input[1][0]);
}

#[test]
fn loudness_true_peak_includes_last_intersample_peak_and_can_override_the_target() {
    let mut meter = Meter::new(RATE);
    for _ in 0..2 {
        assert_eq!(meter.push([0., -0.75]), None);
    }
    assert_eq!(meter.true_peak_linear(), 0.75);
    assert!(meter.finish() > 0.9);
    let pair = [[0., -0.75]; 2];
    let limited = process(CEILING, 32, &pair);
    let (_, peak) = measure(RATE, &limited);
    let limit = 10f64.powf(-6. / 20.);
    assert!(peak <= limit && peak > limit - 0.00001);

    // A transient at the end of an incomplete gating block still limits
    // the entire programme. Preserve the tail and use the same linked gain.
    let mut input = vec![[0.; 2]; RATE as usize * 4 / 10];
    input[0] = [0.25, -0.125];
    input.extend(pair);
    let both = ExportLoudness {
        target_lufs: Some(-12.),
        ..CEILING
    };
    let output = process(both, 16, &input);
    let (blocks, peak) = measure(RATE, &output);
    assert!(peak <= limit && peak > limit - 0.001);
    let quantized: Vec<_> = output
        .iter()
        .map(|frame| frame.map(|x| f32::from_sample_(i16::from_sample_(x))))
        .collect();
    assert!(measure(RATE, &quantized).1 <= limit);
    assert!(integrated_lufs(&blocks).unwrap() < -12.);
    assert!(output[0][0] < 0.25);
    assert_eq!(output[0][1], -0.5 * output[0][0]);
}

#[test]
fn loudness_never_boosts_short_gated_silent_or_peak_only_files() {
    for frame in [[0.; 2], [1e-8, -1e-8]] {
        let input = vec![frame; RATE as usize * 4 / 10];
        assert_eq!(process(TARGET, 32, &input), input);
    }
    let short = [[0.01, 0.02], [-0.08, 0.07]];
    assert_eq!(process(TARGET, 32, &short), short);
    assert_eq!(process(CEILING, 32, &short), short);
    let peak = measure(RATE, &process(TARGET, 32, &[[1., 0.]; 2])).1;
    assert!(peak <= 1. && peak > 0.99999);
}

#[test]
fn loudness_bypass_forwards_original_pcm_bytes_and_blocks_immediately() {
    let input = [[-0., 0.], [1., -1.], [0.125, f32::from_bits(1)]];
    let progress = Progress::default();
    let mut bytes = Vec::new();
    let mut sizes = Vec::new();
    let mut pcm = Pcm::new(None, RATE, 32, 3, &progress, |block| {
        bytes.extend(block.iter().flatten().flat_map(|x| x.to_le_bytes()));
        sizes.push(block.len());
        Ok(())
    })
    .unwrap();
    pcm.write_block(&input[..2]).unwrap();
    assert_eq!(progress.written.load(Ordering::Relaxed), 2);
    pcm.write_block(&input[2..]).unwrap();
    pcm.finish().unwrap();
    assert_eq!(progress.written.load(Ordering::Relaxed), 2);
    assert!(
        progress
            .finish_encoding(3, Err(io::Error::other("Flush failed")))
            .is_err()
    );
    assert_eq!(progress.written.load(Ordering::Relaxed), 2);
    let original: Vec<_> = input
        .into_iter()
        .flatten()
        .flat_map(f32::to_le_bytes)
        .collect();
    assert_eq!(bytes, original);
    assert_eq!(sizes, [2, 1]);
}

#[test]
fn loudness_cancellation_between_passes_and_during_replay_blocks_publication() {
    for before_replay in [true, false] {
        let progress = Progress::default();
        let input = [[0.; 2]; BLOCK + 1];
        let total = input.len() as u64;
        let mut pcm = Pcm::new(Some(TARGET), RATE, 32, total, &progress, |_| {
            assert!(progress.cancel());
            Ok(())
        })
        .unwrap();
        pcm.write_block(&input).unwrap();
        if before_replay {
            assert!(progress.cancel());
        }
        assert_eq!(pcm.finish().unwrap_err().kind(), io::ErrorKind::Interrupted);
        let expected = if before_replay { 0 } else { BLOCK as u64 };
        assert_eq!(progress.written.load(Ordering::Relaxed), expected);
        assert!(progress.begin_publication().is_err());
    }
}

#[test]
fn loudness_rejects_bad_input_incomplete_capture_and_encoder_failure() {
    let progress = Progress::default();
    let start = || {
        Pcm::new(Some(TARGET), RATE, 32, 1, &progress, |_| {
            Err(io::Error::other("Encoder failure"))
        })
        .unwrap()
    };
    assert!(start().finish().is_err());
    assert!(start().write_block(&[[0.; 2]; 2]).is_err());
    for bad in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
        let error = start().write_block(&[[0., bad]]).unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::InvalidData);
    }
    let mut pcm = start();
    pcm.write_block(&[[0.; 2]]).unwrap();
    assert_eq!(pcm.finish().unwrap_err().to_string(), "Encoder failure");
    assert_eq!(progress.written.load(Ordering::Relaxed), 0);
    assert!(!progress.cancelled());
}
