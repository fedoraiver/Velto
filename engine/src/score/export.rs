//! Write one MusicXML part per active MIDI track and keep the same voice across ties.
use super::{Checked, MAX_XML, Project, escape, parts};
use crate::model::{
    score::{Bar, Clef, Fragment, spelling},
    time_map::Grouping,
};
use std::fmt::Write;

fn duration(xml: &mut String, ticks: i64, divisions: i64) {
    for (denom, name) in [
        (1, "whole"),
        (2, "half"),
        (4, "quarter"),
        (8, "eighth"),
        (16, "16th"),
        (32, "32nd"),
        (64, "64th"),
        (128, "128th"),
    ] {
        if ticks * denom == divisions * 4 {
            write!(xml, "<type>{name}</type>").unwrap();
            break;
        }
        if ticks * denom == divisions * 6 {
            write!(xml, "<type>{name}</type><dot/>").unwrap();
            break;
        }
    }
}

fn note(xml: &mut String, f: Fragment<'_>, ticks: i64, divisions: i64, voice: usize, shift: u8) {
    let (step, sharp, octave) = spelling(f.note.midi + shift);
    let dynamics = f64::from(f.note.velocity) / 0.9;
    write!(
        xml,
        "<note dynamics=\"{dynamics:.6}\"><pitch><step>{step}</step>"
    )
    .unwrap();
    if sharp {
        xml.push_str("<alter>1</alter>");
    }
    write!(
        xml,
        "<octave>{octave}</octave></pitch><duration>{ticks}</duration>"
    )
    .unwrap();
    let ties = |xml: &mut String, tag: &str| {
        if f.incoming {
            write!(xml, "<{tag} type=\"stop\"/>").unwrap();
        }
        if f.outgoing {
            write!(xml, "<{tag} type=\"start\"/>").unwrap();
        }
    };
    ties(xml, "tie");
    write!(xml, "<voice>{voice}</voice>").unwrap();
    duration(xml, ticks, divisions);
    if f.incoming || f.outgoing {
        xml.push_str("<notations>");
        ties(xml, "tied");
        xml.push_str("</notations>");
    }
    xml.push_str("</note>\n");
}

pub(super) fn encode(project: &Project) -> Checked<String> {
    let mut parts = parts(project, None)?;
    let mut xml = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<score-partwise version=\"4.0\"><work><work-title>{}</work-title></work><part-list>\n",
        escape(&project.title)
    );
    for (i, p) in parts.iter().enumerate() {
        writeln!(
            xml,
            "<score-part id=\"P{i}\"><part-name>{}</part-name></score-part>",
            escape(&p.track.name)
        )
        .unwrap();
    }
    xml.push_str("</part-list>\n");
    for (i, p) in parts.iter_mut().enumerate() {
        // MusicXML octave numbers are 0..9. Spell sub-C0 notes at a written
        // transposition and declare its inverse so concert pitches are unchanged.
        let (lo, hi) = p
            .bars
            .iter()
            .flatten()
            .map(|(_, f)| f.note.midi)
            .fold((127u8, 0u8), |(lo, hi), m| (lo.min(m), hi.max(m)));
        let shift = 12u8.saturating_sub(lo);
        if hi + shift > 131 {
            return Err(
                "Split a part spanning more than ten written octaves before MusicXML export."
                    .into(),
            );
        }
        let (sign, line) = match p.clef {
            Clef::Treble => ("G", 2),
            Clef::Bass => ("F", 4),
        };
        writeln!(xml, "<part id=\"P{i}\">").unwrap();
        let mut previous = None;
        for (index, notes) in p.bars.iter_mut().enumerate() {
            let number = index as u32 + 1;
            let bar = Bar::new(project, number);
            let (n, d) = bar.meter;
            let grouping = project.grouping_at(bar.start);
            let quarters = |beat: f64| (beat - bar.start) * 4. / f64::from(d);
            let divisions = [480_i64, 10080, 1008000, 10080000]
                .into_iter()
                .find(|&div| {
                    notes.iter().all(|(_, f)| {
                        [f.start, f.end].iter().all(|&beat| {
                            let tick = quarters(beat) * div as f64;
                            (tick - tick.round()).abs() < 1e-5
                        })
                    })
                })
                .unwrap_or(10080000);
            let tick = |beat: f64| (quarters(beat) * divisions as f64).round() as i64;
            write!(
                xml,
                "<measure number=\"{number}\"><attributes><divisions>{divisions}</divisions>"
            )
            .unwrap();
            if previous != Some((bar.meter, grouping)) {
                let beats = if grouping.groups.is_empty() {
                    n.to_string()
                } else {
                    Grouping::lengths(&grouping.groups)
                };
                write!(
                    xml,
                    "<time><beats>{beats}</beats><beat-type>{d}</beat-type></time>"
                )
                .unwrap();
                previous = Some((bar.meter, grouping));
            }
            if number == 1 {
                write!(xml, "<clef><sign>{sign}</sign><line>{line}</line></clef>").unwrap();
                if shift != 0 {
                    write!(
                        xml,
                        "<transpose><chromatic>-{shift}</chromatic></transpose>"
                    )
                    .unwrap();
                }
            }
            xml.push_str("</attributes>\n");
            if number == 1 && i == 0 {
                writeln!(xml, "<sound tempo=\"{}\"/>", project.tempo).unwrap();
            }
            if notes.is_empty() {
                writeln!(
                    xml,
                    "<note><rest measure=\"yes\"/><duration>{}</duration></note>",
                    tick(bar.end)
                )
                .unwrap();
            }
            notes.sort_by_key(|(voice, _)| *voice);
            let mut cursor = 0;
            let mut lane = 0;
            for &(voice, f) in notes.iter() {
                if lane != voice && cursor != 0 {
                    writeln!(xml, "<backup><duration>{cursor}</duration></backup>").unwrap();
                    cursor = 0;
                }
                lane = voice;
                let start = tick(f.start);
                let end = tick(f.end);
                if start < cursor || start >= end {
                    return Err(
                        "A note cannot be represented at MusicXML export resolution.".into(),
                    );
                }
                if start > cursor {
                    writeln!(
                        xml,
                        "<forward><duration>{}</duration><voice>{voice}</voice></forward>",
                        start - cursor
                    )
                    .unwrap();
                }
                note(&mut xml, f, end - start, divisions, voice, shift);
                cursor = end;
                if xml.len() > MAX_XML {
                    return Err("MusicXML output exceeds 4 MiB.".into());
                }
            }
            xml.push_str("</measure>\n");
        }
        xml.push_str("</part>\n");
    }
    xml.push_str("</score-partwise>\n");
    // Reject anything we could not subsequently import, before publishing a file.
    let source = super::import::decode(&xml, &Default::default())?;
    crate::format::parse(&source)?;
    Ok(xml)
}
