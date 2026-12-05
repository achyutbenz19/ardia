macro_rules! named {
    ($kind:ident { $($variant:ident => $name:literal),+ $(,)? }) => {
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
        #[repr(u8)]
        pub enum $kind {
            $($variant),+
        }

        impl $kind {
            pub const ALL: &'static [$kind] = &[$($kind::$variant),+];
            pub const COUNT: usize = Self::ALL.len();

            pub const fn name(self) -> &'static str {
                match self {
                    $($kind::$variant => $name),+
                }
            }

            pub fn from_index(index: usize) -> Option<Self> {
                Self::ALL.get(index).copied()
            }
        }
    };
}

named!(Span {
    OpenMainWindow => "window.open.main",
    OpenSettingsWindow => "window.open.settings",
    OpenOnboardingWindow => "window.open.onboarding",
    OpenLittleWindow => "window.open.little",
    FirstFrameMain => "window.first_frame.main",
    FirstFrameSettings => "window.first_frame.settings",
    FirstFrameOnboarding => "window.first_frame.onboarding",
    FirstFrameLittle => "window.first_frame.little",
    OmniboxQuery => "omnibox.query",
    SessionRestore => "session.restore",
    SessionSave => "session.save",
    SyncCycle => "sync.cycle",
    SyncSave => "sync.save",
    EngineReply => "engine.reply",
    WebkitReply => "webkit.reply",
    ControlRequest => "control.request",
    ControlHandler => "control.handler",
    FaviconDecode => "favicon.decode",
    ImageDecode => "image.decode",
    SettingsQuery => "settings.query",
    Command => "command",
    KeyAction => "action.key",
    MainBusy => "main.busy",
    SidebarDragFrame => "sidebar.drag_frame",
});

named!(FrameSlot {
    Main => "main",
    Settings => "settings",
    Onboarding => "onboarding",
    Little => "little",
});

named!(FrameMetric {
    Layout => "layout",
    Prepaint => "prepaint",
    Paint => "paint",
    Frame => "frame",
    InputToFrame => "input_to_frame",
    Draw => "draw",
    Handoff => "handoff",
});

named!(InputKind {
    Scroll => "scroll",
    Momentum => "momentum",
    Magnify => "magnify",
});

impl FrameSlot {
    pub const fn open_span(self) -> Span {
        match self {
            FrameSlot::Main => Span::OpenMainWindow,
            FrameSlot::Settings => Span::OpenSettingsWindow,
            FrameSlot::Onboarding => Span::OpenOnboardingWindow,
            FrameSlot::Little => Span::OpenLittleWindow,
        }
    }

    pub const fn first_frame_span(self) -> Span {
        match self {
            FrameSlot::Main => Span::FirstFrameMain,
            FrameSlot::Settings => Span::FirstFrameSettings,
            FrameSlot::Onboarding => Span::FirstFrameOnboarding,
            FrameSlot::Little => Span::FirstFrameLittle,
        }
    }

    pub const fn trace_name(self, metric: FrameMetric) -> &'static str {
        macro_rules! row {
            ($s:literal) => {
                [
                    concat!("frame.", $s, ".layout"),
                    concat!("frame.", $s, ".prepaint"),
                    concat!("frame.", $s, ".paint"),
                    concat!("frame.", $s),
                    concat!("frame.", $s, ".input"),
                    concat!("frame.", $s, ".draw"),
                    concat!("frame.", $s, ".handoff"),
                ]
            };
        }
        const NAMES: [[&str; FrameMetric::COUNT]; FrameSlot::COUNT] = [
            row!("main"),
            row!("settings"),
            row!("onboarding"),
            row!("little"),
        ];
        NAMES[self as usize][metric as usize]
    }

    pub const fn input_trace_name(self, kind: InputKind) -> &'static str {
        macro_rules! row {
            ($s:literal) => {
                [
                    concat!("input.", $s, ".scroll"),
                    concat!("input.", $s, ".momentum"),
                    concat!("input.", $s, ".magnify"),
                ]
            };
        }
        const NAMES: [[&str; InputKind::COUNT]; FrameSlot::COUNT] = [
            row!("main"),
            row!("settings"),
            row!("onboarding"),
            row!("little"),
        ];
        NAMES[self as usize][kind as usize]
    }
}

pub fn field_name(name: &str) -> String {
    name.replace('.', "_")
}

impl Span {
    pub const fn is_main_work(self) -> bool {
        !matches!(self, Span::EngineReply | Span::WebkitReply)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_are_unique_and_safe_as_telemetry_fields() {
        let mut seen = std::collections::HashSet::new();
        for span in Span::ALL {
            assert!(seen.insert(span.name()), "{} twice", span.name());
            assert!(
                span.name()
                    .chars()
                    .all(|c| c.is_ascii_lowercase() || c == '.' || c == '_')
            );
            assert_eq!(Span::from_index(*span as usize), Some(*span));
        }
        for slot in FrameSlot::ALL {
            for metric in FrameMetric::ALL {
                assert!(slot.trace_name(*metric).contains(slot.name()));
            }
            for kind in InputKind::ALL {
                let name = slot.input_trace_name(*kind);
                assert!(name.contains(slot.name()) && name.ends_with(kind.name()));
            }
        }
        assert_eq!(field_name("window.open.main"), "window_open_main");
    }
}
