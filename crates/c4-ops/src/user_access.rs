//! Who may do what on the navigators: the Access agent (access code, locked menus), the
//! Identity agent's users, the UI Configuration agent's favorites resets, and a touch screen's
//! own UI settings (default user, return home, screen saver). Each change is one or more agent
//! or device commands, as Composer sends them.
//!
//! Most weren't seen working on a controller: the Access agent isn't in the Virtual Director's
//! project, it lists no Identity users, and the touch screen settings need a touch screen. The
//! favorites commands were accepted by the Virtual Director, which keeps no favorites to change.
//! All of them go through the normal approval like any change.
//!
//! Codes and passwords are taken but never serialized or described.
//!
//! Protocol only: no project model, no app types.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

pub use crate::intercom::Command;

/// The Identity agent's name for the main user, which Composer shows as "default".
pub const PRIMARY_USER: &str = "primaryuser";

fn tf(v: bool) -> String {
    if v { "True" } else { "False" }.into()
}

/// How a navigator treats one feature: open, behind the access code, or not shown.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub enum FeatureMode {
    Unlocked,
    Locked,
    /// Not shown at all; not every feature can be hidden.
    Hidden,
}

impl FeatureMode {
    pub fn wire(self) -> &'static str {
        match self {
            Self::Unlocked => "Unlocked",
            Self::Locked => "Locked",
            Self::Hidden => "Hidden",
        }
    }
}

/// The Access agent's features (as `QUERY_CURRENT_SETTINGS` names them) and whether each can
/// be hidden as well as locked. Each is set with `SET_<FEATURE>`.
pub const FEATURES: [(&str, bool); 18] = [
    ("experience_menu", false),
    ("control4_home", false),
    ("back_button", false),
    ("intercom", false),
    ("settings", false),
    ("favorites", true),
    ("room_selector", true),
    ("all_option", true),
    ("routines", true),
    ("home_screen_x4", true),
    ("session_icon", true),
    ("media_sharing", true),
    ("equalizer", true),
    ("mixers", true),
    ("edit_lighting_scenes", true),
    ("thermostat_schedule", true),
    ("thermostat_presets", true),
    ("lock_screen", true),
];

/// One Access agent change, for `user` (default the main user; others are the Identity agent's
/// local users).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "setting", rename_all = "snake_case")]
pub enum AccessChange {
    /// Whether the access code is asked for at all.
    Active { on: bool },
    /// Show dots instead of digits while the code is typed.
    HideDigits { on: bool },
    /// The access code (digits). Never shown or returned once given.
    Code {
        #[serde(default, skip_serializing)]
        code: String,
    },
    /// How long the lock screen waits, as the agent stores it.
    LockTimeout { value: u32 },
    /// Lock, unlock or hide one feature (`FEATURES`).
    Feature { feature: String, mode: FeatureMode },
}

impl AccessChange {
    pub fn validate(&self) -> Result<(), String> {
        match self {
            Self::Code { code } => {
                if code.is_empty() || !code.chars().all(|c| c.is_ascii_digit()) {
                    return Err("an access code is digits".into());
                }
                Ok(())
            }
            Self::Feature { feature, mode } => {
                let f = feature.trim().to_ascii_lowercase();
                let Some((_, hideable)) = FEATURES.iter().find(|(n, _)| *n == f) else {
                    let names: Vec<&str> = FEATURES.iter().map(|(n, _)| *n).collect();
                    return Err(format!(
                        "the Access agent has no feature “{feature}” (it has {})",
                        names.join(", ")
                    ));
                };
                if *mode == FeatureMode::Hidden && !hideable {
                    return Err(format!("{f} can be locked or unlocked, not hidden"));
                }
                Ok(())
            }
            _ => Ok(()),
        }
    }

    pub fn describe(&self, user: &str) -> String {
        let who = if user == PRIMARY_USER {
            String::new()
        } else {
            format!(" for {user}")
        };
        match self {
            Self::Active { on } => format!(
                "Turn the navigator access code {}{who}",
                if *on { "on" } else { "off" }
            ),
            Self::HideDigits { on } => format!(
                "{} the access code's digits while typed{who}",
                if *on { "Hide" } else { "Show" }
            ),
            Self::Code { .. } => format!("Change the navigator access code{who}"),
            Self::LockTimeout { value } => format!("Set the lock screen timeout to {value}{who}"),
            Self::Feature { feature, mode } => format!(
                "Set {} to {}{who}",
                feature.trim().replace('_', " "),
                mode.wire().to_lowercase()
            ),
        }
    }

    /// Composer's commands: every one carries `username`; the feature modes and lock timeout
    /// take `Value` (capital V).
    pub fn commands(&self, user: &str) -> Vec<Command> {
        let u = ("username", "STRING", user.to_string());
        let one = |name: &'static str, p: (&'static str, &'static str, String)| {
            vec![Command {
                name,
                params: vec![u.clone(), p],
            }]
        };
        match self {
            Self::Active { on } => one("SET_IS_ACTIVE", ("is_active", "STRING", tf(*on))),
            Self::HideDigits { on } => one("SET_HIDE_DIGITS", ("hide", "STRING", tf(*on))),
            Self::Code { code } => one("SET_ACCESS_CODE", ("code", "STRING", code.clone())),
            Self::LockTimeout { value } => one(
                "SET_LOCK_SCREEN_TIMEOUT",
                ("Value", "STRING", value.to_string()),
            ),
            Self::Feature { feature, mode } => {
                let f = feature.trim().to_ascii_lowercase();
                // Only names from FEATURES pass `validate`, so the leak is bounded.
                let name: &'static str = FEATURES
                    .iter()
                    .find(|(n, _)| *n == f)
                    .map(|(n, _)| setter(n))
                    .unwrap_or("SET_UNKNOWN");
                one(name, ("Value", "STRING", mode.wire().into()))
            }
        }
    }
}

/// `SET_<FEATURE>` for a feature in [`FEATURES`].
fn setter(feature: &str) -> &'static str {
    match feature {
        "experience_menu" => "SET_EXPERIENCE_MENU",
        "control4_home" => "SET_CONTROL4_HOME",
        "back_button" => "SET_BACK_BUTTON",
        "intercom" => "SET_INTERCOM",
        "settings" => "SET_SETTINGS",
        "favorites" => "SET_FAVORITES",
        "room_selector" => "SET_ROOM_SELECTOR",
        "all_option" => "SET_ALL_OPTION",
        "routines" => "SET_ROUTINES",
        "home_screen_x4" => "SET_HOME_SCREEN_X4",
        "session_icon" => "SET_SESSION_ICON",
        "media_sharing" => "SET_MEDIA_SHARING",
        "equalizer" => "SET_EQUALIZER",
        "mixers" => "SET_MIXERS",
        "edit_lighting_scenes" => "SET_EDIT_LIGHTING_SCENES",
        "thermostat_schedule" => "SET_THERMOSTAT_SCHEDULE",
        "thermostat_presets" => "SET_THERMOSTAT_PRESETS",
        "lock_screen" => "SET_LOCK_SCREEN",
        _ => "SET_UNKNOWN",
    }
}

/// Serde default for a change's user: the main user.
pub fn default_user() -> String {
    PRIMARY_USER.into()
}

// ---- Identity users --------------------------------------------------------------------------------

/// A user as the Identity agent lists them (`GET_USERS`). No password is ever in that list.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct User {
    pub username: String,
    pub display_name: String,
    /// 0 portal, 1 stock, 2 local (only local users are managed here).
    pub kind: u32,
}

pub fn parse_users(xml: &str) -> Vec<User> {
    let Ok(d) = roxmltree::Document::parse(xml) else {
        return vec![];
    };
    let t = |n: roxmltree::Node<'_, '_>, tag: &str| {
        n.children()
            .find(|c| c.has_tag_name(tag))
            .and_then(|c| c.text())
            .unwrap_or_default()
            .trim()
            .to_string()
    };
    d.descendants()
        .filter(|n| n.has_tag_name("user"))
        .map(|n| User {
            username: t(n, "username"),
            display_name: t(n, "display_name"),
            kind: t(n, "type").parse().unwrap_or(0),
        })
        .filter(|u| !u.username.is_empty())
        .collect()
}

/// A change to the Identity agent's local users (the people who sign in to navigators and the
/// app on this controller).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum IdentityChange {
    /// Add a local user. Never shown or returned once given: the password.
    AddUser {
        username: String,
        #[serde(default, skip_serializing)]
        password: String,
    },
    SetPassword {
        username: String,
        #[serde(default, skip_serializing)]
        password: String,
    },
    RemoveUser {
        username: String,
    },
    /// Clear the user's saved preferences (per user and per room).
    ClearPreferences {
        username: String,
    },
    /// Clear the user's navigator favorites in every room.
    ClearFavorites {
        username: String,
    },
}

/// Composer's rules for a new password: at least 8 characters with a lower-case letter, an
/// upper-case letter, a digit and a symbol.
pub fn password_problem(pw: &str) -> Option<&'static str> {
    const SYMBOLS: &str = "!@#$%^&*()_+=[{]};:<>|./?,-";
    if pw.chars().count() < 8 {
        return Some("a password has at least 8 characters");
    }
    if !pw.chars().any(|c| c.is_ascii_lowercase()) || !pw.chars().any(|c| c.is_ascii_uppercase()) {
        return Some("a password has a lower-case and an upper-case letter");
    }
    if !pw.chars().any(|c| c.is_ascii_digit()) {
        return Some("a password has a digit");
    }
    if !pw.chars().any(|c| SYMBOLS.contains(c)) {
        return Some("a password has one of !@#$%^&*()_+=[{]};:<>|./?,-");
    }
    None
}

impl IdentityChange {
    pub fn username(&self) -> &str {
        match self {
            Self::AddUser { username, .. }
            | Self::SetPassword { username, .. }
            | Self::RemoveUser { username }
            | Self::ClearPreferences { username }
            | Self::ClearFavorites { username } => username.trim(),
        }
    }

    pub fn validate(&self) -> Result<(), String> {
        let u = self.username();
        if u.is_empty() {
            return Err("give the user's name".into());
        }
        if u.chars().count() > 30 {
            return Err(format!(
                "a user name is at most 30 characters (“{u}” has {})",
                u.chars().count()
            ));
        }
        match self {
            Self::AddUser { password, .. } | Self::SetPassword { password, .. } => {
                password_problem(password).map_or(Ok(()), |p| Err(p.into()))
            }
            Self::RemoveUser { .. } if u == PRIMARY_USER => {
                Err("the main user can't be removed".into())
            }
            _ => Ok(()),
        }
    }

    pub fn describe(&self) -> String {
        let u = self.username();
        match self {
            Self::AddUser { .. } => format!("Add user “{u}”"),
            Self::SetPassword { .. } => format!("Change the password of user “{u}”"),
            Self::RemoveUser { .. } => format!("Remove user “{u}”"),
            Self::ClearPreferences { .. } => format!("Clear the saved preferences of user “{u}”"),
            Self::ClearFavorites { .. } => format!("Clear the navigator favorites of user “{u}”"),
        }
    }

    /// Composer's commands; every param is upper-case.
    pub fn commands(&self) -> Vec<Command> {
        let u = ("USERNAME", "STRING", self.username().to_string());
        match self {
            Self::AddUser { password, .. } => vec![Command {
                name: "ADD_USER",
                params: vec![u, ("PASSWORD", "STRING", password.clone())],
            }],
            Self::SetPassword { password, .. } => vec![Command {
                name: "UPDATE_USER",
                params: vec![u, ("PASSWORD", "STRING", password.clone())],
            }],
            Self::RemoveUser { .. } => vec![Command {
                name: "REMOVE_USER",
                params: vec![u],
            }],
            // Sent as a pair, as Composer does.
            Self::ClearPreferences { .. } => vec![
                Command {
                    name: "CLEAR_USER_PREFERENCES",
                    params: vec![u.clone()],
                },
                Command {
                    name: "CLEAR_LOCATION_PREFERENCES",
                    params: vec![u],
                },
            ],
            Self::ClearFavorites { .. } => vec![Command {
                name: "CLEAR_LOCATION_FAVORITES",
                params: vec![u],
            }],
        }
    }
}

// ---- Favorites (UI Configuration agent) -------------------------------------------------------------

/// The UI Configuration agent's driver file.
pub const UI_CONFIGURATION_DRIVER: &str = "control4_agent_uiconfiguration.c4i";

/// The experiences `UPDATE_FAVORITES` can add as favorites, as its `FILTER` names them.
pub const FAVORITE_EXPERIENCES: [&str; 12] = [
    "custom_buttons",
    "services",
    "history",
    "goodnight",
    "wakeup",
    "intercom",
    "security",
    "comfort",
    "shades",
    "lights",
    "listen",
    "watch",
];

/// A change to every room's favorites, sent to the UI Configuration agent. Neither touches one
/// room's list on its own: Composer has no such edit.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum FavoritesChange {
    /// Add experience favorites (Watch, Lights…) to every room they apply to. An empty
    /// `experiences` adds all of them.
    AddExperiences {
        #[serde(default)]
        experiences: Vec<String>,
    },
    /// Clear every user's favorites and put each room's navigator icons back to its defaults.
    /// Can't be undone.
    Reset,
}

impl FavoritesChange {
    pub fn validate(&self) -> Result<(), String> {
        if let Self::AddExperiences { experiences } = self {
            if let Some(bad) = experiences
                .iter()
                .find(|e| !FAVORITE_EXPERIENCES.contains(&e.trim()))
            {
                return Err(format!(
                    "“{bad}” isn't an experience favorite (one of {})",
                    FAVORITE_EXPERIENCES.join(", ")
                ));
            }
        }
        Ok(())
    }

    /// `experiences` trimmed, each once, in the agent's order.
    fn filter(experiences: &[String]) -> Vec<&'static str> {
        FAVORITE_EXPERIENCES
            .iter()
            .copied()
            .filter(|k| experiences.iter().any(|e| e.trim() == *k))
            .collect()
    }

    pub fn describe(&self) -> String {
        match self {
            Self::AddExperiences { experiences } if experiences.is_empty() => {
                "Add every experience favorite to the rooms they apply to".into()
            }
            Self::AddExperiences { experiences } => {
                format!(
                    "Add experience favorites ({}) to the rooms they apply to",
                    Self::filter(experiences).join(", ").replace('_', " ")
                )
            }
            Self::Reset => {
                "Reset every user's favorites to each room's defaults (can't be undone)".into()
            }
        }
    }

    /// Composer's command: `FILTER` is a comma list with no spaces, left out for all of them.
    pub fn command(&self) -> Command {
        match self {
            Self::AddExperiences { experiences } if experiences.is_empty() => Command {
                name: "UPDATE_FAVORITES",
                params: vec![],
            },
            Self::AddExperiences { experiences } => Command {
                name: "UPDATE_FAVORITES",
                params: vec![("FILTER", "STRING", Self::filter(experiences).join(","))],
            },
            Self::Reset => Command {
                name: "RESET_FAVORITES",
                params: vec![],
            },
        }
    }
}

// ---- A touch screen's UI settings ---------------------------------------------------------------------

/// Return-home timeouts a touch screen takes, seconds (0 = never).
pub const RETURN_HOME: [u32; 10] = [0, 60, 120, 180, 300, 600, 900, 1200, 1500, 1800];
/// Screen saver start delays a touch screen takes, seconds.
pub const SCREENSAVER_START: [u32; 14] = [
    15, 30, 45, 60, 120, 180, 300, 600, 900, 1200, 1500, 1800, 2700, 3600,
];
/// Screen saver modes.
pub const SCREENSAVER_MODES: [&str; 6] =
    ["none", "blank", "dateandtime", "media", "photos", "custom"];

/// One of a touch screen's own UI settings, sent to its navigator (`uidevice.c4i`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "setting", rename_all = "snake_case")]
pub enum TouchScreenSetting {
    /// Who the screen is signed in as: `primaryuser` (default) or an Identity agent user.
    DefaultUser { username: String },
    /// Seconds idle before it goes back to its home screen: 0 (never), 60, 120, 180, 300, 600, 900, 1200, 1500 or 1800.
    ReturnHomeTimeout { seconds: u32 },
    /// none, blank, dateandtime, media, photos or custom.
    ScreensaverMode { mode: String },
    /// Seconds idle before the screen saver: 15, 30, 45, 60, 120, 180, 300, 600, 900, 1200, 1500, 1800, 2700 or 3600.
    ScreensaverStartTime { seconds: u32 },
}

impl TouchScreenSetting {
    pub fn validate(&self) -> Result<(), String> {
        let list = |v: &[u32]| v.iter().map(u32::to_string).collect::<Vec<_>>().join(", ");
        match self {
            Self::DefaultUser { username } if username.trim().is_empty() => {
                Err("give a user name (primaryuser for the default)".into())
            }
            Self::ReturnHomeTimeout { seconds } if !RETURN_HOME.contains(seconds) => Err(format!(
                "return home takes {} seconds (got {seconds})",
                list(&RETURN_HOME)
            )),
            Self::ScreensaverStartTime { seconds } if !SCREENSAVER_START.contains(seconds) => {
                Err(format!(
                    "the screen saver starts after {} seconds (got {seconds})",
                    list(&SCREENSAVER_START)
                ))
            }
            Self::ScreensaverMode { mode } if !SCREENSAVER_MODES.contains(&mode.trim()) => {
                Err(format!(
                    "the screen saver mode is one of {} (got “{mode}”)",
                    SCREENSAVER_MODES.join(", ")
                ))
            }
            _ => Ok(()),
        }
    }

    pub fn describe(&self) -> String {
        match self {
            Self::DefaultUser { username } if username.trim() == PRIMARY_USER => {
                "sign in as the default user".into()
            }
            Self::DefaultUser { username } => format!("sign in as “{}”", username.trim()),
            Self::ReturnHomeTimeout { seconds: 0 } => {
                "never return to the home screen by itself".into()
            }
            Self::ReturnHomeTimeout { seconds } => {
                format!("return to the home screen after {seconds} s idle")
            }
            Self::ScreensaverMode { mode } => format!("use the {} screen saver", mode.trim()),
            Self::ScreensaverStartTime { seconds } => {
                format!("start the screen saver after {seconds} s idle")
            }
        }
    }

    /// The command for the screen's navigator; every param is a string.
    pub fn command(&self) -> Command {
        match self {
            Self::DefaultUser { username } => Command {
                name: "SET_DEFAULT_UI_USER",
                params: vec![("USERNAME", "STRING", username.trim().into())],
            },
            Self::ReturnHomeTimeout { seconds } => Command {
                name: "SET_RETURN_HOME_TIMEOUT",
                params: vec![("TIME", "STRING", seconds.to_string())],
            },
            Self::ScreensaverMode { mode } => Command {
                name: "SET_SCREENSAVER_MODE",
                params: vec![("MODE", "STRING", mode.trim().into())],
            },
            Self::ScreensaverStartTime { seconds } => Command {
                name: "SET_SCREENSAVER_START_TIME",
                params: vec![("TIME", "STRING", seconds.to_string())],
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn access_changes_name_the_user_and_use_capital_value() {
        let f = AccessChange::Feature {
            feature: "room_selector".into(),
            mode: FeatureMode::Hidden,
        };
        f.validate().unwrap();
        let c = f.commands(PRIMARY_USER);
        assert_eq!(c[0].name, "SET_ROOM_SELECTOR");
        assert_eq!(
            c[0].params,
            vec![
                ("username", "STRING", "primaryuser".to_string()),
                ("Value", "STRING", "Hidden".to_string())
            ]
        );
        assert!(
            AccessChange::Feature {
                feature: "settings".into(),
                mode: FeatureMode::Hidden
            }
            .validate()
            .is_err(),
            "settings can't be hidden"
        );
        assert!(
            AccessChange::Feature {
                feature: "garage".into(),
                mode: FeatureMode::Locked
            }
            .validate()
            .is_err()
        );
    }

    #[test]
    fn codes_and_passwords_are_sent_but_never_shown() {
        let code = AccessChange::Code {
            code: "4321".into(),
        };
        assert!(
            code.commands(PRIMARY_USER)[0]
                .params
                .iter()
                .any(|p| p.2 == "4321")
        );
        assert!(!code.describe(PRIMARY_USER).contains("4321"));
        assert!(!serde_json::to_string(&code).unwrap().contains("4321"));
        assert!(
            AccessChange::Code { code: "12a".into() }
                .validate()
                .is_err()
        );
        let add = IdentityChange::AddUser {
            username: "guest".into(),
            password: "Sunny#Day9".into(),
        };
        add.validate().unwrap();
        assert!(!serde_json::to_string(&add).unwrap().contains("Sunny"));
        assert_eq!(add.commands()[0].params[1].2, "Sunny#Day9");
        assert!(
            IdentityChange::AddUser {
                username: "guest".into(),
                password: "short".into()
            }
            .validate()
            .is_err()
        );
        assert!(
            IdentityChange::RemoveUser {
                username: PRIMARY_USER.into()
            }
            .validate()
            .is_err()
        );
        assert_eq!(
            IdentityChange::ClearPreferences {
                username: "guest".into()
            }
            .commands()
            .len(),
            2
        );
    }

    #[test]
    fn users_are_read_without_secrets() {
        let u = parse_users(
            "<users><user><username>guest</username><display_name>Guest</display_name><type>2</type></user></users>",
        );
        assert_eq!(
            u,
            vec![User {
                username: "guest".into(),
                display_name: "Guest".into(),
                kind: 2
            }]
        );
        assert!(parse_users("<users/>").is_empty());
    }

    #[test]
    fn favorites_commands_as_composer_sends_them() {
        let some = FavoritesChange::AddExperiences {
            experiences: vec!["watch".into(), " lights".into(), "watch".into()],
        };
        some.validate().unwrap();
        let c = some.command();
        assert_eq!(
            (c.name, c.params),
            (
                "UPDATE_FAVORITES",
                vec![("FILTER", "STRING", "lights,watch".to_string())]
            )
        );
        let all = FavoritesChange::AddExperiences {
            experiences: vec![],
        }
        .command();
        assert!(all.params.is_empty(), "every experience: no FILTER");
        assert_eq!(FavoritesChange::Reset.command().name, "RESET_FAVORITES");
        assert!(
            FavoritesChange::Reset
                .describe()
                .contains("can't be undone")
        );
        assert!(
            FavoritesChange::AddExperiences {
                experiences: vec!["garage".into()]
            }
            .validate()
            .is_err()
        );
    }

    #[test]
    fn touch_screen_settings_take_composers_values() {
        assert!(
            TouchScreenSetting::ReturnHomeTimeout { seconds: 300 }
                .validate()
                .is_ok()
        );
        assert!(
            TouchScreenSetting::ReturnHomeTimeout { seconds: 301 }
                .validate()
                .is_err()
        );
        assert!(
            TouchScreenSetting::ScreensaverMode {
                mode: "photos".into()
            }
            .validate()
            .is_ok()
        );
        assert!(
            TouchScreenSetting::ScreensaverMode {
                mode: "fish".into()
            }
            .validate()
            .is_err()
        );
        let c = TouchScreenSetting::ScreensaverStartTime { seconds: 60 }.command();
        assert_eq!(
            (c.name, c.params[0].0, c.params[0].2.as_str()),
            ("SET_SCREENSAVER_START_TIME", "TIME", "60")
        );
    }
}
