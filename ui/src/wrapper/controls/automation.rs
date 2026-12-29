use super::{Document, Ui, Value, tr};
use velto_protocol::curves::{
    CurveChange, CurveInstance, CurvePoint, CurveSource, CurveTransform, Target,
};

pub(super) fn button(
    ui: &mut Ui,
    doc: &Document,
    address: &str,
    value: f64,
    zh: bool,
) -> Option<Value> {
    let project = doc.project.as_ref()?;
    if let Some(lane) = project
        .curves
        .instances
        .iter()
        .find(|i| i.target == address)
    {
        ui.small(tr(zh, "Automation"))
            .on_hover_text(format!("{} · {}", tr(zh, "Curves"), lane.id));
        return None;
    }
    let key = ui.id().with("automation-error");
    if ui
        .small_button(tr(zh, "+ Lane"))
        .on_hover_text(tr(
            zh,
            "Create a project-length automation lane at the startup value. Edit it in Curves.",
        ))
        .clicked()
    {
        match create(doc, address, value) {
            Ok(cmd) => return Some(cmd),
            Err(error) => ui.data_mut(|d| d.insert_temp(key, error)),
        };
    }
    if let Some(error) = ui.data(|d| d.get_temp::<String>(key)) {
        ui.colored_label(ui.visuals().warn_fg_color, "!")
            .on_hover_text(error);
    }
    None
}

/// Commit the source and binding together, using the same validation and
/// normalized domain as the Curves panel. Existing lanes are never replaced.
pub(super) fn create(doc: &Document, address: &str, value: f64) -> Result<Value, String> {
    let project = doc.project.as_ref().ok_or("No project.")?;
    if !matches!(project.curve_target(address)?, Target::Plugin { .. })
        || !(0.0..=1.0).contains(&value)
        || project.curves.instances.iter().any(|i| i.target == address)
    {
        return Err("Cannot add a plug-in automation lane for this target.".into());
    }
    let unused = |prefix: &str| {
        (1..)
            .map(|i| format!("{prefix}_{i}"))
            .find(|id| {
                project.curves.source(id).is_none()
                    && !project
                        .curves
                        .instances
                        .iter()
                        .any(|i| i.id == *id || i.transform.id == *id)
            })
            .unwrap()
    };
    let length = project.beats();
    let source = CurveSource {
        id: unused("shape"),
        length,
        points: vec![CurvePoint {
            id: "first".into(),
            beat: 0.,
            value,
            curve: Default::default(),
            handles: None,
            incoming: None,
            step_value: None,
            midi: None,
        }],
    };
    let instance = CurveInstance {
        id: unused("lane"),
        source: source.id.clone(),
        start: 0.,
        length,
        target: address.into(),
        transform: CurveTransform {
            id: unused("map"),
            from: 0.,
            to: 1.,
        },
        link: None,
        note_id: None,
        chain: vec![],
    };
    crate::curves::edit_request(
        doc,
        doc.revision,
        vec![
            CurveChange::AddSource { source },
            CurveChange::AddInstance { instance },
        ],
    )
}
