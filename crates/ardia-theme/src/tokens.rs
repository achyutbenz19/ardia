use crate::color::RgbaColor;
use serde::{Deserialize, Serialize};

const fn white(a: f32) -> RgbaColor {
    RgbaColor::white(a)
}
const fn black(a: f32) -> RgbaColor {
    RgbaColor::black(a)
}
const fn hex(v: u32) -> RgbaColor {
    RgbaColor::hex(v)
}
const fn hexa(v: u32) -> RgbaColor {
    RgbaColor::hexa(v)
}
const fn rgba(r: u8, g: u8, b: u8, a: f32) -> RgbaColor {
    RgbaColor::rgba8(r, g, b, a)
}
const fn hex5(v: [u32; 5]) -> [RgbaColor; 5] {
    [hex(v[0]), hex(v[1]), hex(v[2]), hex(v[3]), hex(v[4])]
}

macro_rules! dual_palette {
    ($struct_name:ident, $dark_const:ident, $light_const:ident { $($field:ident : $ty:ty = ($dark:expr, $light:expr)),+ $(,)? }) => {
        #[derive(Clone, Copy, Debug, PartialEq)]
        pub struct $struct_name { $(pub $field: $ty,)+ }
        pub const $dark_const: $struct_name = $struct_name { $($field: $dark,)+ };
        pub const $light_const: $struct_name = $struct_name { $($field: $light,)+ };
    };
}

dual_palette!(
    ColorRoles,
    DARK,
    LIGHT {
        dark: bool = (true, false),
        grain: f32 = (0.006, 0.05),
        card: RgbaColor = (rgba(18, 18, 18, 0.5), white(0.7)),
        card_edge: RgbaColor = (black(0.35), black(0.08)),
        divider: RgbaColor = (white(0.09), black(0.09)),
        text_primary: RgbaColor = (RgbaColor::WHITE, RgbaColor::BLACK),
        text_tab: RgbaColor = (hexa(0xFFFFFFC7), hexa(0x000000AD)),
        text_secondary: RgbaColor = (hexa(0xFFFFFF80), hexa(0x00000080)),
        text_tertiary: RgbaColor = (hexa(0xFFFFFF59), hexa(0x00000059)),
        icon: RgbaColor = (hexa(0xF7F5FFC6), hexa(0x000000C6)),
        icon_disabled: RgbaColor = (hexa(0xF7F5FF4D), hexa(0x0000004D)),
        mark: RgbaColor = (RgbaColor::WHITE, RgbaColor::BLACK),
        tab_hover: RgbaColor = (white(0.16), white(0.55)),
        tab_pressed: RgbaColor = (white(0.31), white(0.7)),
        tab_selected: RgbaColor = (rgba(18, 18, 18, 0.5), white(0.7)),
        tab_selected_text: RgbaColor = (RgbaColor::WHITE, RgbaColor::BLACK),
        tab_selected_border: [RgbaColor; 2] =
            ([white(0.15), white(0.15)], [white(0.98), black(0.06)]),
        tab_selected_shadow: RgbaColor = (white(0.15), black(0.12)),
        tab_selected_shadow_radius: f32 = (15.0, 12.5),
        pinned_resting: RgbaColor = (white(0.1), black(0.05)),
        pinned_resting_stroke: RgbaColor = (white(0.14), black(0.2)),
        pinned_selected_fill: RgbaColor = (white(0.25), white(0.7)),
        pinned_selected_rim: RgbaColor = (black(0.85), black(0.12)),
        pinned_selected_outline: RgbaColor = (white(0.2), white(0.98)),
        toolbar_hover: RgbaColor = (white(0.1), black(0.06)),
        toolbar_pressed: RgbaColor = (white(0.18), black(0.1)),
        url_pill: RgbaColor = (white(0.07), black(0.05)),
        panel: RgbaColor = (hex(0x2A2A2A), RgbaColor::WHITE),
        panel_border: RgbaColor = (white(0.1), black(0.1)),
        panel_shadow_opacity: f32 = (0.5, 0.18),
        scrim: RgbaColor = (black(0.35), black(0.15)),
        row_selected: RgbaColor = (white(0.22), rgba(15, 24, 44, 0.08)),
        row_hover: RgbaColor = (white(0.07), black(0.07)),
        command_bar_selected: RgbaColor = (white(0.145), rgba(15, 24, 44, 0.08)),
        command_bar_hover: RgbaColor = (rgba(120, 125, 134, 0.32), rgba(15, 24, 44, 0.05)),
        selection: RgbaColor = (rgba(120, 125, 134, 0.7), rgba(120, 125, 134, 0.4)),
        placeholder: RgbaColor = (hexa(0xFFFFFF87), hexa(0x00000066)),
        chip_border: RgbaColor = (white(0.15), black(0.12)),
        chip_text: RgbaColor = (hexa(0xFFFFFF99), hexa(0x00000099)),
        go_button: RgbaColor = (hex(0xDCCBD8), hex(0x0F182C)),
        go_button_hover: RgbaColor = (hex(0xE6D8E2), hex(0x1B2640)),
        go_button_pressed: RgbaColor = (hex(0xC9B8C5), hex(0x26314A)),
        go_button_idle: RgbaColor = (white(0.08), black(0.06)),
        ntp_bar_solid: RgbaColor = (hex(0x2D2D2D), hex(0xFEFFFF)),
        ntp_bar_border: RgbaColor = (rgba(120, 125, 134, 0.32), black(0.07)),
        accent: RgbaColor = (hex(0x4A77D4), hex(0x6395FC)),
        favicon_tile: RgbaColor = (rgba(247, 245, 255, 0.2), black(0.13)),
        drop_zone_fill: RgbaColor = (white(0.06), black(0.04)),
        popover_fill: RgbaColor = (rgba(38, 38, 38, 0.94), white(0.96)),
        popover_tint: RgbaColor = (rgba(38, 38, 38, 0.72), white(0.7)),
        popover_border: RgbaColor = (white(0.14), black(0.12)),
        popover_row_pressed: RgbaColor = (white(0.12), black(0.1)),
        prompt_fill: RgbaColor = (white(0.1), black(0.06)),
        prompt_fill_hover: RgbaColor = (white(0.14), black(0.09)),
        prompt_fill_pressed: RgbaColor = (white(0.18), black(0.12)),
        toggle_off: RgbaColor = (white(0.16), black(0.12)),
        tooltip_fill: RgbaColor = (hex(0x262626), RgbaColor::WHITE),
        tooltip_ring: RgbaColor = (black(0.4), black(0.12)),
        tooltip_text: RgbaColor = (white(0.85), black(0.85)),
        on_primary: RgbaColor = (RgbaColor::BLACK, RgbaColor::WHITE),
        ring_radio_fill: RgbaColor = (white(0.1), RgbaColor::WHITE),
        ring_radio_border: RgbaColor = (white(0.25), black(0.2)),
        ring_radio_on: RgbaColor = (RgbaColor::WHITE, RgbaColor::BLACK),
        hud_close_fill: RgbaColor = (hexa(0xFFFFFF14), hexa(0x00000033)),
        hud_close_hover: RgbaColor = (hexa(0xFFFFFF4D), hexa(0x0000004D)),
        hud_close_border: RgbaColor = (hexa(0xFFFFFF1F), hexa(0x00000014)),
        hud_close_glyph: RgbaColor = (hexa(0xFFFFFFE6), hexa(0xFFFFFFE6)),
        group_fill: RgbaColor = (white(0.045), black(0.028)),
        group_border: RgbaColor = (white(0.07), black(0.07)),
        control: RgbaColor = (white(0.1), RgbaColor::WHITE),
        control_hover: RgbaColor = (white(0.14), hex(0xF7F7F7)),
        control_pressed: RgbaColor = (white(0.2), hex(0xEBEBEB)),
        control_border: RgbaColor = (white(0.08), black(0.14)),
        field: RgbaColor = (black(0.25), RgbaColor::WHITE),
        field_border: RgbaColor = (white(0.12), black(0.14)),
        switch_off: RgbaColor = (white(0.14), black(0.1)),
        knob_border: RgbaColor = (black(0.12), black(0.12)),
        form_accent: RgbaColor = (hex(0x0A84FF), hex(0x007AFF)),
        form_accent_pressed: RgbaColor = (hex(0x0060D0), hex(0x0060D0)),
        on_accent: RgbaColor = (RgbaColor::WHITE, RgbaColor::WHITE),
        destructive: RgbaColor = (hex(0xFF453A), hex(0xFF3B30)),
        warning: RgbaColor = (hex(0xFF9F0A), hex(0xFF9500)),
        success: RgbaColor = (hex(0x30D158), hex(0x34C759)),
        search_flash: RgbaColor = (rgba(10, 132, 255, 0.22), rgba(0, 122, 255, 0.16)),
        badge_fill: RgbaColor = (white(0.15), black(0.15)),
        chip_fill: RgbaColor = (white(0.1), black(0.06)),
        progress_track: RgbaColor = (hex(0x717782), hex(0xCED7E7)),
        toast_fill: RgbaColor = (rgba(44, 42, 43, 0.9), white(0.92)),
    }
);

pub const fn roles(dark: bool) -> &'static ColorRoles {
    if dark { &DARK } else { &LIGHT }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct HighContrastInk {
    pub tab: f32,
    pub icon: f32,
    pub placeholder: f32,
    pub secondary: f32,
    pub tertiary: f32,
}

pub const HIGH_CONTRAST_INK: HighContrastInk = HighContrastInk {
    tab: 1.0,
    icon: 1.0,
    placeholder: 0.82,
    secondary: 0.82,
    tertiary: 0.7,
};

dual_palette!(
    DiaTokens,
    DIA_DARK,
    DIA_LIGHT {
        tab_background_hovered: RgbaColor = (white(0.16), white(0.55)),
        tab_background_pressed: RgbaColor = (white(0.31), white(0.7)),
        tab_background_selected_primary: RgbaColor = (RgbaColor::BLACK, RgbaColor::WHITE),
        tab_background_selected_secondary: RgbaColor = (white(0.25), white(0.7)),
        tab_background_unselected: RgbaColor = (white(0.06), black(0.06)),
        tab_outline: RgbaColor = (white(0.2), white(0.98)),
        tab_selected_shadow: RgbaColor = (white(0.15), black(0.12)),
        tab_title_selected: RgbaColor = (RgbaColor::WHITE, RgbaColor::BLACK),
        tab_title_unselected: RgbaColor = (white(0.78), black(0.68)),
        dock_item_resting_background: RgbaColor = (white(0.1), black(0.05)),
        dock_item_resting_stroke: RgbaColor = (white(0.14), black(0.18)),
        dock_item_default_selection_stroke: RgbaColor = (white(0.45), black(0.48)),
        window_content_base_tint: RgbaColor = (rgba(18, 18, 18, 0.6), white(0.8)),
        window_content_rebrand_tint: RgbaColor = (rgba(18, 18, 18, 0.5), white(0.7)),
        window_background_base_tint: RgbaColor = (black(0.4), white(0.8)),
        menu_item_background_hovered: RgbaColor = (white(0.07), black(0.07)),
        menu_hairline_border: RgbaColor = (white(0.3), black(0.25)),
        command_bar_hover_go: RgbaColor = (rgba(120, 125, 134, 0.32), rgba(15, 24, 44, 0.08)),
        command_bar_placeholder: RgbaColor = (white(0.53), black(0.4)),
        command_bar_primary_text: RgbaColor = (RgbaColor::WHITE, hex(0x0F182C)),
        command_bar_secondary_text: RgbaColor = (rgba(239, 244, 255, 0.6), rgba(15, 24, 44, 0.6)),
        command_bar_cursor_search: RgbaColor = (hex(0x4A77D4), hex(0x6395FC)),
        command_bar_border: RgbaColor = (rgba(120, 125, 134, 0.32), black(0.07)),
        command_bar_panel_background: RgbaColor =
            (hex(0x2D2D2D), RgbaColor::new(0.996, 1.0, 1.0, 1.0)),
        command_bar_transparent_background: RgbaColor = (rgba(24, 24, 24, 0.8), white(0.85)),
        downloads_button_tint: RgbaColor = (rgba(247, 245, 255, 0.78), black(0.78)),
        primary_600: RgbaColor = (white(0.6), black(0.6)),
        primary_1100: RgbaColor = (white(0.12), black(0.12)),
        primary_1200: RgbaColor = (white(0.09), black(0.09)),
        tab_group_neutral_background: RgbaColor = (white(0.1), black(0.05)),
        tab_group_neutral_background_hovered: RgbaColor = (white(0.12), white(0.4)),
        tab_group_sidebar_stroke: RgbaColor = (white(0.1), black(0.1)),
        secondary_label: RgbaColor = (white(0.55), black(0.5)),
        tertiary_label: RgbaColor = (white(0.25), black(0.26)),
    }
);

pub const fn dia(dark: bool) -> &'static DiaTokens {
    if dark { &DIA_DARK } else { &DIA_LIGHT }
}

pub const BRAND_SPECTRUM: [RgbaColor; 6] = [
    hex(0x0358F7),
    hex(0x5092C7),
    hex(0xE1E1FE),
    hex(0xFFD400),
    hex(0xFA3D1D),
    hex(0xFD02F5),
];
pub const NEUTRAL_GREY: RgbaColor = hexa(0x808080A6);
pub const INCOGNITO_TINT: RgbaColor = hex(0x3A3A3C);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ProfileColor {
    Plum,
    Blue,
    Purple,
    Pink,
    Red,
    Orange,
    Yellow,
    Green,
    Neutral,
}

impl ProfileColor {
    pub const ALL: [ProfileColor; 9] = [
        Self::Plum,
        Self::Blue,
        Self::Purple,
        Self::Pink,
        Self::Red,
        Self::Orange,
        Self::Yellow,
        Self::Green,
        Self::Neutral,
    ];
    pub const NEW_PROFILE_CYCLE: [ProfileColor; 7] = [
        Self::Blue,
        Self::Green,
        Self::Orange,
        Self::Purple,
        Self::Red,
        Self::Yellow,
        Self::Pink,
    ];

    pub const fn key(self) -> &'static str {
        const KEYS: [&str; 9] = [
            "plum", "blue", "purple", "pink", "red", "orange", "yellow", "green", "neutral",
        ];
        KEYS[self as usize]
    }

    pub fn from_key(key: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|c| c.key() == key)
    }

    pub const fn spec(self) -> &'static ProfileColorSpec {
        &SPECS[self as usize]
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum AreaLightPalette {
    Blue,
    Red,
    Pink,
    Orange,
    Yellow,
    Green,
    Purple,
}

impl AreaLightPalette {
    pub const fn key(self) -> &'static str {
        const KEYS: [&str; 7] = ["blue", "red", "pink", "orange", "yellow", "green", "purple"];
        KEYS[self as usize]
    }

    pub const fn area_light(self) -> [RgbaColor; 5] {
        const PALETTES: [[u32; 5]; 7] = [
            [0x4691C3, 0x4BA5B9, 0x418CBE, 0x48B6DA, 0x55A2E4],
            [0xC1575C, 0xC35F4B, 0xB95058, 0xDB463C, 0xE16070],
            [0xD37B8B, 0xC387A0, 0xC3738C, 0xD27DA8, 0xE37C94],
            [0xD87249, 0xD08C64, 0xD26941, 0xDA965A, 0xDE7034],
            [0xE3AC38, 0xF0BE55, 0xEBB441, 0xEEBB26, 0xF3C93B],
            [0x3EB489, 0x73B982, 0x4BAA82, 0x84C978, 0x45BE74],
            [0x7873AF, 0x8C69AF, 0x7D78B4, 0x877ECB, 0x856BD0],
        ];
        hex5(PALETTES[self as usize])
    }

    pub const fn power_up(self) -> [RgbaColor; 5] {
        const PALETTES: [[u32; 5]; 7] = [
            [0x4ACCFF, 0x5FADFF, 0x60F0CF, 0x9CEEFF, 0x72C1FF],
            [0xFD3131, 0xFA607C, 0xFDA733, 0xFFEBC9, 0xF55F5D],
            [0xFF6AFF, 0xFE8097, 0xFF9966, 0xFCE0FF, 0xFA62B1],
            [0xFFBB62, 0xFE8026, 0xFF7C5F, 0xFFFCBE, 0xFF9D00],
            [0xFFD11A, 0xFFE23E, 0xFFA144, 0xF8FFB5, 0xFFE30A],
            [0x90CE01, 0x43CC60, 0x0CD9EB, 0xC3EEAF, 0x9EDD73],
            [0x7293FF, 0x7D5DFF, 0xE263FF, 0xFF81EE, 0xA585FF],
        ];
        hex5(PALETTES[self as usize])
    }
}

pub const DEFAULT_POWER_UP: [RgbaColor; 7] = [
    hex(0x7E1731),
    hex(0x334CB4),
    hex(0x2D81FF),
    hex(0x2D81FF),
    hex(0xFFF268),
    hex(0xF70305),
    hex(0xFE64CD),
];

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ProfileColorSpec {
    pub color: ProfileColor,
    pub name: &'static str,
    pub swatch: RgbaColor,
    pub palette: Option<AreaLightPalette>,
    pub power_up: Option<RgbaColor>,
    pub tint: Option<RgbaColor>,
    pub action: Option<RgbaColor>,
}

impl ProfileColorSpec {
    pub fn power_up_color(&self) -> RgbaColor {
        if self.palette.is_some() {
            self.power_up.unwrap_or(self.swatch)
        } else {
            NEUTRAL_GREY
        }
    }
    pub fn action_color(&self) -> RgbaColor {
        self.action.unwrap_or(self.swatch)
    }
    pub fn is_neutral(&self) -> bool {
        self.palette.is_none()
    }
}

const fn spec(
    color: ProfileColor,
    name: &'static str,
    swatch: u32,
    palette: Option<AreaLightPalette>,
) -> ProfileColorSpec {
    ProfileColorSpec {
        color,
        name,
        swatch: hex(swatch),
        palette,
        power_up: None,
        tint: None,
        action: None,
    }
}

const SPECS: [ProfileColorSpec; 9] = [
    ProfileColorSpec {
        color: ProfileColor::Plum,
        name: "Plum",
        swatch: hex(0xC07A98),
        palette: Some(AreaLightPalette::Pink),
        power_up: Some(hex(0xB5556B)),
        tint: Some(hex(0xB25B6B)),
        action: Some(hex(0xDD899B)),
    },
    spec(
        ProfileColor::Blue,
        "Blue",
        0x4691C3,
        Some(AreaLightPalette::Blue),
    ),
    spec(
        ProfileColor::Purple,
        "Purple",
        0x7873AF,
        Some(AreaLightPalette::Purple),
    ),
    spec(
        ProfileColor::Pink,
        "Pink",
        0xD37B8B,
        Some(AreaLightPalette::Pink),
    ),
    spec(
        ProfileColor::Red,
        "Red",
        0xC1575C,
        Some(AreaLightPalette::Red),
    ),
    spec(
        ProfileColor::Orange,
        "Orange",
        0xD87249,
        Some(AreaLightPalette::Orange),
    ),
    spec(
        ProfileColor::Yellow,
        "Yellow",
        0xE3AC38,
        Some(AreaLightPalette::Yellow),
    ),
    spec(
        ProfileColor::Green,
        "Green",
        0x3EB489,
        Some(AreaLightPalette::Green),
    ),
    spec(ProfileColor::Neutral, "Neutral", 0x8E8E93, None),
];

dual_palette!(
    SiteToolbarRoles,
    SITE_TOOLBAR_ON_DARK,
    SITE_TOOLBAR_ON_LIGHT {
        text: RgbaColor = (RgbaColor::WHITE, hexa(0x000000E6)),
        secondary: RgbaColor = (hexa(0xFFFFFF99), hexa(0x00000080)),
        icon: RgbaColor = (hexa(0xFFFFFFD9), hexa(0x000000C6)),
        icon_disabled: RgbaColor = (hexa(0xFFFFFF4D), hexa(0x00000040)),
        hover: RgbaColor = (white(0.14), black(0.07)),
        pressed: RgbaColor = (white(0.22), black(0.12)),
        pill: RgbaColor = (white(0.1), black(0.06)),
        divider: RgbaColor = (white(0.12), black(0.1)),
    }
);

pub fn site_toolbar_roles(site_color: RgbaColor) -> &'static SiteToolbarRoles {
    if site_color.is_light() {
        &SITE_TOOLBAR_ON_LIGHT
    } else {
        &SITE_TOOLBAR_ON_DARK
    }
}

pub const CARET_DARK: RgbaColor = RgbaColor::WHITE;
pub const CARET_LIGHT: RgbaColor = hex(0x787D86);
pub const QUIET_GLYPH_LIGHT: RgbaColor = hexa(0x0000007A);
pub const POPOVER_MENU_MATERIAL_LIGHT: RgbaColor = rgba(246, 246, 246, 0.72);
pub const POPOVER_MENU_MATERIAL_DARK: RgbaColor = rgba(40, 40, 42, 0.72);
pub const ARC_SELECTED_FILL_DARK: RgbaColor = white(0.24);
pub const ARC_SELECTED_FILL_LIGHT: RgbaColor = white(0.8);
pub const DISPLAY_LINE_HEIGHT: f32 = 32.0;
pub const DISABLED_OPACITY: f32 = 0.45;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CloseOnArt {
    pub rest: RgbaColor,
    pub hover: RgbaColor,
    pub pressed: RgbaColor,
    pub glyph: RgbaColor,
}

pub const CLOSE_ON_ART: CloseOnArt = CloseOnArt {
    rest: white(0.1),
    hover: white(0.2),
    pressed: white(0.3),
    glyph: hexa(0xFFFFFF8C),
};

pub mod space {
    pub const NONE: f32 = 0.0;
    pub const XXS: f32 = 2.0;
    pub const XS: f32 = 4.0;
    pub const S: f32 = 6.0;
    pub const M: f32 = 8.0;
    pub const ML: f32 = 10.0;
    pub const L: f32 = 12.0;
    pub const XL: f32 = 16.0;
    pub const XXL: f32 = 20.0;
    pub const XXXL: f32 = 24.0;
    pub const HUGE: f32 = 32.0;
}

pub mod radius {
    pub const NONE: f32 = 0.0;
    pub const HAIR: f32 = 2.0;
    pub const CONTROL: f32 = 4.0;
    pub const TILE: f32 = 8.0;
    pub const PANEL: f32 = 12.0;
    pub const SHEET: f32 = 16.0;
    pub const HERO: f32 = 20.0;
    pub const CHROME: f32 = 10.0;
    pub const TOOLBAR: f32 = 7.0;
    pub const PINNED: f32 = 10.0;

    macro_rules! radius_fns {
        ($($fn_name:ident => ($key:literal, $base:ident)),+ $(,)?) => {
            $(pub fn $fn_name() -> f32 { crate::theme_look::themed_radius($key).unwrap_or($base) })+
        };
    }
    radius_fns!(control => ("control", CONTROL), tile => ("tile", TILE), panel => ("panel", PANEL), sheet => ("sheet", SHEET), toolbar => ("toolbar", TOOLBAR), chrome => ("row", CHROME), pinned => ("pinned", PINNED));
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum TypeSize {
    Badge,
    Tiny,
    Caption,
    Small,
    Body,
    Title,
    Large,
}

impl TypeSize {
    pub fn points(self) -> f32 {
        crate::theme_look::themed_points(self).unwrap_or_else(|| self.base_points())
    }
    pub fn line_height(self) -> f32 {
        let base = self.base_line_height();
        crate::theme_look::themed_points(self)
            .map_or(base, |p| (base * p / self.base_points()).round())
    }
    pub const fn base_points(self) -> f32 {
        [9.0, 10.0, 11.0, 12.0, 13.0, 15.0, 17.0][self as usize]
    }
    pub const fn base_line_height(self) -> f32 {
        [11.0, 13.0, 14.0, 15.0, 16.0, 20.0, 22.0][self as usize]
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum FontWeight {
    Regular,
    Medium,
    Semibold,
    Bold,
}

impl FontWeight {
    pub const fn value(self) -> u16 {
        [400, 500, 600, 700][self as usize]
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ShadowLevel {
    pub opacity_dark: f32,
    pub opacity_light: f32,
    pub radius: f32,
    pub offset: [f32; 2],
}

impl ShadowLevel {
    pub const fn opacity(&self, dark: bool) -> f32 {
        if dark {
            self.opacity_dark
        } else {
            self.opacity_light
        }
    }
}

pub mod shadow {
    use super::{DARK, LIGHT, ShadowLevel};

    const fn level(
        opacity_dark: f32,
        opacity_light: f32,
        radius: f32,
        offset: [f32; 2],
    ) -> ShadowLevel {
        ShadowLevel {
            opacity_dark,
            opacity_light,
            radius,
            offset,
        }
    }
    const fn panel_share(share: f32, radius: f32, offset: [f32; 2]) -> ShadowLevel {
        level(
            DARK.panel_shadow_opacity * share,
            LIGHT.panel_shadow_opacity * share,
            radius,
            offset,
        )
    }

    pub const TOOLTIP: ShadowLevel = level(0.15, 0.08, 4.0, [0.0, 1.0]);
    pub const POPOVER: ShadowLevel = level(0.45, 0.16, 18.0, [0.0, 8.0]);
    pub const DIALOG: ShadowLevel = panel_share(1.0, 24.0, [0.0, 10.0]);
    pub const CARD: ShadowLevel = panel_share(0.8, 16.0, [0.0, 6.0]);
    pub const SHEET: ShadowLevel = panel_share(1.0, 20.0, [0.0, 8.0]);
    pub const PEEK: ShadowLevel = panel_share(1.0, 20.0, [0.0, 6.0]);
    pub const COMMAND_BAR_NEAR: ShadowLevel = level(0.08, 0.08, 2.0, [0.0, 0.5]);
    pub const COMMAND_BAR_FAR: ShadowLevel = level(0.04, 0.04, 1.0, [0.0, 2.0]);
}

pub mod hairline {
    pub const PANEL: f32 = 0.5;
    pub const RING: f32 = 0.5;
}

pub mod swatch {
    pub const SIZE: f32 = 20.0;
    pub const INSET: f32 = 2.0;
    pub const RING: f32 = 2.0;
    pub const GAP: f32 = super::space::M;
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct IconButtonSize {
    pub box_size: f32,
    pub glyph: f32,
}

pub mod icon_button {
    use super::IconButtonSize;
    const fn size(box_size: f32, glyph: f32) -> IconButtonSize {
        IconButtonSize { box_size, glyph }
    }
    pub const XS: IconButtonSize = size(20.0, 9.0);
    pub const S: IconButtonSize = size(22.0, 10.0);
    pub const M: IconButtonSize = size(24.0, 11.0);
    pub const L: IconButtonSize = size(26.0, 12.0);
    pub const TOOLBAR: IconButtonSize = size(30.0, 15.0);
}

pub mod pill_height {
    pub const PROMPT: f32 = 28.0;
    pub const M: f32 = 24.0;
    pub const L: f32 = 30.0;
    pub const XL: f32 = 36.0;
}

pub mod sheet_width {
    pub const XS: f32 = 320.0;
    pub const S: f32 = 420.0;
    pub const M: f32 = 440.0;
    pub const L: f32 = 480.0;
    pub const XL: f32 = 560.0;
}

pub mod popover_width {
    pub const S: f32 = 300.0;
    pub const M: f32 = 340.0;
    pub const L: f32 = 360.0;
}

pub mod toast_layout {
    pub const EDGE: f32 = super::space::L;
    pub const CAPSULE_HEIGHT: f32 = 32.0;
    pub const CAPSULE_PAD: f32 = super::space::L;
    pub const CAPSULE_ICON_INSET: f32 = super::space::ML;
    pub const CAPSULE_GAP: f32 = super::space::S;
    pub const STACK_GAP: f32 = super::space::S;
    pub const MAX_WIDTH: f32 = 420.0;
    pub const TWO_ACTION_MAX_WIDTH: f32 = 600.0;
}

pub mod tooltip {
    pub const PAD_X: f32 = 6.5;
    pub const PAD_Y: f32 = 5.0;
    pub const RADIUS: f32 = super::radius::CONTROL;
}

pub const fn concentric(outer: f32, inset: f32) -> f32 {
    let r = outer - inset;
    if r > 0.0 { r } else { 0.0 }
}

pub const fn capsule(height: f32) -> f32 {
    height / 2.0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dark_and_light_roles_mirror_the_shell_tokens() {
        assert_eq!(DARK.text_tab.to_hex(), "#FFFFFFC7");
        assert_eq!(LIGHT.text_tab.to_hex(), "#000000AD");
        assert_eq!(DARK.card.to_hex(), "#12121280");
        assert_eq!(LIGHT.card.to_u8()[3], 178);
        assert_eq!(DARK.panel.to_hex(), "#2A2A2A");
        assert_eq!(LIGHT.ntp_bar_solid.to_hex(), "#FEFFFF");
        const { assert!(DARK.dark && !LIGHT.dark) };
        assert_eq!(roles(true), &DARK);
        assert_eq!(roles(false), &LIGHT);
    }

    #[test]
    fn profile_colors_round_trip_their_keys() {
        for color in ProfileColor::ALL {
            assert_eq!(ProfileColor::from_key(color.key()), Some(color));
            assert_eq!(color.spec().color, color);
            let json = serde_json::to_string(&color).unwrap();
            assert_eq!(json, format!("\"{}\"", color.key()));
        }
        assert_eq!(ProfileColor::from_key("teal"), None);
    }

    #[test]
    fn plum_carries_the_measured_dia_tint_and_power_up() {
        let plum = ProfileColor::Plum.spec();
        assert_eq!(plum.tint.unwrap().to_hex(), "#B25B6B");
        assert_eq!(plum.power_up_color().to_hex(), "#B5556B");
        assert_eq!(
            ProfileColor::Neutral.spec().power_up_color().to_hex(),
            "#808080A6"
        );
        assert_eq!(
            ProfileColor::Blue.spec().power_up_color().to_hex(),
            "#4691C3"
        );
    }

    #[test]
    fn site_toolbar_picks_ink_by_page_color() {
        assert_eq!(site_toolbar_roles(RgbaColor::WHITE), &SITE_TOOLBAR_ON_LIGHT);
        assert_eq!(
            site_toolbar_roles(RgbaColor::hex(0x0F1113)),
            &SITE_TOOLBAR_ON_DARK
        );
    }

    #[test]
    fn shadows_follow_the_panel_share() {
        assert!((shadow::CARD.opacity(true) - 0.4).abs() < 1e-6);
        assert!((shadow::DIALOG.opacity(false) - 0.18).abs() < 1e-6);
        assert_eq!(concentric(12.0, 6.0), 6.0);
        assert_eq!(concentric(4.0, 6.0), 0.0);
    }
}
