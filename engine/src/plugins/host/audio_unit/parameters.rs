//! The C API exposes global AudioUnitParameterID values as UInt32.
//! Exclude non-realtime and topology-changing controls from automation.
use super::{Param, abi::*};
use crate::plugins::macos::cf;

const RELEASE: u32 = 1 << 4;
const HAS_NAME: u32 = 1 << 27;
const READ: u32 = 1 << 30;
const WRITE: u32 = 1 << 31;
const RESTRICTED: u32 = (1 << 15) | (1 << 24) | (1 << 28) | (1 << 29);

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Range {
    pub id: u32,
    pub min: f64,
    pub max: f64,
    pub steps: u32,
    pub writable: bool,
}

impl Range {
    fn new(id: u32, p: &Parameter) -> Result<Self, String> {
        let (min, max) = (f64::from(p.min), f64::from(p.max));
        if !min.is_finite() || !max.is_finite() || max < min || id == u32::MAX {
            return Err("Invalid Audio Unit parameter range or ID".into());
        }
        let steps = if matches!(p.unit, 1 | 2) {
            if min.fract() != 0. || max.fract() != 0. || max - min > u32::MAX as f64 {
                return Err("Invalid indexed Audio Unit parameter".into());
            }
            (max - min) as u32
        } else {
            0
        };
        Ok(Self {
            id,
            min,
            max,
            steps,
            writable: max > min && p.flags & (READ | WRITE | RESTRICTED) == READ | WRITE,
        })
    }

    pub(super) fn plain(&self, value: f64) -> Option<f32> {
        if !self.writable || !(0.0..=1.0).contains(&value) {
            return None;
        }
        let v = (self.min + value * (self.max - self.min)).clamp(self.min, self.max);
        Some(if self.steps == 0 { v } else { v.round() } as f32)
    }

    fn normalized(&self, value: f32) -> Result<f64, String> {
        let value = f64::from(value);
        if !(self.min..=self.max).contains(&value) {
            return Err("Invalid Audio Unit parameter value".into());
        }
        Ok(if self.min == self.max {
            0.
        } else {
            (value - self.min) / (self.max - self.min)
        })
    }
}

fn title(p: &Parameter, id: u32) -> String {
    // SAFETY: only read fields marked valid by AudioUnitParameterInfo.
    // Dynamic names (including custom unit names) transfer a +1 reference.
    let has_name = p.flags & HAS_NAME != 0;
    let name = if has_name {
        unsafe { cf::text(p.cf_name, 256) }
    } else {
        None
    };
    if p.flags & RELEASE != 0 {
        if has_name {
            drop(cf::Owned::new(p.cf_name));
        }
        if p.unit == 26 {
            drop(cf::Owned::new(p.unit_name));
        }
    }
    name.or_else(|| {
        let end = p.name.iter().position(|b| *b == 0).unwrap_or(p.name.len());
        std::str::from_utf8(&p.name[..end])
            .ok()
            .filter(|s| !s.chars().any(char::is_control))
            .map(str::to_owned)
    })
    .filter(|s| !s.trim().is_empty())
    .unwrap_or_else(|| format!("Parameter {id}"))
}

pub(super) fn read(unit: Unit) -> Result<(Vec<Range>, Vec<Param>), String> {
    let Some((mut bytes, _)) = property(unit, PARAM_LIST)? else {
        return Ok(Default::default());
    };
    if bytes % 4 != 0 || bytes > 4096 * 4 {
        return Err("Invalid Audio Unit parameter count".into());
    }
    if bytes == 0 {
        return Ok(Default::default());
    }
    let mut ids = vec![0u32; bytes as usize / 4];
    let expected = bytes;
    // SAFETY: the bounded property list is exactly an array of UInt32 IDs.
    status(
        unsafe {
            AudioUnitGetProperty(
                unit,
                PARAM_LIST,
                GLOBAL,
                0,
                ids.as_mut_ptr().cast(),
                &mut bytes,
            )
        },
        "parameter list",
    )?;
    ids.sort_unstable();
    if bytes != expected || ids.windows(2).any(|p| p[0] == p[1]) || ids.contains(&u32::MAX) {
        return Err("Changed or duplicate Audio Unit parameter IDs".into());
    }
    let mut ranges = Vec::new();
    let mut params = Vec::new();
    for id in ids {
        let p: Parameter = get(unit, PARAM_INFO, GLOBAL, id)?;
        let title = title(&p, id);
        if p.flags & READ == 0 {
            continue;
        }
        let range = Range::new(id, &p)?;
        let mut value = 0.;
        // SAFETY: the live unit reported this global parameter and it is readable.
        status(
            unsafe { AudioUnitGetParameter(unit, id, GLOBAL, 0, &mut value) },
            "parameter read",
        )?;
        params.push(Param {
            id,
            title,
            steps: range.steps,
            value: range.normalized(value)?,
            automatable: range.writable,
            declared_automatable: range.writable,
        });
        ranges.push(range);
    }
    Ok((ranges, params))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalized_ranges_round_indices_and_refuse_unsafe_writes() {
        let mut p = Parameter {
            min: -2.,
            max: 2.,
            flags: READ | WRITE,
            unit: 1,
            ..Default::default()
        };
        let r = Range::new(8, &p).unwrap();
        assert_eq!(r.steps, 4);
        assert_eq!(r.plain(0.62), Some(0.));
        assert_eq!(r.normalized(-1.).unwrap(), 0.25);
        assert!(r.plain(f64::NAN).is_none() && r.plain(1.1).is_none());
        p.unit = 0;
        assert_eq!(Range::new(9, &p).unwrap().plain(0.375), Some(-0.5));
        for mask in [0, 1 << 15, 1 << 24, 1 << 28, 1 << 29] {
            p.flags = READ | if mask == 0 { 0 } else { WRITE | mask };
            assert!(Range::new(9, &p).unwrap().plain(0.5).is_none());
        }
        p.max = f32::INFINITY;
        assert!(Range::new(1, &p).is_err());
        assert!(Range::new(u32::MAX, &Parameter::default()).is_err());
    }
}
