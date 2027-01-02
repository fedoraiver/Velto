//! Restart is a separate user decision. No diagnostic, editor ticket or
//! successful host request authorizes another launch.
use super::*;

pub(super) const WAIT: &str = "The host is busy or stopping. Wait, then check again.";
pub(super) const INSPECT: &str = "Check the device in Inspector → Plug-in devices.";
const GROUP: &str =
    "In Inspector → Plug-in devices, review all affected devices before choosing Restart group…";
const STOP: &str = "No verified checkpoint. In Inspector → Plug-in devices, review the group, choose Stop group, then start the device again.";

#[derive(PartialEq, Eq)]
pub(super) enum Recovery {
    Retry,
    Check(&'static str),
    Inspector(&'static str),
    Restart { generation: u64, track: String },
}

impl Step {
    pub(super) fn recovering(self) -> bool {
        matches!(
            self,
            Self::CheckRestart | Self::Restart { .. } | Self::Restarting
        )
    }
}

impl Job {
    pub(super) fn failed_group<'a>(&self, result: &'a Value) -> Option<&'a Value> {
        result["failed"].as_array()?.iter().find(|group| {
            group["generation"].is_u64()
                && self.generation.is_none_or(|g| group["generation"] == g)
                && self.in_group(group)
        })
    }

    fn in_group(&self, group: &Value) -> bool {
        group["instances"]
            .as_array()
            .is_some_and(|ids| ids.iter().any(|id| id == &self.device.instance_id))
    }

    pub(super) fn stopping(&self, result: &Value) -> bool {
        result["stopping"]
            .as_array()
            .is_some_and(|groups| groups.iter().any(|g| self.in_group(g)))
    }

    pub(super) fn host_recovery(&self, result: &Value) -> Recovery {
        if result["busy"] == true || self.stopping(result) {
            return Recovery::Check(WAIT);
        }
        let Some(group) = self.failed_group(result) else {
            return Recovery::Inspector(INSPECT);
        };
        if group["restartable"] == false {
            return Recovery::Inspector(STOP);
        }
        // The engine always restarts the original group. Only Inspector
        // presents the controls for deciding what to do with shared groups.
        if group["instances"]
            .as_array()
            .is_some_and(|ids| ids.len() != 1)
        {
            return Recovery::Inspector(GROUP);
        }
        let (Some(generation), Some(track)) =
            (group["generation"].as_u64(), group["track"].as_str())
        else {
            return Recovery::Inspector(INSPECT);
        };
        if generation == 0
            || self.device.bypassed
            || self.device.fingerprint.is_none()
            || result["busy"] != false
            || result["available"] != true
            || result["formats"][self.device.format.key()] != true
            || group["restartable"] != true
            || !result["hosts"].as_array().is_some_and(|hosts| {
                hosts.iter().all(|host| {
                    host["instances"].as_array().is_some_and(|rows| {
                        rows.iter()
                            .all(|row| row["instance"] != self.device.instance_id)
                    })
                })
            })
            || result["failed"]
                .as_array()
                .is_none_or(|groups| groups.iter().filter(|g| self.in_group(g)).count() != 1)
        {
            return Recovery::Inspector(INSPECT);
        }
        Recovery::Restart {
            generation,
            track: track.to_owned(),
        }
    }

    pub(super) fn record_failure(&mut self, reply: Option<&Value>) {
        if let Some(reply) = reply
            && self.step.op() == "list_plugin_hosts"
            && reply["ok"] == true
            && reply["result"]["revision"] == self.revision
        {
            let result = &reply["result"];
            if let Some(group) = self.failed_group(result) {
                self.generation = group["generation"].as_u64();
            }
            if self.step.recovering() || self.generation.is_some() || self.stopping(result) {
                self.recovery = self.host_recovery(result);
                return;
            }
        }
        self.recovery = if self.step.recovering() {
            Recovery::Check(if reply.is_some_and(|r| r["code"] == "busy") {
                WAIT
            } else {
                INSPECT
            })
        } else {
            Recovery::Retry
        };
    }
}
