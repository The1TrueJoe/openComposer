//! The project's location as Director keeps it: postcode, coordinates, time zone and country,
//! which the Scheduler's sunrise and sunset times follow.
//!
//! Seen on the 3.3.3 Virtual Director (and read on a 3.3.3 controller): they live in the
//! project's root item `<itemdata>` (`zipcode`, `latitude`, `longitude`, `timezone`,
//! `country_code`, `country_name`, beside `city_name`), are read with `GetZipCode`,
//! `GetLatitude`, `GetLongitude`, `GetTimeZone` and `GetCountry`, and set with `SetZipCode
//! {zipcode}`, `SetLatitude {latitude}`, `SetLongitude {longitude}`, `SetTimeZone {timezone}`
//! and `SetCountry {country_code, country_name}`, each read back as sent (coordinates too when
//! sent as strings). Director matches the parameters by name, and a call without its parameter
//! answers success and empties the value, so nothing here is ever sent empty but the postcode.
//! No call was found that sets `city_name`, and a new postcode leaves it as it was. Control4's
//! public DriverWorks docs (`C4:GetProjectProperty`) list the same properties.

use c4_soap::soap::Call;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum LocationField {
    /// The ZIP or postcode; empty clears it.
    Postcode,
    /// Decimal degrees, −90 to 90.
    Latitude,
    /// Decimal degrees, −180 to 180.
    Longitude,
    /// An IANA zone name, e.g. America/New_York.
    TimeZone,
    /// A two-letter country code (its name is filled in), e.g. US.
    Country,
}

/// Names for the country codes openComposer's postcode table covers, and a few more.
pub const COUNTRIES: &[(&str, &str)] = &[
    ("US", "United States"),
    ("CA", "Canada"),
    ("GB", "United Kingdom"),
    ("AU", "Australia"),
    ("NZ", "New Zealand"),
    ("IE", "Ireland"),
    ("MX", "Mexico"),
    ("DE", "Germany"),
    ("FR", "France"),
    ("ES", "Spain"),
    ("IT", "Italy"),
    ("NL", "Netherlands"),
    ("ZA", "South Africa"),
    ("AE", "United Arab Emirates"),
];

pub fn country_name(code: &str) -> Option<&'static str> {
    COUNTRIES.iter().find(|(c, _)| c.eq_ignore_ascii_case(code)).map(|(_, n)| *n)
}

impl LocationField {
    pub fn label(self) -> &'static str {
        match self {
            Self::Postcode => "postcode",
            Self::Latitude => "latitude",
            Self::Longitude => "longitude",
            Self::TimeZone => "time zone",
            Self::Country => "country",
        }
    }

    /// The value as Director stores it, or why it can't be sent.
    pub fn normalize(self, value: &str) -> Result<String, String> {
        let v = value.trim();
        let degrees = |max: f64| -> Result<String, String> {
            let n: f64 = v.parse().map_err(|_| format!("a {} is a number of degrees (got “{v}”)", self.label()))?;
            if !n.is_finite() || n.abs() > max {
                return Err(format!("a {} is between −{max} and {max} degrees (got {v})", self.label()));
            }
            // Six decimals is a tenth of a metre; Director keeps what it's sent.
            let s = format!("{n:.6}");
            Ok(s.trim_end_matches('0').trim_end_matches('.').to_string())
        };
        match self {
            Self::Postcode => {
                if v.chars().count() > 12 || v.chars().any(|c| !(c.is_ascii_alphanumeric() || c == ' ' || c == '-')) {
                    return Err(format!("“{v}” doesn't look like a postcode"));
                }
                Ok(v.to_uppercase())
            }
            Self::Latitude => degrees(90.0),
            Self::Longitude => degrees(180.0),
            Self::TimeZone => {
                let ok = !v.is_empty() && v.len() <= 64 && v.chars().all(|c| c.is_ascii_alphanumeric() || "/_-+".contains(c));
                if ok { Ok(v.to_string()) } else { Err(format!("“{v}” isn't a time zone name like America/New_York")) }
            }
            Self::Country => {
                let code = v.to_ascii_uppercase();
                if country_name(&code).is_none() {
                    let known: Vec<&str> = COUNTRIES.iter().map(|(c, _)| *c).collect();
                    return Err(format!("openComposer knows these countries: {} (got “{v}”)", known.join(", ")));
                }
                Ok(code)
            }
        }
    }

    /// The one call that sets it.
    pub fn call(self, value: &str) -> Call {
        match self {
            Self::Postcode => Call::new("SetZipCode").str("zipcode", value),
            Self::Latitude => Call::new("SetLatitude").str("latitude", value),
            Self::Longitude => Call::new("SetLongitude").str("longitude", value),
            Self::TimeZone => Call::new("SetTimeZone").str("timezone", value),
            Self::Country => Call::new("SetCountry").str("country_code", value).str("country_name", country_name(value).unwrap_or(value)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn values_are_checked_and_never_sent_empty_but_the_postcode() {
        assert_eq!(LocationField::Latitude.normalize(" 33.690000 ").unwrap(), "33.69");
        assert_eq!(LocationField::Longitude.normalize("-78.89").unwrap(), "-78.89");
        assert!(LocationField::Latitude.normalize("91").is_err());
        assert!(LocationField::Longitude.normalize("").is_err());
        assert!(LocationField::TimeZone.normalize("").is_err());
        assert_eq!(LocationField::TimeZone.normalize("America/New_York").unwrap(), "America/New_York");
        assert_eq!(LocationField::Postcode.normalize("").unwrap(), "");
        assert_eq!(LocationField::Postcode.normalize("sw1a").unwrap(), "SW1A");
        assert!(LocationField::Postcode.normalize("29577; rm").is_err());
        assert_eq!(LocationField::Country.normalize("us").unwrap(), "US");
        assert!(LocationField::Country.normalize("XX").is_err());
    }

    #[test]
    fn each_field_is_one_named_call() {
        let c = LocationField::Country.call("GB").encode(false);
        assert!(c.contains(r#"name="SetCountry""#) && c.contains("United Kingdom") && c.contains(r#"name="country_code""#), "{c}");
        assert!(LocationField::Latitude.call("33.7").encode(false).contains(r#"<param name="latitude" type="string">33.7</param>"#));
    }
}
