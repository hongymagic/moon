//! Resolve only identities from a fresh daemon catalog, never a PID from the page.
use crate::preview_layout::Target;
use moon_core::{
    config::{launch_process, validate_launch_path},
    ids::WindowId,
};
use serde_json::Value;

pub fn capture(
    desktop: &Value,
    workspace: &str,
    lookup: impl Fn(WindowId, u32, u64) -> Option<String>,
) -> Result<Vec<Option<String>>, &'static str> {
    if desktop["paused"] != false || desktop["session_suspended"] != false {
        return Err("Resume Moon on the desktop before capturing apps.");
    }
    if !desktop["workspaces"]
        .as_array()
        .is_some_and(|list| list.iter().any(|w| w["name"] == workspace))
    {
        return Err(
            "This workspace isn’t on the running desktop. Save workspace changes and try again.",
        );
    }
    let windows = desktop["windows"].as_array().ok_or("Moon could not read the open windows.")?;
    if desktop["total_windows"].as_u64() != Some(windows.len() as u64) {
        return Err("The window list is incomplete. Refresh the desktop and try again.");
    }
    let mut tiles = Vec::new();
    for window in windows {
        let state = &window["state"];
        let eligible = state.get("can_capture_app").unwrap_or(&state["can_drop"]);
        if window["workspace"] != workspace || eligible != true {
            continue;
        }
        let index = window["tile_index"].as_u64().ok_or(
            "The running Moon version did not report tile order. Restart Moon and try again.",
        )?;
        tiles.push((index, window));
    }
    tiles.sort_unstable_by_key(|(index, _)| *index);
    if tiles.windows(2).any(|pair| pair[0].0 == pair[1].0) {
        return Err("Moon could not verify the tile order. Try capturing again.");
    }
    // Keep an empty row in place for an inaccessible app. Two windows of
    // the same executable are separate choices until the user resolves them.
    Ok(tiles
        .into_iter()
        .map(|(_, window)| {
            let (id, pid, birth) = Target::from_catalog(window)?.numbers()?;
            let path = lookup(WindowId(id), pid, birth)?;
            let expected = window["process"].as_str()?.to_lowercase();
            (validate_launch_path(&path).is_ok() && launch_process(&path) == expected)
                .then_some(path)
        })
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn fixture() -> Value {
        let tile = |id: u64, index: u64, name: &str| {
            json!({
                "id": id.to_string(),
                "process_id": "42",
                "process_birth": "134391580679147114",
                "workspace": "Work",
                "tile_index": index,
                "state": { "can_drop": true },
                "process": name,
                "title": "Private file",
                "class": "Private class"
            })
        };
        json!({
            "workspaces": [{ "name": "Work" }],
            "paused": false,
            "session_suspended": false,
            "total_windows": 6,
            "windows": [
                tile(1, 3, "EDITOR"),
                tile(2, 0, "Browser"),
                tile(3, 1, "Editor"),
                tile(4, 2, "Terminal"),
                { "workspace": "Elsewhere", "state": { "can_drop": true } },
                { "workspace": "Work", "state": { "can_drop": false } }
            ]
        })
    }

    #[test]
    fn capture_uses_the_catalog_permission_for_parked_tabs_and_excluded_tiles() {
        let mut view = fixture();
        let tiles = view["windows"].as_array_mut().unwrap();
        tiles[1]["state"] = json!({ "can_drop": false, "can_capture_app": true });
        tiles[2]["state"] = json!({ "can_drop": true, "can_capture_app": false });
        let paths = capture(&view, "Work", |id, _, _| match id.0 {
            2 => Some(r"C:\Browser.exe".into()),
            4 => Some(r"C:\Terminal.exe".into()),
            1 => Some(r"C:\Editor.exe".into()),
            _ => panic!("looked up an excluded tile"),
        })
        .unwrap();
        assert_eq!(
            paths,
            [
                Some(r"C:\Browser.exe".into()),
                Some(r"C:\Terminal.exe".into()),
                Some(r"C:\Editor.exe".into()),
            ]
        );
    }

    #[test]
    fn capture_keeps_duplicate_names_and_unreadable_rows_in_tree_order() {
        let paths = capture(&fixture(), "Work", |id, pid, birth| {
            assert_eq!((pid, birth), (42, 134391580679147114));
            match id.0 {
                1 | 3 => Some(r"C:\Apps\Editor.exe".into()),
                2 => Some(r"D:\Browser.exe".into()),
                4 => None,
                _ => panic!("looked up an unrelated tile"),
            }
        })
        .unwrap();
        assert_eq!(
            paths,
            [
                Some(r"D:\Browser.exe".into()),
                Some(r"C:\Apps\Editor.exe".into()),
                None,
                Some(r"C:\Apps\Editor.exe".into())
            ]
        );
    }

    #[test]
    fn capture_rejects_unavailable_desktops_and_never_guesses_an_executable() {
        let mut view = fixture();
        let fail = |_, _, _| panic!("unexpected lookup");
        assert!(capture(&view, "New", fail).is_err());
        for (key, value) in [
            ("paused", json!(true)),
            ("session_suspended", json!(true)),
            ("total_windows", json!(9)),
        ] {
            let mut invalid = view.clone();
            invalid[key] = value;
            assert!(capture(&invalid, "Work", fail).is_err());
        }
        view["windows"][0]["process_birth"] = json!("0");
        let paths = capture(&view, "Work", |id, _, _| {
            Some(match id.0 {
                2 => r"C:\Browser.exe --file".into(),
                3 => r"\\share\Editor.exe".into(),
                4 => r"D:\Wrong.exe".into(),
                _ => panic!("invalid identity"),
            })
        })
        .unwrap();
        assert_eq!(paths, [None, None, None, None]);
        view["windows"][0]["tile_index"] = Value::Null;
        assert!(capture(&view, "Work", fail).is_err());
    }
}
