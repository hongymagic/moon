//! The Settings bridge exposes a small typed action surface, never arbitrary CLI text.
use moon_core::protocol::Request;
use serde_json::{Value, json};

pub fn request(method: &str, params: &Value) -> Result<Value, String> {
    let (ipc_method, allowed): (&str, &[&str]) = match method {
        "window-action" => ("window", &["generation", "revision", "target", "action"]),
        "group-tabs" => ("group-tabs", &["generation", "revision", "source", "target"]),
        "tile-drop" => {
            ("tile-drop", &["generation", "revision", "source", "target", "zone", "preview"])
        }
        "layout-undo" => ("undo", &["generation", "revision"]),
        "layout-redo" => ("redo", &["generation", "revision"]),
        "desktop-action" => ("control", &["generation", "revision", "action"]),
        _ => return Err("This desktop action is not supported.".into()),
    };
    let params = params.as_object().ok_or("Desktop action parameters must be an object.")?;
    if let Some(key) = params.keys().find(|key| !allowed.contains(&key.as_str())) {
        return Err(format!("Unknown desktop action field: {key}."));
    }
    let mut value = json!({"version":1,"id":"settings","method":ipc_method});
    value.as_object_mut().unwrap().extend(params.clone());
    Request::parse(&value.to_string())?;
    Ok(value)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn redo_is_guarded_and_cannot_carry_commands() {
        let mut params = json!({"generation":"7:42","revision":"6"});
        assert_eq!(request("layout-redo", &params).unwrap()["method"], "redo");
        params["commands"] = json!(["close"]);
        assert!(request("layout-redo", &params).is_err());
        assert!(request("layout-redo", &json!({"generation":"7:42"})).is_err());
    }

    #[test]
    fn shortcut_guide_uses_the_guarded_control_without_command_text() {
        let mut params = json!({"generation":"7:42","revision":"3","action":"shortcut-guide"});
        let control = request("desktop-action", &params).unwrap();
        assert_eq!(control["method"], "control");
        assert_eq!(control["action"], "shortcut-guide");
        params["revision"] = Value::Null;
        assert!(request("desktop-action", &params).is_err());
        params["revision"] = json!("3");
        params["commands"] = json!(["cheatsheet"]);
        assert!(request("desktop-action", &params).is_err());
    }

    #[test]
    fn tile_preview_and_commit_preserve_both_guarded_identities() {
        for preview in [true, false] {
            let mut params = json!({"generation":"1:2","revision":"3",
                "source":{"id":"1","process_id":"2","process_birth":"3"},
                "target":{"id":"4","process_id":"5","process_birth":"6"},
                "zone":"bottom","preview":preview});
            let action = request("tile-drop", &params).unwrap();
            assert_eq!(action["method"], "tile-drop");
            assert_eq!(action["preview"], preview);
            assert_eq!(action["target"], params["target"]);
            params["target"]["commands"] = json!(["exit"]);
            assert!(request("tile-drop", &params).is_err());
        }
    }

    #[test]
    fn scratchpad_name_checks_the_complete_window_request() {
        for name in ["terminal", ""] {
            let action = json!({"type":"scratchpad-name","name":name});
            let mut params = json!({"generation":"7:42","revision":"3",
                "target":{"id":"9007199254740993","process_id":"2","process_birth":"134391580679147115"},
                "action":action});
            let parsed = request("window-action", &params).unwrap();
            assert_eq!(parsed["method"], "window");
            assert_eq!(parsed["target"], params["target"]);
            assert_eq!(parsed["action"], action);
            params["action"]["commands"] = json!(["exit"]);
            assert!(request("window-action", &params).is_err());
        }
    }

    #[test]
    fn borrow_and_return_use_only_guarded_window_identities() {
        for action in ["borrow-here", "return-borrowed"] {
            let mut params = json!({"generation":"7:42","revision":"5",
                "target":{"id":"17","process_id":"3","process_birth":"999"},
                "action":{"type":action}});
            assert_eq!(request("window-action", &params).unwrap()["action"], params["action"]);
            params["action"]["workspace"] = json!("2");
            assert!(request("window-action", &params).is_err());
        }
    }

    #[test]
    fn placement_preferences_come_from_the_live_window_only() {
        for verb in ["remember-placement", "forget-placement"] {
            let mut params = json!({"generation":"1:2","revision":"3",
                "target":{"id":"4","process_id":"5","process_birth":"6"},
                "action":{"type":verb}});
            assert!(request("window-action", &params).is_ok());
            params["action"]["neighbor"] = json!("editor");
            assert!(request("window-action", &params).is_err());
        }
    }

    #[test]
    fn tabs_validate_both_identities_and_accept_no_command_text() {
        let mut params = json!({"generation":"3:4","revision":"6",
            "source":{"id":"7","process_id":"8","process_birth":"9"},
            "target":{"id":"4","process_id":"5","process_birth":"6"}});
        assert_eq!(request("group-tabs", &params).unwrap()["method"], "group-tabs");
        params["commands"] = json!(["exit"]);
        assert!(request("group-tabs", &params).is_err());
        params.as_object_mut().unwrap().remove("commands");
        params["target"] = params["source"].clone();
        assert!(request("group-tabs", &params).is_err());
        params.as_object_mut().unwrap().remove("source");
        params["action"] = json!({"type":"ungroup"});
        assert!(request("window-action", &params).is_ok());
    }
    #[test]
    fn host_cannot_override_the_protocol_or_inject_commands() {
        for params in [
            json!({"method":"lifecycle","action":"exit"}),
            json!({"generation":"a","revision":"1","commands":["exec anything"]}),
            json!({"version":2,"id":"replacement"}),
            Value::Null,
        ] {
            assert!(request("window-action", &params).is_err());
        }
        assert!(request("exec", &json!({})).is_err());
    }
}
