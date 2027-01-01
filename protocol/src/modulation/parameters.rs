use super::*;
use crate::parameters::{Definition, Kind, ParameterValue, Provider};
use serde_json::{Value, json};

impl Connection {
    pub fn depth_limit(&self) -> f32 {
        match self.target.rsplit(':').next() {
            Some("gain") => 102.,
            Some("pan") => 2.,
            Some("rate_hz") => Input::Rate.range().1,
            Some("sensitivity") => Input::Sensitivity.range().1,
            _ => 1.,
        }
    }

    pub fn unit(&self) -> &'static str {
        match self.target.rsplit(':').next() {
            Some("gain") => "dB",
            Some("rate_hz") => "Hz",
            Some("sensitivity") => "x",
            _ => "normalized",
        }
    }
}

struct Field {
    address: String,
    definition: Definition,
    value: Value,
}

impl Modulation {
    fn fields(&self) -> Vec<Field> {
        let mut fields = Vec::new();
        let mut add = |scope: &str,
                       id: &str,
                       key: &str,
                       value: Value,
                       range: Option<(f32, f32)>,
                       unit: &str,
                       choices: &[&str]| {
            let kind = if range.is_some() {
                Kind::Scalar
            } else if choices.is_empty() {
                Kind::Boolean
            } else {
                Kind::Enum
            };
            let definition = Definition {
                key: key.into(),
                provider: Provider::Modulation,
                source: json!({"id":id}),
                kind,
                unit: (!unit.is_empty()).then(|| unit.to_owned()),
                min: range.map(|(min, _)| f64::from(min)),
                max: range.map(|(_, max)| f64::from(max)),
                step: None,
                choices: choices.iter().map(|s| (*s).to_owned()).collect(),
                readable: true,
                writable: true,
                automatable: false,
                realtime: false,
                undoable: true,
            };
            fields.push(Field {
                address: format!("{scope}:{id}:{key}"),
                definition,
                value,
            });
        };
        for node in &self.nodes {
            let id = &node.id;
            for &input in node.source.inputs() {
                let unit = match input {
                    Input::Rate => "Hz",
                    Input::Amplitude => "normalized",
                    Input::Sensitivity => "x",
                };
                add(
                    "modulator",
                    id,
                    input.key(),
                    json!(input.base(&node.source)),
                    Some(input.range()),
                    unit,
                    &[],
                );
            }
            match &node.source {
                Source::Lfo {
                    phase, waveform, ..
                } => {
                    add(
                        "modulator",
                        id,
                        "phase",
                        json!(phase),
                        Some((0., 1.)),
                        "cycles",
                        &[],
                    );
                    add(
                        "modulator",
                        id,
                        "waveform",
                        json!(waveform),
                        None,
                        "",
                        &["sine", "triangle", "saw", "square"],
                    );
                }
                Source::Envelope {
                    attack_ms,
                    release_ms,
                    tap,
                    ..
                } => {
                    for (key, value) in [("attack_ms", attack_ms), ("release_ms", release_ms)] {
                        add(
                            "modulator",
                            id,
                            key,
                            json!(value),
                            Some((0., 5000.)),
                            "ms",
                            &[],
                        );
                    }
                    add(
                        "modulator",
                        id,
                        "tap",
                        json!(tap),
                        None,
                        "",
                        &["pre", "post"],
                    );
                }
            }
        }
        for link in &self.connections {
            add(
                "modulation",
                &link.id,
                "depth",
                json!(link.depth),
                Some((0., link.depth_limit())),
                link.unit(),
                &[],
            );
            for (key, value) in [("inverted", link.inverted), ("bypass", link.bypass)] {
                add("modulation", &link.id, key, json!(value), None, "", &[]);
            }
        }
        fields
    }

    pub fn parameters(&self) -> Vec<Value> {
        self.fields()
            .into_iter()
            .map(|field| field.definition.describe(field.address, Some(field.value)))
            .collect()
    }

    /// Only fields in the catalog can be changed. Topology and identity belong
    /// to the patch edit, which validates the complete proposed dependency graph.
    pub fn set_parameter(&mut self, address: &str, value: ParameterValue) -> Result<(), String> {
        let field = self
            .fields()
            .into_iter()
            .find(|field| field.address == address)
            .ok_or("Unknown modulation parameter.")?;
        if !field.definition.accepts(&value) {
            return Err(format!("Invalid type or range for {address}."));
        }
        let id = field.definition.source["id"].as_str().unwrap();
        let key = field.definition.key;
        if address.starts_with("modulator:") {
            let node = self.nodes.iter_mut().find(|node| node.id == id).unwrap();
            let mut data = json!(node.source);
            data[key] = json!(value);
            node.source = serde_json::from_value(data).map_err(|e| e.to_string())?;
        } else {
            let link = self
                .connections
                .iter_mut()
                .find(|link| link.id == id)
                .unwrap();
            let mut data = json!(link);
            data[key] = json!(value);
            *link = serde_json::from_value(data).map_err(|e| e.to_string())?;
        }
        Ok(())
    }
}
