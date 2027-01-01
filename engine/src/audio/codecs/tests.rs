use super::*;
use crate::audio::wav::{self, Progress};
use crate::model::ExportJob;
use ExportFormat::*;
use serde_json::json;
use std::{fs, io::Cursor};
use tempfile::NamedTempFile;

const FRAMES: usize = 4097;

// A pair of short, separated pulses in memory. No project or device is needed.
fn input() -> Vec<[f32; 2]> {
    let mut samples = vec![[0.; 2]; FRAMES];
    samples[512..640].fill([0.25, 0.]);
    samples[3072..3200].fill([0., -0.25]);
    samples
}

fn encode(format: ExportFormat, bits: u8, rate: u32, pcm: &[[f32; 2]]) -> Vec<u8> {
    let mut bytes = Vec::new();
    let output = Cursor::new(&mut bytes);
    let mut encoder = Encoder::new(output, format, bits, rate, pcm.len() as u64).unwrap();
    for chunk in pcm.chunks(113) {
        encoder.write_block(chunk).unwrap();
    }
    encoder.finish().unwrap();
    bytes
}

#[test]
fn flac_round_trips_signed_pcm_and_a_one_sample_final_block() {
    let mut pcm = vec![[0., 0.]; FRAMES];
    pcm[0] = [-0.75, 0.5];
    pcm[FRAMES - 1] = [0.25, -0.125];
    for (bits, rate) in [(16, 44100), (24, 96000)] {
        let data = encode(Flac, bits, rate, &pcm);
        use flacenc::component::{Decode, parser};
        let (remaining, stream) = parser::stream::<()>(&data).unwrap();
        assert!(remaining.is_empty());
        let info = stream.stream_info();
        assert_eq!(info.sample_rate(), rate as usize);
        assert_eq!(info.channels(), 2);
        assert_eq!(info.bits_per_sample(), usize::from(bits));
        assert_eq!(info.total_samples(), FRAMES);
        assert_ne!(info.md5_digest(), &[0; 16]);
        let decoded: Vec<_> = (0..stream.frame_count())
            .flat_map(|i| stream.frame(i).unwrap().decode())
            .collect();
        let scale = (1 << (bits - 1)) as f32;
        let expected: Vec<_> = pcm.iter().flatten().map(|s| (s * scale) as i32).collect();
        assert_eq!(decoded, expected);
    }
}

#[test]
fn mp3_drains_packets_and_rewrites_gapless_info() {
    for rate in [44100, 48000] {
        let bytes = encode(Mp3, 16, rate, &input());
        assert_eq!(&bytes[36..40], b"Info");
        let count = u32::from_be_bytes(bytes[44..48].try_into().unwrap());
        assert_eq!(bytes[48..52], (bytes.len() as u32).to_be_bytes());
        let delay = (usize::from(bytes[177]) << 4) | usize::from(bytes[178] >> 4);
        let padding = (usize::from(bytes[178] & 15) << 8) | usize::from(bytes[179]);
        assert_eq!(count as usize * 1152, FRAMES + delay + padding);

        let mut decoder = rusty_mp3::Mp3Decoder::new();
        decoder.push(&bytes);
        decoder.flush();
        let mut decoded = 0;
        let mut signal = false;
        loop {
            match decoder.next_frame() {
                Ok(frame) => {
                    assert_eq!((frame.sample_rate, frame.channels), (rate, 2));
                    decoded += frame.samples.len() / 2;
                    signal |= frame.samples.iter().any(|s| s.abs() > 0.01);
                }
                Err(rusty_mp3::Error::Eof) => break,
                Err(error) => panic!("{error}"),
            }
        }
        assert!(decoded >= FRAMES);
        assert!(signal);
        assert_eq!(decoder.health().concealed_frames, 0);
    }
}

#[test]
fn vorbis_decodes_to_the_declared_stereo_length() {
    for rate in [48000, 96000] {
        let data = encode(OggVorbis, 16, rate, &input());
        let mut decoder = vorbis_rs::VorbisDecoder::new(Cursor::new(data)).unwrap();
        assert_eq!(decoder.sampling_frequency().get(), rate);
        assert_eq!(decoder.channels().get(), 2);
        let mut frames = 0;
        let mut signal = [false; 2];
        while let Some(block) = decoder.decode_audio_block().unwrap() {
            assert_eq!(block.samples()[0].len(), block.samples()[1].len());
            frames += block.samples()[0].len();
            for (seen, channel) in signal.iter_mut().zip(block.samples()) {
                *seen |= channel.iter().any(|s| s.abs() > 0.01);
            }
        }
        assert_eq!(frames, FRAMES);
        assert_eq!(signal, [true; 2]);
    }
}

#[test]
fn aac_lc_decodes_every_adts_packet_including_priming_and_tail() {
    for rate in [44100, 48000, 96000] {
        let data = encode(Aac, 16, rate, &input());
        let packets = veloce_aac::split_adts(&data).unwrap();
        assert_eq!(packets.len(), FRAMES.div_ceil(1024) + 1);
        let mut decoder = veloce_aac::Decoder::from_adts(&packets[0].0).unwrap();
        let mut bytes = 0;
        let mut signal = [false; 2];
        for (header, payload) in packets {
            assert_eq!(veloce_aac::SAMPLE_RATES[usize::from(header.sf_index)], rate);
            let channels = decoder.decode(payload).unwrap();
            assert_eq!(channels.len(), 2);
            assert!(channels.iter().all(|ch| ch.len() == 1024));
            for (seen, channel) in signal.iter_mut().zip(channels) {
                *seen |= channel.iter().any(|s| s.abs() > 0.01);
            }
            bytes += header.frame_length;
        }
        assert_eq!(signal, [true; 2]);
        assert_eq!(bytes, data.len());
    }
}

#[test]
fn codec_admission_checks_rates_depths_extensions_and_frame_bounds() {
    for format in [Mp3, Flac, OggVorbis, Aac] {
        assert!(validate(format, 16, 48000, 1).unwrap().is_none());
        assert!(FileSpec::new(format, 16, 1).is_err());
        assert!(validate(format, 16, 48000, 0).is_err());
        assert!(validate(format, 16, 48000, u64::MAX).is_err());
        assert!(validate(format, 32, 48000, 1).is_err());
        assert!(validate(format, 16, 8000, 1).is_err());
        let name = format!("mix.{}", format.extensions()[0].to_uppercase());
        assert!(format.matches_path(std::path::Path::new(&name)));
        assert!(!format.matches_path(std::path::Path::new("mix.wav")));
    }
    assert!(validate(Mp3, 16, 96000, 10).is_err());
    assert!(validate(Flac, 24, 48000, 1 << 36).is_err());
    for format in [Mp3, OggVorbis, Aac] {
        assert!(validate(format, 24, 48000, 10).is_err());
    }
    assert!(validate(Flac, 24, 96000, (1 << 36) - 1).is_ok());
    for format in [OggVorbis, Aac] {
        assert!(validate(format, 16, 96000, 1).is_ok());
    }
}

#[test]
fn codecs_reject_incomplete_or_nonfinite_input() {
    for format in [Mp3, Flac, OggVorbis, Aac] {
        let mut encoder = Encoder::new(Cursor::new(Vec::new()), format, 16, 48000, 2).unwrap();
        assert!(encoder.write_block(&[[0.; 2]; 3]).is_err());
        assert!(encoder.write_block(&[[f32::NAN, 0.]]).is_err());
        encoder.write_block(&[[0.; 2]]).unwrap();
        assert!(encoder.finish().is_err());
    }
    assert!(Encoder::new(Cursor::new(vec![1u8]), Flac, 24, 48000, 1).is_err());
}

#[test]
fn codecs_propagate_final_write_errors() {
    // A zero-capacity fixed slice is seekable but rejects all non-empty writes.
    for format in [Mp3, Flac, OggVorbis, Aac] {
        let mut storage = [0u8; 0];
        let mut encoder =
            Encoder::new(Cursor::new(&mut storage[..]), format, 16, 48000, 1).unwrap();
        encoder.write_block(&[[0.; 2]]).unwrap();
        assert!(encoder.finish().is_err());
    }
}

#[test]
fn encoded_files_are_not_published_after_cancellation_or_a_destination_race() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("mix & take 1.flac");
    let job: ExportJob = serde_json::from_value(json!({
        "id":1, "attempt":1, "state":"running", "priority":0, "project":"test.veltopack",
        "revision":1, "source":null, "through_master":true, "master_gain":0.,
        "start":0., "end":1., "sample_rate":48000, "format":"flac", "bit_depth":16,
        "first_frame":0, "tail_frames":0, "frames":1, "written":1, "path":path
    }))
    .unwrap();
    for cancel in [true, false] {
        let mut temp = NamedTempFile::new_in(dir.path()).unwrap();
        let staged = temp.path().to_owned();
        let mut encoder = Encoder::new(&mut temp, Flac, 16, 48000, 1).unwrap();
        encoder.write_block(&[[0.; 2]]).unwrap();
        encoder.finish().unwrap();
        assert!(!path.exists());
        let progress = Progress::default();
        let result = wav::publish(&job, &progress, Some(temp), Vec::new(), None, || {
            if cancel {
                assert!(progress.cancel());
            } else {
                fs::write(&path, b"keep this file").unwrap();
            }
            Ok(())
        });
        assert!(result.is_err());
        assert!(!staged.exists());
        if cancel {
            assert!(!path.exists());
        } else {
            assert_eq!(fs::read(&path).unwrap(), b"keep this file");
        }
    }
}
