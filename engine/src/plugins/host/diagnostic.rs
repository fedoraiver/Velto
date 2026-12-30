//! A failed worker has no authority. Its diagnostic belongs to one device in
//! that generation and can outlive an unsuccessful launch without a fallback.
use super::*;

#[derive(Serialize)]
pub(super) struct Diagnostic {
    generation: u64,
    pub(super) retry_of: Option<u64>,
    instance: String,
    class_id: String,
    fingerprint: String,
    track: String,
    stage: String,
    reason: String,
    flags: u32,
    message: String,
}

impl Diagnostic {
    pub(super) fn parse(chain: &Chain, generation: u64, error: &str) -> Option<Self> {
        let (instance, detail) = error.split_once(": ")?;
        let device = chain
            .devices
            .iter()
            .find(|d| d.instance == instance && d.format == PluginFormat::Vst3)?;
        let (fields, message) = detail.strip_prefix("VST3 [stage=")?.split_once("] ")?;
        let (stage, fields) = fields.split_once(" reason=")?;
        let (reason, flags) = fields.split_once(" flags=0x")?;
        if !matches!(
            stage,
            "create" | "inspect" | "process" | "capture" | "restore"
        ) || !(1..=64).contains(&reason.len())
            || !reason.bytes().all(|c| c.is_ascii_lowercase() || c == b'_')
            || flags.len() != 8
            || !flags.bytes().all(|c| c.is_ascii_hexdigit())
            || message.len() > 1024
            || message.chars().any(char::is_control)
        {
            return None;
        }
        Some(Self {
            generation,
            retry_of: None,
            instance: instance.to_owned(),
            class_id: device.class_id.clone(),
            fingerprint: device.fingerprint.clone(),
            track: chain.track.clone(),
            stage: stage.into(),
            reason: reason.into(),
            flags: u32::from_str_radix(flags, 16).ok()?,
            message: message.into(),
        })
    }

    pub(super) fn for_state_change<'a>(
        groups: impl Iterator<Item = (u64, &'a Chain)>,
        touched: &[u64],
        error: &str,
    ) -> Option<Self> {
        groups
            .filter(|(generation, _)| touched.contains(generation))
            .find_map(|(generation, chain)| Self::parse(chain, generation, error))
    }

    pub(super) fn remember(self, rows: &mut Vec<Self>) {
        rows.retain(|row| row.instance != self.instance);
        if rows.len() >= 128 {
            rows.remove(0);
        }
        rows.push(self);
    }

    pub(super) fn matches(&self, p: &Project) -> bool {
        p.plugin_devices().any(|(track, _, _, d)| {
            track.id == self.track
                && !d.bypassed
                && d.instance_id == self.instance
                && d.format == PluginFormat::Vst3
                && d.class_id == self.class_id
                && d.fingerprint.as_deref() == Some(self.fingerprint.as_str())
        })
    }
    pub(super) fn belongs_to(&self, chain: &Chain) -> bool {
        chain.contains(&self.instance)
    }
}
