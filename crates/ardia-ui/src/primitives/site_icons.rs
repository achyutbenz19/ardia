use rustc_hash::FxHashMap;
use std::sync::{Arc, LazyLock};

use gpui::{Image, ImageFormat};
use parking_lot::Mutex;

macro_rules! site_icons {
    ($($variant:ident => $file:literal, [$($key:literal),+];)+) => {
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
        pub enum SiteIcon { $($variant,)+ }

        const KEYS: &[(&str, SiteIcon)] = &[$($(($key, SiteIcon::$variant),)+)+];

        impl SiteIcon {
            pub fn bytes(self, dark: bool) -> &'static [u8] {
                if dark && self == SiteIcon::Github {
                    return include_bytes!("../../assets/site-icons/github-dark.png");
                }
                match self {
                    $(SiteIcon::$variant => include_bytes!(concat!("../../assets/site-icons/", $file)),)+
                }
            }
        }
    };
}

site_icons! {
    Gmail => "gmail.png", ["mail.google.com"];
    Calendar => "calendar.png", ["calendar.google.com"];
    Docs => "docs.png", ["docs.google.com/", "docs.google.com/document"];
    Drive => "drive.png", ["drive.google.com"];
    Slack => "slack.png", ["app.slack.com"];
    Notion => "notion.png", ["notion.so", "notion.com"];
    Figma => "figma.png", ["figma.com"];
    Github => "github.png", ["github.com"];
    Linear => "linear.png", ["linear.app"];
    Outlook => "outlook.png", ["outlook.office.com", "outlook.office365.com", "outlook.live.com"];
    Youtube => "youtube.png", ["youtube.com"];
    Spotify => "spotify.png", ["open.spotify.com"];
    Google => "google.png", ["google.com"];
    Bing => "bing.png", ["bing.com"];
    Duckduckgo => "duckduckgo.png", ["duckduckgo.com"];
    Ecosia => "ecosia.png", ["ecosia.org"];
    BraveSearch => "brave-search.png", ["search.brave.com"];
    Kagi => "kagi.png", ["kagi.com"];
    Startpage => "startpage.png", ["startpage.com"];
}

fn icon_for(key: &str) -> Option<SiteIcon> {
    KEYS.iter()
        .find_map(|&(known, icon)| (known == key).then_some(icon))
}

pub fn site_icon(url: &str) -> Option<SiteIcon> {
    let (scheme, rest) = url.split_once("://")?;
    if !scheme.eq_ignore_ascii_case("http") && !scheme.eq_ignore_ascii_case("https") {
        return None;
    }
    let end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let authority = &rest[..end];
    if authority.contains('@') {
        return None;
    }
    let host = match authority.split_once(':') {
        Some((h, port)) if port.chars().all(|c| c.is_ascii_digit()) => h,
        Some(_) => return None,
        None => authority,
    }
    .to_ascii_lowercase();
    let host = host.strip_prefix("www.").unwrap_or(&host);
    if host.is_empty() {
        return None;
    }
    let seg = rest[end..]
        .strip_prefix('/')
        .map_or("", |p| &p[..p.find(['/', '?', '#']).unwrap_or(p.len())]);
    icon_for(&format!("{host}/{seg}")).or_else(|| icon_for(host))
}

impl SiteIcon {
    pub fn image(self, dark: bool) -> Arc<Image> {
        #[allow(clippy::type_complexity)]
        static IMAGES: LazyLock<Mutex<FxHashMap<(SiteIcon, bool), Arc<Image>>>> =
            LazyLock::new(|| Mutex::new(FxHashMap::default()));
        let dark = dark && self == SiteIcon::Github;
        Arc::clone(IMAGES.lock().entry((self, dark)).or_insert_with(|| {
            Arc::new(Image::from_bytes(
                ImageFormat::Png,
                self.bytes(dark).to_vec(),
            ))
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hosts_and_first_path_segments_pick_the_bundled_icon() {
        assert_eq!(
            site_icon("https://github.com/ardia"),
            Some(SiteIcon::Github)
        );
        assert_eq!(site_icon("https://WWW.GitHub.com"), Some(SiteIcon::Github));
        assert_eq!(
            site_icon("http://youtube.com:8080/watch?v=1"),
            Some(SiteIcon::Youtube)
        );
        assert_eq!(site_icon("https://docs.google.com"), Some(SiteIcon::Docs));
        assert_eq!(site_icon("https://docs.google.com/"), Some(SiteIcon::Docs));
        assert_eq!(
            site_icon("https://docs.google.com/document/d/1/edit"),
            Some(SiteIcon::Docs)
        );
        assert_eq!(site_icon("https://docs.google.com/spreadsheets/d/1"), None);
        assert_eq!(
            site_icon("https://mail.google.com/mail/u/0/#inbox"),
            Some(SiteIcon::Gmail)
        );
        assert_eq!(
            site_icon("https://google.com/search?q=x"),
            Some(SiteIcon::Google)
        );
        assert_eq!(site_icon("https://maps.google.com/"), None);
        assert_eq!(site_icon("ftp://github.com/"), None);
        assert_eq!(site_icon("ardia://history"), None);
        assert_eq!(site_icon("github.com"), None);
        assert_eq!(
            site_icon("https://github.com@evil.example/"),
            None,
            "a userinfo prefix never borrows a known site's icon"
        );
        assert_eq!(site_icon("https://github.com:evil/"), None);
    }

    #[test]
    fn github_has_a_dark_variant_and_images_are_shared() {
        assert_ne!(SiteIcon::Github.bytes(true), SiteIcon::Github.bytes(false));
        assert_eq!(SiteIcon::Gmail.bytes(true), SiteIcon::Gmail.bytes(false));
        let first = SiteIcon::Github.image(true);
        assert!(Arc::ptr_eq(&first, &SiteIcon::Github.image(true)));
        assert!(!Arc::ptr_eq(&first, &SiteIcon::Github.image(false)));
        assert!(Arc::ptr_eq(
            &SiteIcon::Kagi.image(true),
            &SiteIcon::Kagi.image(false)
        ));
        for (_, icon) in KEYS {
            assert!(icon.bytes(false).starts_with(b"\x89PNG"));
        }
    }
}
