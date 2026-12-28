//! Requests shared by curve editors, scripts and remote clients.
//! A preview carries no authority to write files or commit project edits.
use crate::{
    curves::{CurveChange, CurveSource},
    quantize,
};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Transform {
    Quantize(quantize::Quantize),
    Resample(quantize::Resample),
    Staircase(quantize::Staircase),
}

/// Preset stores a versioned, target-independent Velto brush.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Format {
    Svg,
    Csv,
    Json,
    Txt,
    Preset,
}

/// PNG is file-only. Text and export formats remain unchanged.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum FileFormat {
    Png,
    #[serde(untagged)]
    Text(Format),
}

/// Select pixels in a static PNG before tracing the outlines.
#[derive(Debug, Clone, Copy, Deserialize, Serialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct PngMask {
    /// Inclusive alpha threshold (1 to 255). Defaults to 128.
    #[schemars(range(min = 1, max = 255))]
    pub min_alpha: u8,
    /// Optional RGB color. Omit to select by alpha alone.
    pub color: Option<[u8; 3]>,
    /// Maximum difference in each RGB channel, inclusive. Defaults to 32.
    pub tolerance: u8,
    /// Keep only the contour enclosing the largest area before folding.
    pub largest_only: bool,
}

impl Default for PngMask {
    fn default() -> Self {
        Self {
            min_alpha: 128,
            color: None,
            tolerance: 32,
            largest_only: false,
        }
    }
}

#[derive(Debug, Clone, Copy, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum PointFormat {
    Points,
}

#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
#[serde(untagged, deny_unknown_fields)]
pub enum Input {
    Text {
        format: Format,
        text: String,
    },
    File {
        format: FileFormat,
        path: String,
    },
    Points {
        format: PointFormat,
        /// Pairs of time and value in source units.
        points: Vec<[f64; 2]>,
    },
}

#[derive(PartialEq, Eq, Debug, Clone, Copy, Default, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Fold {
    #[default]
    Split,
    Upper,
    Lower,
    Progress,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Unit {
    #[default]
    Beats,
    Seconds,
    Milliseconds,
}

#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Blend {
    pub source: String,
    /// Weight of the imported values relative to the existing shape.
    #[schemars(range(min = 0, max = 1))]
    pub amount: f64,
}

#[derive(Debug, Clone, Default, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Options {
    /// PNG only. Defaults to all contours with alpha at least 128.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub png: Option<PngMask>,
    /// How to unfold each SVG subpath or PNG contour onto the time axis.
    #[serde(default)]
    pub fold: Fold,
    /// Time unit of numeric input. SVG and PNG span one beat. Presets use local beats.
    #[serde(default)]
    pub unit: Unit,
    /// Interval for one-column samples, in source units. Defaults to one.
    pub sample_step: Option<f64>,
    /// Align the start to this project beat. Defaults to zero.
    pub start: Option<f64>,
    /// Stretch all repetitions together to this many project beats. Omit for original speed.
    pub length: Option<f64>,
    /// Keep this closed source interval before stretching and repeating.
    pub crop: Option<[f64; 2]>,
    #[schemars(range(min = 1, max = 128))]
    pub repeat: Option<usize>,
    #[serde(default)]
    pub flip_x: bool,
    #[serde(default)]
    pub flip_y: bool,
    /// Source values representing zero and one. Defaults to normalized or fitted values.
    pub input_range: Option<[f64; 2]>,
    /// Normalized output range. Target ranges are independent and use native units.
    pub range: Option<[f64; 2]>,
    #[schemars(range(min = 0, max = 1))]
    pub smooth: Option<f64>,
    /// Maximum vertical simplification error in normalized units.
    #[schemars(range(min = 0, max = 1))]
    pub simplify: Option<f64>,
    pub blend: Option<Blend>,
    /// Quantize in absolute project beats.
    pub x: Option<quantize::X>,
    /// Quantize normalized shape values.
    pub y: Option<quantize::Y>,
    #[serde(default)]
    pub merge: quantize::Merge,
}

#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Mapping {
    /// Zero-based output path index.
    #[serde(default)]
    pub path: usize,
    pub target: String,
    /// Native range endpoints default to the target domain.
    pub from: Option<f64>,
    pub to: Option<f64>,
}

#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Import {
    pub input: Input,
    #[serde(default)]
    pub options: Options,
    /// Map one source to several targets by repeating the path index.
    #[serde(default)]
    pub targets: Vec<Mapping>,
}

#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
#[serde(untagged)]
pub enum ExportSource {
    Id(String),
    /// Save a preview as a brush without installing it in the project.
    Shape(CurveSource),
}

#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Export {
    pub source: ExportSource,
    pub format: Format,
    /// Omit for clipboard text. Files must be new and match the format.
    pub path: Option<String>,
    /// Optional interval in source beats for sampled SVG, CSV, JSON or TXT output.
    pub interval: Option<f64>,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Preset {
    pub version: u32,
    pub source: CurveSource,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct PathPreview {
    pub index: usize,
    pub start: f64,
    pub source: CurveSource,
    pub conflicts: Vec<quantize::Conflict>,
    pub input_count: usize,
    pub max_error: f64,
    pub max_shift: f64,
    pub sampled_preset: bool,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct ImportPreview {
    pub revision: u64,
    pub paths: Vec<PathPreview>,
    pub changes: Vec<CurveChange>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct TransformPreview {
    pub revision: u64,
    pub input_count: usize,
    pub max_error: f64,
    pub max_shift: f64,
    #[serde(flatten)]
    pub preview: quantize::Preview,
}
