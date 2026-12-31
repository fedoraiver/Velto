use serde::Deserialize;
use serde_json::{Value, json};
use velto_extension_sdk::{Context, Field, Proposal, Result, export_extension};

#[derive(Deserialize)]
#[serde(untagged, deny_unknown_fields)]
enum Arguments {
    Inspect {},
    Rename { track: String, name: String },
}

fn run(ctx: &Context, proposal: &mut Proposal<'_>) -> Result<Value> {
    if ctx.id() != "user.rust_demo" {
        return Err("Unknown action for the Rust demo.".into());
    }
    let args = ctx
        .args::<Arguments>()
        .map_err(|_| "Provide both track and name as strings, or omit both.")?;
    let project = ctx.project()?;
    let selection = ctx.field(Field::Selection)?;
    if let Arguments::Rename { track, name } = args {
        let target = project.track(&track)?;
        proposal.transaction(|tx| tx.rename_track(target.id, &name))?;
    }
    Ok(json!({"title": project.title, "selection": selection}))
}

export_extension!(run);

#[cfg(test)]
mod tests;
