//! Typed local launch options. A page is data, never a navigable URL or script.
use std::{ffi::OsString, path::PathBuf};

#[derive(Debug, Default, PartialEq, Eq)]
pub struct Startup {
    pub config: Option<PathBuf>,
    pub page: Page,
    pub launch: Launch,
}

#[derive(Debug, Default, PartialEq, Eq)]
pub enum Launch {
    #[default]
    Settings,
    MoonAndSettings,
    MoonOnly,
    IfEnabled,
}

#[derive(Debug, Default, PartialEq, Eq)]
pub enum Page {
    #[default]
    General,
    Overview,
    Shortcuts,
}
impl Page {
    pub fn name(&self) -> &'static str {
        match self {
            Self::General => "General",
            Self::Overview => "Overview",
            Self::Shortcuts => "Shortcuts",
        }
    }
}
/// Only the installer's two fixed actions can move to Explorer. The receiving
/// process rechecks its token; these private arguments cannot be forwarded again.
pub fn explorer_handoff(args: &[OsString]) -> Option<&'static str> {
    let [argument] = args else { return None };
    match argument.to_str()? {
        "--open-moon" => Some("--explorer-open-moon"),
        "--start-moon" => Some("--explorer-start-moon"),
        _ => None,
    }
}
impl Startup {
    pub fn parse(args: impl IntoIterator<Item = OsString>) -> Result<Self, String> {
        let mut startup = Self::default();
        let mut page_seen = false;
        let mut args = args.into_iter().peekable();
        let standalone = match args.peek().and_then(|arg| arg.to_str()) {
            Some("--startup-if-enabled") => Some(Launch::IfEnabled),
            Some("--explorer-open-moon") => Some(Launch::MoonAndSettings),
            Some("--explorer-start-moon") => Some(Launch::MoonOnly),
            _ => None,
        };
        if let Some(launch) = standalone {
            args.next();
            if args.next().is_some() {
                return Err("This launch mode does not take other options.".into());
            }
            return Ok(Self { launch, ..startup });
        }
        while let Some(argument) = args.next() {
            match argument.to_str() {
                Some("--open-moon") if startup.launch == Launch::Settings => {
                    startup.launch = Launch::MoonAndSettings;
                }
                Some("--start-moon") if startup.launch == Launch::Settings => {
                    startup.launch = Launch::MoonOnly;
                }
                Some("--config") if startup.config.is_none() => {
                    let path = args.next().ok_or("--config needs a file path.")?;
                    if path.is_empty() {
                        return Err("--config needs a file path.".into());
                    }
                    startup.config = Some(PathBuf::from(path));
                }
                Some("--page") if !page_seen => {
                    startup.page = match args.next().as_deref().and_then(|value| value.to_str()) {
                        Some("general") => Page::General,
                        Some("overview") => Page::Overview,
                        Some("shortcuts") => Page::Shortcuts,
                        _ => return Err("--page must be general, overview or shortcuts.".into()),
                    };
                    page_seen = true;
                }
                _ => {
                    return Err(
                        "Use --config <file>, --page general|overview|shortcuts, and at most one launch option (--open-moon or --start-moon)."
                            .into(),
                    );
                }
            }
        }
        Ok(startup)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(args: &[&str]) -> Result<Startup, String> {
        Startup::parse(args.iter().map(OsString::from))
    }

    #[test]
    fn default_and_shortcuts_launch_preserve_paths_in_either_order() {
        assert_eq!(parse(&[]).unwrap(), Startup::default());
        for args in [
            ["--config", "配置 with spaces.toml", "--page", "shortcuts"],
            ["--page", "shortcuts", "--config", "配置 with spaces.toml"],
        ] {
            let startup = parse(&args).unwrap();
            assert_eq!(startup.config, Some(PathBuf::from("配置 with spaces.toml")));
            assert_eq!(startup.page.name(), "Shortcuts");
        }
        assert_eq!(parse(&["--page", "general"]).unwrap().page.name(), "General");
        assert_eq!(parse(&["--page", "overview"]).unwrap().page.name(), "Overview");
    }

    #[test]
    fn installer_handoff_preserves_the_action_and_can_run_only_once() {
        for (original, mode) in
            [("--open-moon", Launch::MoonAndSettings), ("--start-moon", Launch::MoonOnly)]
        {
            let forwarded = explorer_handoff(&[original.into()]).unwrap();
            assert_eq!(parse(&[forwarded]).unwrap().launch, mode);
            assert_eq!(explorer_handoff(&[forwarded.into()]), None);
            assert!(parse(&[forwarded, "--config", "another.toml"]).is_err());
        }
        for arguments in [
            vec![],
            vec!["--startup-if-enabled"],
            vec!["--open-moon", "--config", "another.toml"],
            vec!["--page", "general", "--open-moon"],
        ] {
            let args = arguments.into_iter().map(OsString::from).collect::<Vec<_>>();
            assert_eq!(explorer_handoff(&args), None);
        }
    }

    #[test]
    fn launch_rejects_unknown_duplicate_or_incomplete_options() {
        assert_eq!(parse(&["--open-moon"]).unwrap().launch, Launch::MoonAndSettings);
        assert_eq!(parse(&["--start-moon"]).unwrap().launch, Launch::MoonOnly);
        assert_eq!(parse(&["--startup-if-enabled"]).unwrap().launch, Launch::IfEnabled);
        for args in [
            vec!["--start-moon", "--open-moon"],
            vec!["--startup-if-enabled", "--config", "other"],
            vec!["--open-moon", "--startup-if-enabled"],
            vec!["--page"],
            vec!["--config"],
            vec!["--config", ""],
            vec!["--page", "https://example.com"],
            vec!["--page", "shortcuts", "--page", "general"],
            vec!["--config", "one", "--config", "two"],
            vec!["--unknown"],
        ] {
            assert!(parse(&args).is_err(), "accepted {args:?}");
        }
    }
}
