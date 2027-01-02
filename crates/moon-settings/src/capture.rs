//! Resolve process images in Settings only for an explicit capture. Never
//! forward the catalog, command lines, or window metadata to the editor.
use moon_core::{
    config::{launch_process, validate_launch_path},
    protocol::WindowTarget,
};
use serde::Deserialize;
use serde_json::{Value, json};

#[derive(Deserialize)]
struct Desktop {
    workspaces: Vec<Workspace>,
    windows: Vec<Window>,
    paused: bool,
    session_suspended: bool,
}
#[derive(Deserialize)]
struct Workspace {
    name: String,
    windows: usize,
}
#[derive(Deserialize)]
struct Window {
    id: String,
    process_id: String,
    process_birth: String,
    process: String,
    workspace: String,
    state: State,
    tile_index: Option<usize>,
}
#[derive(Deserialize)]
struct State {
    can_drop: bool,
}

pub(super) fn rows(
    desktop: Value,
    workspace: &str,
    resolve: impl Fn(&WindowTarget) -> Option<String>,
) -> Result<Value, String> {
    let Desktop { workspaces, mut windows, paused, session_suspended } =
        serde_json::from_value(desktop)
            .map_err(|_| "Update Moon and refresh the desktop before capturing apps.")?;
    if paused || session_suspended {
        return Err("Resume Moon before capturing apps.".into());
    }
    let source = workspaces
        .into_iter()
        .find(|w| w.name == workspace)
        .ok_or("Save this workspace and load the configuration in Moon before capturing it.")?;
    windows.retain(|w| w.workspace == workspace);
    if windows.len() != source.windows {
        return Err("The workspace list is incomplete. Refresh Moon and try again.".into());
    }
    windows.retain(|w| w.state.can_drop);
    if windows.iter().any(|w| w.tile_index.is_none()) {
        return Err("Update Moon and restart it before capturing tile order.".into());
    }
    windows.sort_by_key(|w| w.tile_index);
    let mut apps = Vec::new();
    for w in windows {
        let target =
            WindowTarget { id: w.id, process_id: w.process_id, process_birth: w.process_birth };
        let image = resolve(&target).filter(|file| {
            validate_launch_path(file).is_ok() && launch_process(file) == w.process.to_lowercase()
        });
        // A missing or inaccessible executable is a row to repair, not
        // permission to guess another app or silently omit a tile.
        apps.push(json!({"path":image.unwrap_or_default(),"process":w.process}));
    }
    Ok(Value::Array(apps))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture() -> Value {
        let tile = |id: u32, workspace: &str, index: usize, name: &str, eligible: bool| {
            json!({
                "id":id.to_string(),"process_id":"99","process_birth":"134391580679147114",
                "process":name,"title":"Never expose this document","workspace":workspace,
                "tile_index":index,"state":{"can_drop":eligible}
            })
        };
        json!({"workspaces":[{"name":"Work","windows":4},{"name":"Other","windows":1}],
           "windows":[tile(1,"Work",3,"Tool",true),tile(2,"Work",2,"editor",true),
              tile(3,"Work",1,"Shell",false),tile(4,"Other",0,"Other",true),
              tile(5,"Work",0,"Editor",true)],"paused":false,"session_suspended":false})
    }

    #[test]
    fn captures_only_ordinary_selected_tiles_in_tree_order_including_duplicate_apps() {
        let result = rows(fixture(), "Work", |target| match target.numbers().unwrap().0.0 {
            1 => None,
            2 => Some(r"D:\bin\Editor.exe".into()),
            5 => Some(r"C:\bin\Editor.EXE".into()),
            _ => panic!("unrelated process lookup"),
        })
        .unwrap();
        assert_eq!(
            result,
            json!([
                {"path":r"C:\bin\Editor.EXE","process":"Editor"},
                {"path":r"D:\bin\Editor.exe","process":"editor"},
                {"path":"","process":"Tool"}
            ])
        );
    }

    #[test]
    fn reports_changed_images_invalid_paths_and_incomplete_snapshots() {
        for invalid in
            [r"C:\Different.exe", r"\\host\Editor.exe", r"C:\Editor.exe --flag", r"C:\Editor.pdf"]
        {
            let result = rows(fixture(), "Work", |_| Some(invalid.into())).unwrap();
            assert!(result.as_array().unwrap().iter().all(|row| row["path"] == ""));
        }
        let mut desktop = fixture();
        assert!(rows(desktop.clone(), "New", |_| panic!()).is_err());
        desktop["windows"][0]["tile_index"] = json!(null);
        assert!(rows(desktop.clone(), "Work", |_| panic!()).is_err());
        desktop["windows"].as_array_mut().unwrap().pop();
        assert!(rows(desktop, "Work", |_| panic!()).is_err());
    }
}
