//! Where an item's artwork is, as its driver declares it.
//!
//! Drivers name their pictures `controller://driver/<driver>/<path>` (navigator icons, a media
//! service's icon groups) or `c4z:<driver>/<path>` (the item's own image Director keeps). Both
//! are a file in the driver package's www folder. An [`ArtRef`] says where a picture is; its
//! [`ArtRef::key`] is the text UIs and assistants pass back to have it fetched.

use c4_project::catalog::DeviceInfo;

/// Where a picture comes from.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum ArtRef {
    /// A file in a driver package's www folder.
    Driver { stem: String, path: String },
    /// A file the controller's web API serves, by its path (`/media/…`).
    Controller(String),
    /// A picture a driver names by address; the app fetches it with limits.
    Url(String),
}

/// The icon size navigators' source tiles are drawn from.
pub const TILE: u32 = 300;

impl ArtRef {
    /// `driver:<stem>/<path>`, `controller:<path>` or `url:<address>`.
    pub fn key(&self) -> String {
        match self {
            Self::Driver { stem, path } => format!("driver:{stem}/{path}"),
            Self::Controller(p) => format!("controller:{p}"),
            Self::Url(u) => format!("url:{u}"),
        }
    }

    /// A key from [`Self::key`], checked: no path that climbs out, no address but http(s).
    pub fn parse(key: &str) -> Option<Self> {
        let key = key.trim();
        if let Some(rest) = key.strip_prefix("driver:") {
            let (stem, path) = rest.split_once('/')?;
            return (safe_stem(stem) && safe_path(path)).then(|| Self::Driver {
                stem: stem.into(),
                path: path.into(),
            });
        }
        if let Some(p) = key.strip_prefix("controller:") {
            return (p.starts_with('/') && safe_path(&p[1..])).then(|| Self::Controller(p.into()));
        }
        if let Some(u) = key.strip_prefix("url:") {
            return crate::fetch::check_url(u)
                .ok()
                .map(|u| Self::Url(u.to_string()));
        }
        None
    }

    /// A driver's own reference to a file in its package: `controller://driver/<stem>/<path>`
    /// or `c4z:<stem>/<path>`. Composer's stock images (`devices_sm/…`) aren't one.
    pub fn from_driver_url(s: &str) -> Option<Self> {
        let s = s.trim();
        let rest = s
            .strip_prefix("controller://driver/")
            .or_else(|| s.strip_prefix("c4z:"))?;
        let (stem, path) = rest.split_once('/')?;
        (safe_stem(stem) && safe_path(path)).then(|| Self::Driver {
            stem: stem.into(),
            path: path.into(),
        })
    }

    /// A media record's `img`: an address, a driver file or an absolute path on the controller.
    pub fn from_media_image(s: &str) -> Option<Self> {
        let s = s.trim();
        if s.is_empty() {
            return None;
        }
        if s.starts_with("http://") || s.starts_with("https://") {
            return crate::fetch::check_url(s)
                .ok()
                .map(|u| Self::Url(u.to_string()));
        }
        if let Some(d) = Self::from_driver_url(s) {
            return Some(d);
        }
        // A controller keeps a store key here (`7e/7e2d…`, no extension) whose web path isn't
        // known, so only an absolute path is taken as one.
        let p = s.strip_prefix('/')?;
        safe_path(p).then(|| Self::Controller(s.to_string()))
    }
}

fn safe_stem(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 128
        && !s.starts_with('.')
        && !s.chars().any(|c| c == '/' || c == '\\' || c.is_control())
}

fn safe_path(p: &str) -> bool {
    !p.is_empty()
        && p.len() <= 512
        && !p.chars().any(|c| c == '\\' || c.is_control())
        && p.split('/')
            .all(|seg| !seg.is_empty() && seg != "." && seg != "..")
}

/// One size of an icon a driver declares.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Icon {
    pub width: u32,
    pub height: u32,
    pub url: String,
}

/// Capability XML (one element, or several of one tag) as one document to parse.
pub fn fragment(xml: &str) -> String {
    format!("<capabilities>{xml}</capabilities>")
}

/// The `<Icon width height>url</Icon>` entries in a capability's XML: those of the
/// `IconGroup` called `group`, or every one when no group is named.
pub fn icons(xml: &str, group: Option<&str>) -> Vec<Icon> {
    let wrapped = fragment(xml);
    let Ok(doc) = roxmltree::Document::parse(&wrapped) else {
        return vec![];
    };
    doc.descendants()
        .filter(|n| n.has_tag_name("Icon"))
        .filter(|n| {
            group.is_none_or(|g| {
                n.ancestors()
                    .any(|a| a.has_tag_name("IconGroup") && a.attribute("id") == Some(g))
            })
        })
        .filter_map(|n| {
            let num = |a: &str| {
                n.attribute(a)
                    .and_then(|v| v.trim().parse().ok())
                    .unwrap_or(0)
            };
            let url = n.text()?.trim().to_string();
            (!url.is_empty()).then(|| Icon {
                width: num("width"),
                height: num("height"),
                url,
            })
        })
        .collect()
}

/// The size to draw at `target` pixels: the smallest at least that wide, else the largest.
pub fn pick(icons: &[Icon], target: u32) -> Option<&Icon> {
    icons
        .iter()
        .filter(|i| i.width >= target)
        .min_by_key(|i| i.width)
        .or_else(|| icons.iter().max_by_key(|i| i.width))
}

/// The picture navigators show for an item: its `navigator_display_option` icons, else its
/// media service `UI`'s `DeviceIcon` group, else the item's own image from its package.
pub fn artwork_of(info: &DeviceInfo, target: u32) -> Option<ArtRef> {
    let from = |list: Vec<Icon>| pick(&list, target).and_then(|i| ArtRef::from_driver_url(&i.url));
    if let Some(found) = info
        .capability_xml
        .get("navigator_display_option")
        .and_then(|x| from(icons(x, None)))
    {
        return Some(found);
    }
    if let Some(ui) = info.capability_xml.get("UI") {
        let wrapped = fragment(ui);
        let group = roxmltree::Document::parse(&wrapped).ok().and_then(|d| {
            d.descendants()
                .find(|n| n.has_tag_name("DeviceIcon"))
                .and_then(|n| n.text())
                .map(|t| t.trim().to_string())
        });
        if let Some(found) = group
            .filter(|g| !g.is_empty())
            .and_then(|g| from(icons(ui, Some(&g))))
        {
            return Some(found);
        }
    }
    info.item_image.as_deref().and_then(ArtRef::from_driver_url)
}

#[cfg(test)]
mod tests {
    use super::*;

    const NAV: &str = r#"<navigator_display_option proxybindingid="5001" type="xml"><display_icons><Icon height="1024" width="1024">controller://driver/um_netflix/icons/device/experience_1024.png</Icon><Icon height="300" width="300">controller://driver/um_netflix/icons/device/experience_300.png</Icon><Icon height="70" width="70">controller://driver/um_netflix/icons/device/experience_70.png</Icon></display_icons></navigator_display_option>"#;
    const UI: &str = r#"<UI xmlns:xsi="http://www.w3.org/2001/XMLSchema-instance" proxybindingid="5001" type="xml"><DeviceIcon>device</DeviceIcon><Icons><IconGroup id="tab"><Icon width="512" height="512">controller://driver/roku/icons/tab_512.png</Icon></IconGroup><IconGroup id="device"><Icon width="90" height="90">controller://driver/roku/icons/apps/experience_90.png</Icon><Icon width="512" height="512">controller://driver/roku/icons/apps/experience_512.png</Icon></IconGroup></Icons><Screens><Screen xsi:type="GridScreenType"><Id>Apps</Id></Screen></Screens></UI>"#;

    fn info(nav: Option<&str>, ui: Option<&str>, image: Option<&str>) -> DeviceInfo {
        let mut d = DeviceInfo::default();
        if let Some(x) = nav {
            d.capability_xml
                .insert("navigator_display_option".into(), x.into());
        }
        if let Some(x) = ui {
            d.capability_xml.insert("UI".into(), x.into());
        }
        d.item_image = image.map(String::from);
        d
    }

    #[test]
    fn navigator_icons_come_first_at_tile_size() {
        let d = info(
            Some(NAV),
            Some(UI),
            Some("c4z:um_netflix/icons/device_lg.png"),
        );
        assert_eq!(
            artwork_of(&d, TILE),
            Some(ArtRef::Driver {
                stem: "um_netflix".into(),
                path: "icons/device/experience_300.png".into()
            })
        );
        assert_eq!(
            artwork_of(&d, 2000).unwrap().key(),
            "driver:um_netflix/icons/device/experience_1024.png",
            "largest when none is big enough"
        );
    }

    #[test]
    fn several_navigator_options_are_read_together() {
        let two = format!(
            "{NAV}{}",
            NAV.replace("5001", "5002").replace("um_netflix", "other")
        );
        assert_eq!(icons(&two, None).len(), 6);
    }

    #[test]
    fn a_media_service_uses_its_device_icon_group() {
        let d = info(None, Some(UI), None);
        assert_eq!(
            artwork_of(&d, TILE).unwrap().key(),
            "driver:roku/icons/apps/experience_512.png"
        );
        // A navigator option with only a translation URL has no icons: the UI's group is used.
        let d = info(
            Some(
                r#"<navigator_display_option><translation_url>controller://driver/Stations/translations</translation_url></navigator_display_option>"#,
            ),
            Some(UI),
            None,
        );
        assert_eq!(
            artwork_of(&d, TILE).unwrap().key(),
            "driver:roku/icons/apps/experience_512.png"
        );
    }

    #[test]
    fn the_package_image_is_the_last_resort_and_stock_images_are_none() {
        assert_eq!(
            artwork_of(
                &info(None, None, Some("c4z:roku/icons/device_lg.png")),
                TILE
            )
            .unwrap()
            .key(),
            "driver:roku/icons/device_lg.png"
        );
        assert_eq!(
            artwork_of(&info(None, None, Some("devices_sm/avswitch.gif")), TILE),
            None
        );
        assert_eq!(artwork_of(&DeviceInfo::default(), TILE), None);
    }

    #[test]
    fn keys_round_trip_and_refuse_paths_that_climb_out() {
        for k in [
            "driver:um_netflix/icons/device/experience_300.png",
            "controller:/media/images/a.png",
            "url:http://192.168.1.20:8060/query/icon/12",
        ] {
            assert_eq!(ArtRef::parse(k).unwrap().key(), k);
        }
        for bad in [
            "driver:../x/y.png",
            "driver:roku/../../etc/passwd",
            "driver:roku/",
            "controller:media/a.png",
            "controller:/a/../b",
            "url:file:///etc/passwd",
            "url:javascript:alert(1)",
            "nothing",
            "driver:roku/a\\b.png",
        ] {
            assert_eq!(ArtRef::parse(bad), None, "{bad}");
        }
        assert_eq!(
            ArtRef::from_driver_url("controller://driver/roku/../x.png"),
            None
        );
    }

    #[test]
    fn media_images_are_addresses_driver_files_or_controller_paths() {
        assert_eq!(
            ArtRef::from_media_image("https://img.example/logo.png")
                .unwrap()
                .key(),
            "url:https://img.example/logo.png"
        );
        assert_eq!(
            ArtRef::from_media_image("controller://driver/Channels/icons/x.png")
                .unwrap()
                .key(),
            "driver:Channels/icons/x.png"
        );
        assert_eq!(
            ArtRef::from_media_image("/media/images/broadcast/12.png")
                .unwrap()
                .key(),
            "controller:/media/images/broadcast/12.png"
        );
        assert_eq!(ArtRef::from_media_image("  "), None);
        assert_eq!(ArtRef::from_media_image("../../etc/passwd"), None);
        assert_eq!(
            ArtRef::from_media_image("7e/7e2d2931-f0b3-4bf2-b71c-ded7fbd2d4bc"),
            None,
            "a store key"
        );
    }

    #[test]
    fn icons_reads_a_group_or_everything() {
        assert_eq!(icons(UI, Some("device")).len(), 2);
        assert_eq!(icons(UI, None).len(), 3);
        assert!(icons("<not xml", None).is_empty());
        assert_eq!(pick(&[], TILE), None);
    }
}
