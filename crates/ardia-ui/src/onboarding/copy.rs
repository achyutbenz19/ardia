pub struct Choice {
    pub value: &'static str,
    pub title: &'static str,
    pub subtitle: &'static str,
}

macro_rules! choices {
    ($($name:ident[$n:literal] = [$(($v:literal, $t:literal, $s:literal)),+ $(,)?];)+) => {
        $(pub const $name: [Choice; $n] = [$(Choice { value: $v, title: $t, subtitle: $s }),+];)+
    };
}

choices! {
    TAB_CHOICES[2] = [
        ("sidebar", "In the sidebar", "A tall list down the side, as in Arc"),
        ("top", "Along the top", "Classic tabs above the page"),
    ];
    ADDRESS_CHOICES[2] = [
        ("toolbar", "In the toolbar", "Above the page, as in Dia"),
        ("sidebar", "In the sidebar", "On top of your tabs, as in Arc"),
    ];
    CMDL_CHOICES[2] = [
        ("field", "Under the address", "Drops down from the field, as in Dia"),
        ("centred", "In the center", "Floats over the page, as in Arc"),
    ];
    NEW_TAB_CHOICES[2] = [
        ("page", "The New Tab page", "Your apps and a search box, as in Dia"),
        ("commandBar", "The command bar", "Start typing right away, as in Arc"),
    ];
    TIDY_CHOICES[2] = [
        ("keep", "Keep them", "Tabs stay until you close them"),
        ("tidy", "Tidy them up", "Close the ones you haven't used in a while"),
    ];
    QUIT_CHOICES[2] = [
        ("true", "Restore my tabs", "Pick up where you left off"),
        ("false", "Start fresh", "Open to a clean window"),
    ];
    WINDOW_CHOICES[2] = [
        ("false", "Separate", "Each window has its own tabs"),
        ("true", "Shared", "Every window shows the same tabs, as in Arc"),
    ];
    CTRL_TAB_CHOICES[2] = [
        ("step", "Step through tabs", "Goes one tab down the list, like Chrome."),
        ("switcher", "Recent tabs switcher", "Shows recent tabs; let go to switch, like Arc."),
    ];
    APPEARANCE_CHOICES[3] = [
        ("auto", "Automatic", "Light by day, dark by night, like your Mac"),
        ("light", "Light", "Always light"),
        ("dark", "Dark", "Always dark"),
    ];
    SITE_COLOR_CHOICES[2] = [
        ("true", "Take on the site's color", "The tab bar blends into the page"),
        ("false", "Keep my theme color", "The same color on every site"),
    ];
    STYLE_CHOICES[2] = [
        ("glass", "Liquid Glass", "Buttons and panels catch the light, as in Tahoe"),
        ("classic", "Classic", "Flat and quiet, as in Dia"),
    ];
    LINK_CHOICES[2] = [
        ("true", "Little Ardia", "A small window that's gone when you're done"),
        ("false", "A new tab", "Right in your main window"),
    ];
}

pub const FRAME_DEFAULT: f64 = 9.0;
pub const FRAME_MAX: f64 = 12.0;
pub const FRAME_CHOICES: [(f64, &str, &str); 3] = [
    (
        FRAME_DEFAULT,
        "Framed",
        "Rounded corners with a little room around the page",
    ),
    (4.0, "Thin", "A slim frame and softer corners"),
    (
        0.0,
        "Edge to edge",
        "No frame: the page meets the window and the sidebar",
    ),
];
pub const TIDY_AFTER: [(f64, &str); 3] = [(720.0, "12 h"), (1440.0, "1 day"), (10080.0, "1 week")];
pub const PEEK_WITH: [(&str, &str); 3] = [("shift", "⇧-click"), ("alt", "⌥-click"), ("off", "Off")];
pub const BOOKMARKS_BAR: [(&str, &str); 3] = [
    ("always", "Always"),
    ("newTab", "New Tab"),
    ("never", "Never"),
];
pub const ENGINES: [&str; 7] = [
    "google",
    "duckduckgo",
    "bing",
    "kagi",
    "ecosia",
    "brave",
    "startpage",
];
pub const SWITCH_TABS_KEY: &str = "⌃Tab";
pub const SHARING_TITLE: &str = "Help us fix what breaks";
pub const SHARING_TOGGLE: &str = "Share anonymous crash reports and usage stats";
pub const SHARING_ROW: &str =
    "Crashes, errors, feature counts and speed. Never your sites, typing or tabs.";

pub struct PinnableSite {
    pub id: &'static str,
    pub title: &'static str,
    pub url: &'static str,
}

macro_rules! sites {
    ($(($id:literal, $t:literal, $u:literal)),+ $(,)?) => {
        pub const PINNABLE_SITES: [PinnableSite; 12] = [$(PinnableSite { id: $id, title: $t, url: $u }),+];
    };
}

sites! {
    ("gmail", "Gmail", "https://mail.google.com/"),
    ("calendar", "Calendar", "https://calendar.google.com/"),
    ("slack", "Slack", "https://app.slack.com/"),
    ("notion", "Notion", "https://www.notion.so/"),
    ("figma", "Figma", "https://www.figma.com/"),
    ("github", "GitHub", "https://github.com/"),
    ("linear", "Linear", "https://linear.app/"),
    ("docs", "Docs", "https://docs.google.com/"),
    ("drive", "Drive", "https://drive.google.com/"),
    ("outlook", "Outlook", "https://outlook.office.com/mail/"),
    ("youtube", "YouTube", "https://www.youtube.com/"),
    ("spotify", "Spotify", "https://open.spotify.com/"),
}

pub const OUTRO_COMMANDS: [(&str, &str); 3] = [
    ("newTab", "Open a new tab"),
    ("focusCommandBar", "Go anywhere from the command bar"),
    ("toggleSidebar", "Hide the sidebar for more room"),
];

pub fn duration_title(minutes: f64) -> String {
    if let Some((_, t)) = TIDY_AFTER[1..].iter().find(|(v, _)| *v == minutes) {
        return (*t).to_owned();
    }
    let m = minutes.max(0.0).round() as u64;
    for (unit, name) in [(1440, "day"), (60, "hour"), (1, "minute")] {
        if unit == 1 || (m >= unit && m.is_multiple_of(unit)) {
            let n = m / unit;
            return format!("{n} {name}{}", if n == 1 { "" } else { "s" });
        }
    }
    unreachable!()
}

pub fn frame_picked(frame: f64) -> Vec<String> {
    if frame == FRAME_DEFAULT {
        Vec::new()
    } else if frame == 0.0 {
        vec!["Edge-to-edge page".into()]
    } else {
        vec![format!("Page frame {frame} pt")]
    }
}
