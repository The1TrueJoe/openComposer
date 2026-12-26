//! A camera proxy's (`camera.c4i`) own settings: Composer's Camera Properties page.
//!
//! Each Set button (and each checkbox or list, which send as soon as they change) is one
//! `<devicecommand>` to the proxy with a single STRING param, as seen from Composer against
//! a 3.3.3 Director: `SET_HTTP_PORT` `PORT=80`, `SET_USE_HTTPS` `USE_HTTPS=True`, and so on.
//! The proxy keeps them in its `<state>` and answers `GET_PROPERTIES` with them.

use serde::{Deserialize, Serialize};

/// The camera proxy's driver: what a camera's settings live on.
pub const CAMERA_PROXY: &str = "camera.c4i";

/// One of the settings on Composer's Camera Properties page.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum CameraSetting {
    /// Hostname or IP address.
    Address,
    HttpPort,
    HttpsPort,
    /// RTSP (H.264) port; Composer only offers it when the driver's modes include H.264.
    RtspPort,
    /// Seconds between snapshot refreshes on touch screens.
    SnapshotRefreshRate,
    PubliclyAccessible,
    UseHttps,
    AuthenticationRequired,
    /// BASIC or DIGEST.
    AuthenticationType,
    Username,
    Password,
    /// e.g. 16x9 or 4x3: one of the proxy's `aspect_ratios_list`.
    AspectRatio,
}

impl CameraSetting {
    pub const ALL: [CameraSetting; 12] = [
        Self::Address,
        Self::HttpPort,
        Self::HttpsPort,
        Self::RtspPort,
        Self::SnapshotRefreshRate,
        Self::PubliclyAccessible,
        Self::UseHttps,
        Self::AuthenticationRequired,
        Self::AuthenticationType,
        Self::Username,
        Self::Password,
        Self::AspectRatio,
    ];

    /// The command and its one parameter's name.
    pub fn command(self) -> (&'static str, &'static str) {
        match self {
            Self::Address => ("SET_ADDRESS", "ADDRESS"),
            Self::HttpPort => ("SET_HTTP_PORT", "PORT"),
            Self::HttpsPort => ("SET_HTTPS_PORT", "PORT"),
            // Not seen (no H.264 camera on the test system): named like HTTP and HTTPS.
            Self::RtspPort => ("SET_RTSP_PORT", "PORT"),
            Self::SnapshotRefreshRate => ("SET_SNAPSHOT_REFRESH_RATE", "RATE"),
            Self::PubliclyAccessible => ("SET_PUBLICLY_ACCESSIBLE", "PUBLICLY_ACCESSIBLE"),
            Self::UseHttps => ("SET_USE_HTTPS", "USE_HTTPS"),
            Self::AuthenticationRequired => ("SET_AUTHENTICATION_REQUIRED", "REQUIRED"),
            Self::AuthenticationType => ("SET_AUTHENTICATION_TYPE", "TYPE"),
            Self::Username => ("SET_USERNAME", "USERNAME"),
            Self::Password => ("SET_PASSWORD", "PASSWORD"),
            Self::AspectRatio => ("SET_ASPECT_RATIO", "RATIO"),
        }
    }

    /// The `GET_PROPERTIES` key holding it.
    pub fn key(self) -> &'static str {
        match self {
            Self::Address => "address",
            Self::HttpPort => "http_port",
            Self::HttpsPort => "https_port",
            Self::RtspPort => "rtsp_port",
            Self::SnapshotRefreshRate => "snapshot_refresh_rate",
            Self::PubliclyAccessible => "publicly_accessible",
            Self::UseHttps => "use_https",
            Self::AuthenticationRequired => "authentication_required",
            Self::AuthenticationType => "authentication_type",
            Self::Username => "username",
            Self::Password => "password",
            Self::AspectRatio => "aspect_ratio",
        }
    }

    /// As Composer labels it.
    pub fn label(self) -> &'static str {
        match self {
            Self::Address => "address",
            Self::HttpPort => "HTTP port",
            Self::HttpsPort => "HTTPS port",
            Self::RtspPort => "RTSP port",
            Self::SnapshotRefreshRate => "snapshot refresh rate",
            Self::PubliclyAccessible => "publicly accessible",
            Self::UseHttps => "use HTTPS",
            Self::AuthenticationRequired => "authentication required",
            Self::AuthenticationType => "authentication type",
            Self::Username => "username",
            Self::Password => "password",
            Self::AspectRatio => "aspect ratio",
        }
    }

    pub fn is_secret(self) -> bool {
        self == Self::Password
    }

    fn is_flag(self) -> bool {
        matches!(self, Self::PubliclyAccessible | Self::UseHttps | Self::AuthenticationRequired)
    }

    /// The value as the proxy takes it (`True`/`False`, `BASIC`, a bare port number), or why
    /// it can't be one.
    pub fn normalize(self, value: &str) -> Result<String, String> {
        let v = value.trim();
        match self {
            _ if self.is_flag() => match v.to_ascii_lowercase().as_str() {
                "true" | "1" | "yes" | "on" => Ok("True".into()),
                "false" | "0" | "no" | "off" => Ok("False".into()),
                _ => Err(format!("{} is on or off (True or False), not “{v}”", self.label())),
            },
            Self::HttpPort | Self::HttpsPort | Self::RtspPort => match v.parse::<u16>() {
                Ok(p) if p > 0 => Ok(p.to_string()),
                _ => Err(format!("{} must be a port number from 1 to 65535, not “{v}”", self.label())),
            },
            Self::SnapshotRefreshRate => match v.parse::<u32>() {
                Ok(s) if (1..=86_400).contains(&s) => Ok(s.to_string()),
                _ => Err(format!("the snapshot refresh rate is a number of seconds from 1 to 86400, not “{v}”")),
            },
            Self::AuthenticationType => match v.to_ascii_uppercase().as_str() {
                t @ ("BASIC" | "DIGEST") => Ok(t.into()),
                _ => Err(format!("the authentication type is Basic or Digest, not “{v}”")),
            },
            Self::Address => {
                if v.is_empty() || v.len() > 253 || v.contains(|c: char| c.is_whitespace() || "/?#@\\".contains(c)) {
                    Err(format!("“{v}” isn't a hostname or IP address (leave out http:// and any path)"))
                } else {
                    Ok(v.into())
                }
            }
            Self::AspectRatio => {
                let ok = v.split_once(['x', 'X', ':']).is_some_and(|(w, h)| w.parse::<u16>().is_ok_and(|n| n > 0) && h.parse::<u16>().is_ok_and(|n| n > 0));
                if ok { Ok(v.replace(['X', ':'], "x")) } else { Err(format!("the aspect ratio looks like 16x9, not “{v}”")) }
            }
            // Whatever the camera expects, kept exactly (spaces too).
            Self::Username | Self::Password => {
                if value.len() > 128 || value.contains(['\r', '\n']) {
                    Err(format!("the {} must be one line of at most 128 characters", self.label()))
                } else {
                    Ok(value.into())
                }
            }
            _ => unreachable!(),
        }
    }

    /// The `<devicecommand>` Composer sends the proxy for it.
    pub fn device_command(self, value: &str) -> String {
        let (command, param) = self.command();
        control4_soap::devicecommand::DeviceCommand::new(command).param(param, "STRING", value).encode()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn commands_are_composers() {
        assert_eq!(
            CameraSetting::HttpPort.device_command("80"),
            r#"<devicecommand owneridtype="" owneriditem="-1"><command>SET_HTTP_PORT</command><params><param><name>PORT</name><value type="STRING"><static>80</static></value></param></params></devicecommand>"#
        );
        assert_eq!(CameraSetting::UseHttps.command(), ("SET_USE_HTTPS", "USE_HTTPS"));
        assert_eq!(CameraSetting::AuthenticationRequired.command(), ("SET_AUTHENTICATION_REQUIRED", "REQUIRED"));
        assert_eq!(CameraSetting::AspectRatio.command(), ("SET_ASPECT_RATIO", "RATIO"));
        // Names and keys round-trip through serde as the UI sends them.
        for s in CameraSetting::ALL {
            let name = serde_json::to_value(s).unwrap();
            assert_eq!(name, serde_json::json!(s.key()), "{s:?}");
            assert_eq!(serde_json::from_value::<CameraSetting>(name).unwrap(), s);
        }
    }

    #[test]
    fn values_are_checked_and_normalized() {
        use CameraSetting::*;
        assert_eq!(UseHttps.normalize("true").unwrap(), "True");
        assert_eq!(PubliclyAccessible.normalize("off").unwrap(), "False");
        assert!(UseHttps.normalize("maybe").is_err());
        assert_eq!(HttpPort.normalize(" 8080 ").unwrap(), "8080");
        assert!(HttpPort.normalize("0").is_err());
        assert!(HttpsPort.normalize("70000").is_err());
        assert_eq!(AuthenticationType.normalize("digest").unwrap(), "DIGEST");
        assert!(AuthenticationType.normalize("ntlm").is_err());
        assert_eq!(Address.normalize("192.168.1.107").unwrap(), "192.168.1.107");
        assert!(Address.normalize("http://192.168.1.107/").is_err());
        assert_eq!(AspectRatio.normalize("4:3").unwrap(), "4x3");
        assert!(AspectRatio.normalize("wide").is_err());
        assert!(SnapshotRefreshRate.normalize("0").is_err());
        assert_eq!(Password.normalize(" p@ss word ").unwrap(), " p@ss word ");
        assert!(Username.normalize("a\nb").is_err());
    }
}
