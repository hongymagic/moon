use crate::{startup::Startup, store::Store};
use moon_core::{
    settings::{Edit, ErrorCode, SettingsError, Snapshot},
    world::World,
};
use serde::Deserialize;
use serde_json::{Value, json};
use std::{
    cell::Cell,
    fs,
    path::PathBuf,
    sync::mpsc,
    thread,
    time::{Duration, Instant},
};
use tao::{
    dpi::LogicalSize,
    event::{Event, WindowEvent},
    event_loop::{ControlFlow, EventLoopBuilder, EventLoopProxy},
    platform::windows::{IconExtWindows, WindowBuilderExtWindows, WindowExtWindows},
    window::{Icon, WindowBuilder},
};
use windows::{
    Win32::{
        Foundation::{HWND, LPARAM, LRESULT, WPARAM},
        Graphics::Dwm::*,
        UI::{
            Controls::MARGINS,
            Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass},
            WindowsAndMessaging::*,
        },
    },
    core::PCWSTR,
};
use wry::{WebContext, WebViewBuilder, WebViewBuilderExtWindows, http::Response};

const ORIGIN: &str = "http://moon.localhost";
const MAX_MESSAGE: usize = 4 * 1024 * 1024;
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Call {
    id: u64,
    method: String,
    #[serde(default)]
    params: Value,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Empty {}

#[derive(Default)]
struct UpdateActions {
    pending: bool,
    offered: bool,
}

impl UpdateActions {
    fn validate(&self, call: &Call, active: bool) -> Result<(), String> {
        serde_json::from_value::<Empty>(call.params.clone()).map_err(|e| e.to_string())?;
        if self.pending {
            return Err("An update is already in progress.".into());
        }
        if call.method == "update-install" {
            if !self.offered {
                return Err("Check for updates before installing a new version.".into());
            }
            if !active {
                return Err("Bring Moon Settings to the front to install the update.".into());
            }
        }
        Ok(())
    }

    fn complete(&mut self, method: &str, body: &Value) {
        self.pending = false;
        self.offered = method == "update-check"
            && body["ok"] == true
            && body["result"]
                .as_str()
                .is_some_and(moon_win::installation::updates::release_version);
    }
}

#[derive(Debug)]
enum UserEvent {
    Call(Call),
    Reply { method: String, body: Value },
    MaterialChanged,
}

// The subclass sees sent preference broadcasts too. An event-loop message hook
// only sees queued messages, and ThemeChanged alone misses contrast changes.
struct MaterialObserver {
    hwnd: HWND,
    attached: Cell<bool>,
    pending: Cell<bool>,
    proxy: EventLoopProxy<UserEvent>,
}
impl MaterialObserver {
    fn new(hwnd: HWND, proxy: EventLoopProxy<UserEvent>) -> Result<Box<Self>, String> {
        let observer =
            Box::new(Self { hwnd, attached: Cell::new(false), pending: Cell::new(false), proxy });
        let installed = unsafe {
            SetWindowSubclass(
                hwnd,
                Some(material_subclass),
                1,
                (&*observer as *const Self) as usize,
            )
        };
        if !installed.as_bool() {
            return Err("Windows could not observe Settings appearance changes.".into());
        }
        observer.attached.set(true);
        Ok(observer)
    }
    fn request_refresh(&self) {
        if !self.pending.replace(true) && self.proxy.send_event(UserEvent::MaterialChanged).is_err()
        {
            self.pending.set(false);
        }
    }
}
impl Drop for MaterialObserver {
    fn drop(&mut self) {
        if self.attached.replace(false) {
            unsafe {
                let _ = RemoveWindowSubclass(self.hwnd, Some(material_subclass), 1);
            }
        }
    }
}
unsafe extern "system" fn material_subclass(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
    id: usize,
    reference: usize,
) -> LRESULT {
    // Installed, called, and removed on the window thread; the boxed observer
    // remains owned by run's closure until after this callback is detached.
    let observer = unsafe { &*(reference as *const MaterialObserver) };
    if message == WM_NCDESTROY {
        observer.attached.set(false);
        unsafe {
            let _ = RemoveWindowSubclass(hwnd, Some(material_subclass), id);
        }
    } else if matches!(
        message,
        WM_SIZE
            | WM_DPICHANGED
            | WM_SETTINGCHANGE
            | WM_THEMECHANGED
            | WM_SYSCOLORCHANGE
            | WM_DWMCOMPOSITIONCHANGED
    ) {
        observer.request_refresh();
    }
    unsafe { DefSubclassProc(hwnd, message, wparam, lparam) }
}
fn failure(message: impl ToString) -> Value {
    json!({"message":message.to_string()})
}
enum IpcError {
    Stopped,
    Failed(String),
}
impl From<windows::core::Error> for IpcError {
    fn from(error: windows::core::Error) -> Self {
        if error.code() == windows::Win32::Foundation::ERROR_FILE_NOT_FOUND.to_hresult() {
            Self::Stopped
        } else {
            Self::Failed(error.to_string())
        }
    }
}
impl std::fmt::Display for IpcError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Stopped => f.write_str("Moon is not running."),
            Self::Failed(message) => f.write_str(message),
        }
    }
}
impl IpcError {
    fn reply(self) -> Value {
        match self {
            Self::Stopped => json!({"code":"stopped","message":self.to_string()}),
            Self::Failed(message) => failure(message),
        }
    }
}
fn ipc_request(method: &str, extra: Value) -> Result<Value, IpcError> {
    let mut message = json!({"version":1,"id":"settings","method":method});
    message.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
    let reply = moon_win::ipc::request(&message)?;
    if reply["ok"] != true {
        return Err(IpcError::Failed(
            reply["error"].as_str().unwrap_or("Moon could not complete the request.").into(),
        ));
    }
    Ok(reply["result"].clone())
}
fn runtime() -> Value {
    match ipc_request("query", json!({"query":"stats"})) {
        Ok(stats) => {
            json!({"running":true,"message":"Your windows are being managed on this desktop.","stats":stats})
        }
        Err(IpcError::Stopped) => {
            json!({"running":false,"message":"You can change settings while Moon is stopped. They apply the next time it starts."})
        }
        Err(IpcError::Failed(message)) => {
            json!({"running":false,"unavailable":true,"message":message})
        }
    }
}
fn data(snapshot: Snapshot, path: &std::path::Path, runtime: Value) -> Value {
    json!({"snapshot":snapshot,"path":path,"version":env!("MOON_VERSION"),"runtime":runtime})
}
fn same_path(a: &str, b: &std::path::Path) -> bool {
    let a = fs::canonicalize(a).unwrap_or_else(|_| PathBuf::from(a));
    let b = fs::canonicalize(b).unwrap_or_else(|_| b.to_owned());
    a.to_string_lossy()
        .replace('/', "\\")
        .eq_ignore_ascii_case(&b.to_string_lossy().replace('/', "\\"))
}
fn handle(call: &Call, path: &std::path::Path, custom_config: bool) -> Result<Value, Value> {
    let store = Store::new(path.to_owned());
    match call.method.as_str() {
        "load" => Ok(data(store.load().map_err(|e| json!(e))?, path, runtime())),
        "library-list" | "library-save" | "library-rename" | "library-delete"
        | "library-import" | "library-export" | "library-apply" => {
            crate::library_bridge::handle(&call.method, &call.params, path)
        }
        "status" => Ok(runtime()),
        "update-status" => {
            serde_json::from_value::<Empty>(call.params.clone()).map_err(failure)?;
            Ok(json!(moon_win::installation::updates::status().map_err(failure)?))
        }
        "open-releases" => {
            serde_json::from_value::<Empty>(call.params.clone()).map_err(failure)?;
            moon_win::runtime::shell_execute(
                "https://github.com/hongymagic/moon/releases/latest",
                "",
            )
            .map_err(failure)?;
            Ok(Value::Null)
        }
        "start-moon" => {
            let _: Empty = serde_json::from_value(call.params.clone()).map_err(failure)?;
            start_window_manager(custom_config.then_some(path)).map_err(failure)?;
            Ok(Value::Null)
        }
        "startup-status" => {
            let _: Empty = serde_json::from_value(call.params.clone()).map_err(failure)?;
            crate::launch_on_startup::status().map_err(failure)
        }
        "startup-set" => {
            #[derive(Deserialize)]
            #[serde(deny_unknown_fields)]
            struct Startup {
                enabled: bool,
            }
            let startup: Startup = serde_json::from_value(call.params.clone()).map_err(failure)?;
            crate::launch_on_startup::set(startup.enabled).map_err(failure)
        }
        "location-search" => {
            let search: crate::location::Search =
                serde_json::from_value(call.params.clone()).map_err(failure)?;
            crate::location::search(&search.query).map_err(failure)
        }
        "location-open-settings" => {
            let _: Empty = serde_json::from_value(call.params.clone()).map_err(failure)?;
            moon_win::runtime::shell_execute("ms-settings:privacy-location", "")
                .map_err(failure)?;
            Ok(Value::Null)
        }
        "location-attribution" => {
            #[derive(Deserialize)]
            #[serde(deny_unknown_fields)]
            struct Attribution {
                provider: String,
            }
            let attribution: Attribution =
                serde_json::from_value(call.params.clone()).map_err(failure)?;
            let url = match attribution.provider.as_str() {
                "open-meteo" => "https://open-meteo.com/en/licence",
                "geonames" => "https://www.geonames.org/",
                _ => return Err(failure("Unknown location data provider.")),
            };
            moon_win::runtime::shell_execute(url, "").map_err(failure)?;
            Ok(Value::Null)
        }
        "shortcuts" | "overview" => {
            ipc_request("query", json!({"query":call.method})).map_err(IpcError::reply)
        }
        "capture-workspace" => {
            #[derive(Deserialize)]
            #[serde(deny_unknown_fields)]
            struct Capture {
                workspace: String,
            }
            let capture: Capture = serde_json::from_value(call.params.clone()).map_err(failure)?;
            let desktop =
                ipc_request("query", json!({"query":"desktop"})).map_err(IpcError::reply)?;
            crate::capture::rows(desktop, &capture.workspace, |target| {
                use moon_win::{platform, runtime};
                let (id, pid, birth) = target.numbers().ok()?;
                let current = || {
                    platform::process_id(id) == pid
                        && runtime::process_matches(pid, birth).unwrap_or(false)
                };
                if !current() {
                    return None;
                }
                let file = platform::process_image_path(pid)?;
                (runtime::available_workspace_app(&file) && current()).then_some(file)
            })
            .map_err(failure)
        }
        "check-captured-apps" => {
            #[derive(Deserialize)]
            #[serde(deny_unknown_fields)]
            struct Check {
                apps: Vec<String>,
            }
            let check: Check = serde_json::from_value(call.params.clone()).map_err(failure)?;
            if check.apps.len() > 12 {
                return Err(failure("Choose at most 12 apps."));
            }
            Ok(json!(
                check
                    .apps
                    .iter()
                    .map(|app| moon_win::runtime::available_workspace_app(app))
                    .collect::<Vec<_>>()
            ))
        }
        "desktop" => {
            let mut desktop =
                ipc_request("query", json!({"query":"desktop"})).map_err(IpcError::reply)?;
            crate::previews::add_icons(&mut desktop);
            Ok(desktop)
        }
        "window-action" | "group-tabs" | "tile-drop" | "layout-undo" | "layout-redo"
        | "desktop-action" => {
            let request = crate::actions::request(&call.method, &call.params).map_err(failure)?;
            let reply = moon_win::ipc::request(&request).map_err(failure)?;
            if reply["ok"] != true {
                return Err(failure(
                    reply["error"].as_str().unwrap_or("Moon could not complete this action."),
                ));
            }
            Ok(reply["result"].clone())
        }
        "application-status" => {
            #[derive(Deserialize)]
            #[serde(deny_unknown_fields)]
            struct Check {
                expected_source: Option<String>,
            }
            let check: Check = serde_json::from_value(call.params.clone()).map_err(failure)?;
            let snapshot = store.load().map_err(|e| json!(e))?;
            if snapshot.source != check.expected_source {
                return Ok(
                    json!({"state":"changed","message":"The saved file changed in another editor. Reload to review it; your draft has not been overwritten."}),
                );
            }
            let state = runtime();
            if state["running"] != true {
                return Ok(
                    json!({"state":"unavailable","message":"Saved on this PC. Moon is not reachable; these settings will be read when it starts."}),
                );
            }
            if !state["stats"]["config_path"].as_str().is_some_and(|p| same_path(p, path)) {
                return Ok(
                    json!({"state":"other-config","message":"Saved on this PC. The running Moon is using a different configuration file."}),
                );
            }
            let expected = serde_json::to_value(&snapshot.config).map_err(failure)?;
            serde_json::to_value(crate::application::describe(
                &expected,
                ipc_request("query", json!({"query":"config"})).map_err(|e| e.to_string()),
                &state["stats"],
            ))
            .map_err(failure)
        }
        "save" => {
            #[derive(Deserialize)]
            #[serde(deny_unknown_fields)]
            struct Save {
                expected_source: Option<String>,
                edits: Vec<Edit>,
            }
            let save: Save = serde_json::from_value(call.params.clone()).map_err(failure)?;
            if save.edits.len() > 512 {
                return Err(failure("Too many changes in one save."));
            }
            let state = runtime();
            let same_configuration = state["stats"]["config_path"]
                .as_str()
                .is_some_and(|configured| same_path(configured, path));
            let snapshot = store
                .save(save.expected_source.as_deref(), &save.edits, |config| {
                    if same_configuration {
                        let monitors = moon_win::platform::monitors().map_err(|error| {
                            SettingsError::new(
                                ErrorCode::Io,
                                format!("Could not check the connected monitors: {error}"),
                                "Try saving again after the display configuration has settled.",
                            )
                        })?;
                        World::new(config.clone(), monitors).map_err(|error| {
                            SettingsError::new(
                                ErrorCode::Validation,
                                format!(
                                    "Moon cannot use this configuration on this desktop: {error}."
                                ),
                                "Review the workspace assignments and save again.",
                            )
                        })?;
                    }
                    Ok(())
                })
                .map_err(|error| json!(error))?;
            let message = if same_configuration {
                "Saved. Moon will read the changes automatically."
            } else if state["running"] == true {
                "Saved. The running Moon instance is using a different configuration."
            } else {
                "Saved. Your changes will apply when Moon starts."
            };
            Ok(json!({"data":data(snapshot,path,state),"message":message}))
        }
        "open-config" => {
            if !path.exists() {
                if let Some(parent) = path.parent() {
                    fs::create_dir_all(parent).map_err(failure)?;
                }
                use std::io::Write;
                match fs::OpenOptions::new().create_new(true).write(true).open(path) {
                    Ok(mut file) => file.write_all(b"config-version = 1\n").map_err(failure)?,
                    Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {}
                    Err(error) => return Err(failure(error)),
                }
            }
            moon_win::runtime::shell_execute("notepad.exe", &format!("\"{}\"", path.display()))
                .map_err(failure)?;
            Ok(Value::Null)
        }
        "open-reference" => {
            let folder = local_data()?.join("reference");
            fs::create_dir_all(&folder).map_err(failure)?;
            let reference = folder.join("configuration.md");
            fs::write(&reference, moon_core::config::reference_markdown()).map_err(failure)?;
            moon_win::runtime::shell_execute(
                "notepad.exe",
                &format!("\"{}\"", reference.display()),
            )
            .map_err(failure)?;
            Ok(Value::Null)
        }
        _ => Err(failure("This settings action is not supported.")),
    }
}
fn local_data() -> Result<PathBuf, Value> {
    std::env::var_os("LOCALAPPDATA")
        .map(|p| PathBuf::from(p).join("moon/settings"))
        .ok_or_else(|| failure("Windows did not provide a local application data folder."))
}
fn config_path(config: Option<PathBuf>) -> Result<PathBuf, String> {
    let path = match config {
        None => std::env::var_os("USERPROFILE")
            .map(|p| PathBuf::from(p).join(".config/moon/config.toml"))
            .ok_or("Windows did not provide a user profile folder.")?,
        Some(path) => path,
    };
    if path.is_absolute() {
        Ok(path)
    } else {
        Ok(std::env::current_dir().map_err(|e| e.to_string())?.join(path))
    }
}
fn trusted_url(url: &str) -> bool {
    url == ORIGIN || url == format!("{ORIGIN}/") || url == "moon://localhost/"
}

fn apply_material(window: &tao::window::Window) -> bool {
    let preferences = moon_win::surfaces::system_accessibility();
    let backdrop = if preferences.transparency_allowed { DWMSBT_MAINWINDOW } else { DWMSBT_NONE };
    let corner = DWMWCP_ROUND;
    let hwnd = HWND(window.hwnd() as *mut _);
    unsafe {
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_WINDOW_CORNER_PREFERENCE,
            (&corner as *const DWM_WINDOW_CORNER_PREFERENCE).cast(),
            std::mem::size_of_val(&corner) as u32,
        );
        if DwmSetWindowAttribute(
            hwnd,
            DWMWA_SYSTEMBACKDROP_TYPE,
            (&backdrop as *const DWM_SYSTEMBACKDROP_TYPE).cast(),
            std::mem::size_of_val(&backdrop) as u32,
        )
        .is_err()
        {
            return false;
        }
        let margin = if preferences.transparency_allowed { -1 } else { 0 };
        let margins = MARGINS {
            cxLeftWidth: margin,
            cxRightWidth: margin,
            cyTopHeight: margin,
            cyBottomHeight: margin,
        };
        DwmExtendFrameIntoClientArea(hwnd, &margins).is_ok() && preferences.transparency_allowed
    }
}

fn start_window_manager(config: Option<&std::path::Path>) -> Result<(), String> {
    use std::{os::windows::process::CommandExt, process::Command};
    use windows::Win32::Foundation::ERROR_ELEVATION_REQUIRED;
    let moon = std::env::current_exe().map_err(|e| e.to_string())?.with_file_name("moon.exe");
    let running = || -> Result<bool, String> {
        match moon_win::ipc::request_to(
            &json!({"version":1,"id":1,"method":"query","query":"stats"}),
            None,
            Some(&moon),
        ) {
            Ok(reply) if reply["ok"] == true => Ok(true),
            Ok(reply) => {
                Err(reply["error"].as_str().unwrap_or("Moon could not report its status.").into())
            }
            Err(error) => match IpcError::from(error) {
                IpcError::Stopped => Ok(false),
                IpcError::Failed(error) => Err(format!("Could not connect to Moon: {error}")),
            },
        }
    };
    if running()? {
        return Ok(());
    }
    let mut command = Command::new(&moon);
    command.args(["start", "--background"]);
    if let Some(path) = config {
        command.arg("--config").arg(path);
    }
    let detail = match command.creation_flags(0x0800_0000).output() {
        Ok(output) => String::from_utf8_lossy(&output.stderr).trim().to_owned(),
        Err(error) if error.raw_os_error() == Some(ERROR_ELEVATION_REQUIRED.0 as i32) => {
            let status = moon_win::runtime::start_companion_brokered(config)
                .and_then(|mut child| child.wait())
                .map_err(|e| format!("Windows could not start Moon: {e}"))?;
            if status.success() {
                String::new()
            } else {
                format!("The launcher returned {status}.")
            }
        }
        Err(error) => return Err(format!("Windows could not open {}: {error}", moon.display())),
    };
    if running()? {
        return Ok(());
    }
    Err(format!(
        "Moon could not start. Check %LOCALAPPDATA%\\moon\\moon.log for the latest error. {detail}"
    )
    .trim_end()
    .into())
}

fn build_interface(
    window: &tao::window::Window,
    context: &mut WebContext,
    proxy: EventLoopProxy<UserEvent>,
    page: &crate::startup::Page,
    launch_error: &Option<String>,
    mica: bool,
) -> Result<wry::WebView, String> {
    let page = serde_json::to_string(page.name()).map_err(|e| e.to_string())?;
    let launch_error = serde_json::to_string(launch_error).map_err(|e| e.to_string())?;
    WebViewBuilder::new_with_web_context(context)
        .with_background_color((0,0,0,0))
        .with_devtools(false)
        .with_browser_accelerator_keys(false)
        .with_initialization_script(format!("window.moonStartPage={page};window.moonStartError={launch_error};document.addEventListener('DOMContentLoaded',()=>document.documentElement.classList.toggle('mica',{mica}));"))
        .with_navigation_handler(|url| trusted_url(&url))
        .with_new_window_req_handler(|_,_| wry::NewWindowResponse::Deny)
        .with_download_started_handler(|_,_| false)
        .with_drag_drop_handler(|_| true)
        .with_custom_protocol("moon".into(), |_, request| {
            let (mime, body): (&str, &[u8]) = match request.uri().path() {
                "/" => ("text/html; charset=utf-8",include_bytes!("../../../apps/settings/dist/index.html")),
                "/styles.css" => ("text/css; charset=utf-8",include_bytes!("../../../apps/settings/dist/styles.css")),
                "/app.js" => ("text/javascript; charset=utf-8",include_bytes!("../../../apps/settings/dist/app.js")),
                "/moon-symbols.ttf" => ("font/ttf",include_bytes!("../../moon-win/assets/SymbolsNerdFont-Regular.ttf")),
                "/moon-bar.ttf" => ("font/ttf",include_bytes!("../../moon-win/assets/JetBrainsMonoNerdFont-Regular.ttf")),
                "/moon.svg" => ("image/svg+xml",include_bytes!("../../moon-win/assets/icons/moon.svg")),
                _ => return Response::builder().status(404).body(Vec::new().into()).unwrap(),
            };
            Response::builder().header("Content-Type",mime)
                .header("Content-Security-Policy","default-src 'none'; script-src 'self'; style-src 'self' 'unsafe-inline'; img-src 'self' data:; font-src 'self'; connect-src 'none'; frame-src 'none'; object-src 'none'; base-uri 'none'; form-action 'none'")
                .header("X-Content-Type-Options","nosniff").body(body.to_vec().into()).unwrap()
        })
        .with_ipc_handler(move |request| {
            if !trusted_url(&request.uri().to_string()) || request.body().len() > MAX_MESSAGE { return; }
            if let Ok(call) = serde_json::from_str::<Call>(request.body()) { let _ = proxy.send_event(UserEvent::Call(call)); }
        })
        .with_url("moon://localhost/")
        .build(window).map_err(|e|format!("Moon Settings could not open its interface. Check that Microsoft Edge WebView2 Runtime is installed.\n\n{e}\n\nRuntime help: https://developer.microsoft.com/microsoft-edge/webview2/"))
}

#[cfg(test)]
mod webview_test;

pub fn run() -> Result<(), String> {
    use crate::startup::{Launch, explorer_handoff};
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    let startup = Startup::parse(args.iter().cloned())?;
    if startup.launch == Launch::IfEnabled && !crate::launch_on_startup::machine_enabled()? {
        return Ok(());
    }
    // The desktop shell launches the two fixed post-install actions when Setup
    // itself started elevated. The receiver must still pass this token check.
    let token =
        moon_win::platform::token_capabilities(std::process::id()).map_err(|e| e.to_string())?;
    let _apartment = moon_win::platform::Apartment::new().map_err(|e| e.to_string())?;
    if token.elevated || token.ui_access || token.integrity_rid >= 0x3000 {
        let arguments = explorer_handoff(&args).ok_or(
            "Open Moon from the Start menu on a Windows desktop running with ordinary permissions.",
        )?;
        let file = std::env::current_exe().map_err(|e| e.to_string())?;
        let file = file.to_str().ok_or("Explorer could not read the Moon Settings path.")?;
        return moon_win::runtime::shell_execute(file, arguments).map_err(|e| {
            format!("Explorer could not open Moon. Open it from the Start menu. {e}")
        });
    }
    let config = moon_win::installation::selected_config(startup.config, "moon-settings.exe")?;
    let custom_config = config.is_some();
    let path = config_path(config)?;
    let launch_config = custom_config.then_some(path.as_path());
    let launch_error = match startup.launch {
        Launch::Settings => None,
        Launch::MoonAndSettings => start_window_manager(launch_config).err(),
        Launch::MoonOnly | Launch::IfEnabled => {
            return start_window_manager(launch_config);
        }
    };
    let loop_ = EventLoopBuilder::<UserEvent>::with_user_event().build();
    let window = WindowBuilder::new()
        .with_title("Moon Settings")
        // Reveal after the local page renders its initial settings or error.
        .with_visible(false)
        .with_transparent(false)
        // DWM's extended frame needs zero-valued pixels underneath it,
        // including newly exposed client pixels after a resize.
        .with_background_color((0, 0, 0, 0))
        .with_inner_size(LogicalSize::new(1000., 800.))
        .with_min_inner_size(LogicalSize::new(740., 540.))
        .with_window_icon(Icon::from_resource(101, None).ok())
        .with_taskbar_icon(Icon::from_resource(101, None).ok())
        .build(&loop_)
        .map_err(|e| e.to_string())?;
    let mica = apply_material(&window);
    let proxy = loop_.create_proxy();
    let material_observer = MaterialObserver::new(HWND(window.hwnd() as *mut _), proxy.clone())?;
    let reply_proxy = proxy.clone();
    let (sender, receiver) = mpsc::sync_channel::<Call>(8);
    thread::Builder::new()
        .name("moon-settings-files".into())
        .spawn(move || {
            let apartment = moon_win::platform::Apartment::new();
            for call in receiver {
                let result = match &apartment {
                    Ok(_) => handle(&call, &path, custom_config),
                    Err(error) => Err(failure(error)),
                };
                let reply = match result {
                    Ok(value) => json!({"id":call.id,"ok":true,"result":value}),
                    Err(error) => json!({"id":call.id,"ok":false,"error":error}),
                };
                if reply_proxy
                    .send_event(UserEvent::Reply { method: call.method, body: reply })
                    .is_err()
                {
                    break;
                }
            }
        })
        .map_err(|e| e.to_string())?;
    let directory = local_data().map_err(|e| e.to_string())?.join("WebView2");
    fs::create_dir_all(&directory).map_err(|e| e.to_string())?;
    let mut context = WebContext::new(Some(directory));
    let webview =
        build_interface(&window, &mut context, proxy, &startup.page, &launch_error, mica)?;
    let mut initialized = false;
    let mut previews = crate::previews::Previews::default();
    let mut shown = false;
    let mut location_pending = false;
    let mut updates = UpdateActions::default();
    let loop_proxy = loop_.create_proxy();
    let startup_deadline = Instant::now() + Duration::from_secs(30);
    loop_.run(move |event, _, flow| {
        // A failed script or WebView process must not leave an invisible host.
        // The frontend's bounded load request renders its own error before this.
        if !shown && matches!(event, Event::NewEvents(_)) && Instant::now() >= startup_deadline {
            show_error("Moon Settings could not finish opening. Close this message and try opening Settings again. Your saved settings have not changed.");
            *flow = ControlFlow::Exit;
            return;
        }
        *flow = if shown { ControlFlow::Wait } else { ControlFlow::WaitUntil(startup_deadline) };
        match event {
            Event::UserEvent(UserEvent::MaterialChanged) => {
                previews.clear();
                material_observer.pending.set(false);
                let mica = apply_material(&window);
                let _ = webview.evaluate_script(&format!("document.documentElement.classList.toggle('mica',{mica});window.moonPreviewChanged?.()"));
            }
            Event::WindowEvent { event: WindowEvent::Focused(true), .. } => {
                let mica = apply_material(&window);
                let _ = webview.evaluate_script(&format!("document.documentElement.classList.toggle('mica',{mica});window.moonActivated?.()"));
            }
            Event::WindowEvent { event: WindowEvent::Focused(false), .. } => { previews.clear(); }
            Event::WindowEvent { event: WindowEvent::ThemeChanged(_), .. } => {
                let mica = apply_material(&window);
                let _ = webview.evaluate_script(&format!("document.documentElement.classList.toggle('mica',{mica})"));
            }
            Event::WindowEvent { event: WindowEvent::CloseRequested, .. } => {
                if initialized { let _ = webview.evaluate_script("window.moonCloseRequested()"); }
                else { *flow = ControlFlow::Exit; }
            }
            Event::UserEvent(UserEvent::Call(call)) => {
                initialized = true;
                if call.method == "ready" {
                    if !shown {
                        shown = true;
                        *flow = ControlFlow::Wait;
                        window.set_visible(true);
                        window.set_focus();
                    }
                }
                else if call.method == "close" { *flow = ControlFlow::Exit; }
                else if matches!(call.method.as_str(), "library-import-file" | "library-export-file" | "pick-workspace-app") {
                    previews.clear();
                    let hwnd = HWND(window.hwnd() as *mut _);
                    let result = if call.method == "pick-workspace-app" {
                        #[derive(Deserialize)]
                        #[serde(deny_unknown_fields)]
                        struct Pick {}
                        serde_json::from_value::<Pick>(call.params).map_err(|e| e.to_string()).and_then(|_| {
                            crate::library_files::pick_workspace_app(hwnd).map(|path| json!(path))
                        })
                    } else if call.method == "library-import-file" {
                        #[derive(Deserialize)]
                        #[serde(deny_unknown_fields)]
                        struct Import {}
                        serde_json::from_value::<Import>(call.params).map_err(|e| e.to_string()).and_then(|_| {
                            crate::library_files::import_file(hwnd)
                                .map(|document| document.map_or(Value::Null, |document| json!({"document":document})))
                        })
                    } else {
                        #[derive(Deserialize)]
                        #[serde(deny_unknown_fields)]
                        struct Export { suggested_name: String, document: String }
                        serde_json::from_value::<Export>(call.params).map_err(|e| e.to_string()).and_then(|export| {
                            crate::library_files::export_file(hwnd, &export.suggested_name, &export.document)
                                .map(|saved| json!({"saved":saved}))
                        })
                    };
                    let reply = match result {
                        Ok(result) => json!({"id":call.id,"ok":true,"result":result}),
                        Err(error) => json!({"id":call.id,"ok":false,"error":failure(error)}),
                    };
                    let _ = webview.evaluate_script(&format!("window.moonReceive({reply});window.moonPreviewChanged?.()"));
                }
                else if matches!(call.method.as_str(), "update-check" | "update-install") {
                    // Downloads and Setup must not block saving drafts on the file worker.
                    let id = call.id;
                    let active = unsafe { GetForegroundWindow() } == HWND(window.hwnd() as *mut _);
                    let result = updates.validate(&call, active).and_then(|_| {
                        let reply_proxy = loop_proxy.clone();
                        thread::Builder::new().name("moon-settings-update".into()).spawn(move || {
                            let result = if call.method == "update-install" {
                                moon_win::installation::updates::install()
                            } else {
                                moon_win::installation::updates::check()
                            };
                            let body = match result {
                                Ok(value) => json!({"id":id,"ok":true,"result":value}),
                                Err(error) => json!({"id":id,"ok":false,"error":failure(error)}),
                            };
                            let _ = reply_proxy.send_event(UserEvent::Reply { method: call.method, body });
                        }).map_err(|e| e.to_string())
                    });
                    match result {
                        Ok(_) => updates.pending = true,
                        Err(error) => {
                            let reply = json!({"id":id,"ok":false,"error":failure(error)});
                            let _ = webview.evaluate_script(&format!("window.moonReceive({reply})"));
                        }
                    }
                }
                else if call.method == "location-current" {
                    let valid = serde_json::from_value::<Empty>(call.params).map_err(|e| e.to_string());
                    let active = unsafe { GetForegroundWindow() } == HWND(window.hwnd() as *mut _);
                    let id = call.id;
                    let result = valid.and_then(|_| {
                        if location_pending { return Err("A location request is already in progress.".into()); }
                        if !active { return Err("Bring Moon Settings to the front before requesting location.".into()); }
                        let reply_proxy = loop_proxy.clone();
                        crate::location::current(move |result| {
                            let body = match result {
                                Ok(value) => json!({"id":id,"ok":true,"result":value}),
                                Err(error) => json!({"id":id,"ok":false,"error":failure(error)}),
                            };
                            let _ = reply_proxy.send_event(UserEvent::Reply { method: "location-current".into(), body });
                        })
                    });
                    match result {
                        Ok(()) => location_pending = true,
                        Err(error) => {
                            let reply = json!({"id":id,"ok":false,"error":failure(error)});
                            let _ = webview.evaluate_script(&format!("window.moonReceive({reply})"));
                        }
                    }
                }
                else if call.method == "previews" {
                    let result = serde_json::from_value::<crate::preview_layout::Request>(call.params)
                        .map_err(|e| e.to_string())
                        .and_then(|request| {
                            let size = window.inner_size();
                            let hwnd = HWND(window.hwnd() as *mut _);
                            let active = unsafe { GetForegroundWindow() } == hwnd
                                && moon_win::platform::input_desktop_available().unwrap_or(false);
                            previews.update(request, hwnd, window.scale_factor(), (size.width, size.height), active)
                        });
                    let reply = match result {
                        Ok(result) => json!({"id":call.id,"ok":true,"result":result}),
                        Err(error) => { previews.clear(); json!({"id":call.id,"ok":false,"error":failure(error)}) },
                    };
                    let _ = webview.evaluate_script(&format!("window.moonReceive({reply})"));
                }
                else if call.method == "clipboard-copy" {
                    #[derive(Deserialize)]
                    #[serde(deny_unknown_fields)]
                    struct Copy { text: String }
                    let result = serde_json::from_value::<Copy>(call.params).map_err(|e| e.to_string())
                        .and_then(|copy| crate::clipboard::copy(HWND(window.hwnd() as *mut _), &copy.text));
                    let reply = match result {
                        Ok(()) => json!({"id":call.id,"ok":true,"result":null}),
                        Err(error) => json!({"id":call.id,"ok":false,"error":failure(error)}),
                    };
                    let _ = webview.evaluate_script(&format!("window.moonReceive({reply})"));
                }
                else if let Err(error) = sender.try_send(call) {
                    let (mpsc::TrySendError::Full(call) | mpsc::TrySendError::Disconnected(call)) = error;
                    let reply = json!({"id":call.id,"ok":false,"error":{"message":"Moon is busy. Wait a moment and try again."}});
                    let _ = webview.evaluate_script(&format!("window.moonReceive({reply})"));
                }
            }
            Event::UserEvent(UserEvent::Reply { method, body }) => {
                if method == "location-current" { location_pending = false; }
                if matches!(method.as_str(), "update-check" | "update-install") { updates.complete(&method, &body); }
                if method == "desktop" {
                    if body["ok"] == true { previews.accept_catalog(&body["result"]); }
                    else { previews.clear(); }
                }
                let _ = webview.evaluate_script(&format!("window.moonReceive({body})"));
            }
            _ => {}
        }
    });
}
pub fn show_error(error: &str) {
    let title = moon_win::platform::wide("Moon Settings");
    let text = moon_win::platform::wide(error);
    unsafe {
        MessageBoxW(None, PCWSTR(text.as_ptr()), PCWSTR(title.as_ptr()), MB_OK | MB_ICONERROR);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::Win32::Foundation::{ERROR_ACCESS_DENIED, ERROR_FILE_NOT_FOUND, ERROR_PIPE_BUSY};

    #[test]
    fn update_actions_reject_webview_paths_and_urls() {
        for method in ["update-status", "open-releases"] {
            let call = Call { id: 1, method: method.into(), params: json!({"url":"file:///test"}) };
            assert!(handle(&call, std::path::Path::new("fixture.toml"), false).is_err());
        }
    }

    #[test]
    fn install_requires_a_verified_offer_an_active_window_and_no_arguments() {
        let mut updates = UpdateActions::default();
        let mut install = Call { id: 1, method: "update-install".into(), params: json!({}) };
        assert!(updates.validate(&install, true).is_err());
        for result in ["held", "current", "busy", "installed", "", "unexpected"] {
            updates.complete("update-check", &json!({"ok":true,"result":result}));
            assert!(updates.validate(&install, true).is_err());
        }
        updates.complete("update-check", &json!({"ok":true,"result":"2027.01.02-0"}));
        assert!(updates.validate(&install, false).is_err());
        assert!(updates.validate(&install, true).is_ok());
        updates.pending = true;
        assert!(updates.validate(&install, true).is_err());
        updates.pending = false;
        for method in ["update-check", "update-install"] {
            install.method = method.into();
            for name in ["path", "url", "version", "args", "task"] {
                install.params = json!({ (name): "untrusted" });
                assert!(updates.validate(&install, true).is_err());
            }
        }
        updates.complete("update-install", &json!({"ok":true,"result":"installed"}));
        install.params = json!({});
        assert!(updates.validate(&install, true).is_err());
    }

    #[test]
    fn only_a_missing_pipe_offers_to_start_the_daemon() {
        let reply = |error: windows::Win32::Foundation::WIN32_ERROR| {
            IpcError::from(windows::core::Error::from_hresult(error.to_hresult())).reply()
        };
        assert_eq!(reply(ERROR_FILE_NOT_FOUND)["code"], "stopped");
        for error in [ERROR_ACCESS_DENIED, ERROR_PIPE_BUSY] {
            assert!(reply(error).get("code").is_none());
            assert!(reply(error)["message"].as_str().is_some_and(|text| !text.is_empty()));
        }
    }
}
