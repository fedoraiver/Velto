use super::{Value, tr};

pub(super) fn title(zh: bool, engine: Option<&Value>) -> String {
    let gui = velto_protocol::build_info();
    let local = format!(
        "{} · {}",
        gui["commit"].as_str().unwrap(),
        gui["built_at"].as_str().unwrap()
    );
    let gui_label = tr(zh, "GUI");
    let Some(engine) = engine else {
        return format!("Velto · {gui_label} {local}");
    };
    let (Some(id), Some(commit), Some(built_at)) = (
        engine["id"].as_str(),
        engine["commit"].as_str(),
        engine["built_at"].as_str(),
    ) else {
        return format!(
            "Velto · {} · {gui_label} {local}",
            tr(zh, "Engine build unknown")
        );
    };
    let engine_label = tr(zh, "Engine");
    if gui["id"] == id {
        format!("Velto · {gui_label} + {engine_label} {local}")
    } else {
        format!(
            "Velto · {} · {gui_label} {local} · {engine_label} {commit} · {built_at}",
            tr(zh, "Build mismatch")
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn title_distinguishes_offline_matching_legacy_and_rebuilt_engines() {
        let mut engine = velto_protocol::build_info();
        let offline = title(false, None);
        assert!(offline.contains(engine["commit"].as_str().unwrap()));
        assert!(offline.contains(engine["built_at"].as_str().unwrap()));
        assert!(!offline.contains("Engine"));
        assert!(title(false, Some(&engine)).contains("GUI + Engine"));
        assert!(title(false, Some(&Value::Null)).contains("Engine build unknown"));
        engine["id"] = "another-build".into();
        let mismatch = title(false, Some(&engine));
        assert!(mismatch.contains("Build mismatch"));
        assert!(mismatch.contains("Engine"));
        assert_ne!(title(true, Some(&engine)), mismatch);
    }
}
