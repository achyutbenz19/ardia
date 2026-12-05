use crate::macros::string_enum;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Scope {
    App,
    Window,
    Page,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum InLittleArdia {
    Allowed,
    Page,
    Off,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Variant {
    pub arg: &'static str,
    pub title: &'static str,
    pub bar_title: Option<&'static str>,
    pub symbol: Option<&'static str>,
    pub keys: &'static [&'static str],
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CommandSpec {
    pub command: Command,
    pub title: &'static str,
    pub bar_title: Option<&'static str>,
    pub symbol: Option<&'static str>,
    pub keys: &'static [&'static str],
    pub scope: Scope,
    pub little_ardia: InLittleArdia,
    pub on_internal_pages: bool,
    pub toggles: Option<&'static str>,
    pub chooses: Option<&'static str>,
    pub variants: &'static [Variant],
}

const fn base_spec(command: Command, title: &'static str) -> CommandSpec {
    CommandSpec {
        command,
        title,
        bar_title: None,
        symbol: None,
        keys: &[],
        scope: Scope::App,
        little_ardia: InLittleArdia::Allowed,
        on_internal_pages: false,
        toggles: None,
        chooses: None,
        variants: &[],
    }
}

const fn var(
    arg: &'static str,
    title: &'static str,
    bar_title: Option<&'static str>,
    symbol: Option<&'static str>,
    keys: &'static [&'static str],
) -> Variant {
    Variant {
        arg,
        title,
        bar_title,
        symbol,
        keys,
    }
}

impl CommandSpec {
    pub fn shown_title(&self, arg: Option<&str>) -> &'static str {
        self.variant(arg).map_or(self.title, |v| v.title)
    }

    pub fn command_bar_title(&self, arg: Option<&str>) -> String {
        let (bar, title) = match self.variant(arg) {
            Some(v) => (v.bar_title, v.title),
            None => (self.bar_title, self.title),
        };
        bar.map_or_else(|| title.trim_end_matches('…').to_owned(), str::to_owned)
    }

    pub fn shown_symbol(&self, arg: Option<&str>) -> Option<&'static str> {
        self.variant(arg).and_then(|v| v.symbol).or(self.symbol)
    }

    pub fn variant(&self, arg: Option<&str>) -> Option<&'static Variant> {
        let arg = arg?;
        self.variants.iter().find(|v| v.arg == arg)
    }
}

pub const SORT_TABS: &[Variant] = &[
    var("site", "Sort Tabs by Site", None, None, &[]),
    var("title", "Sort Tabs by Title", None, None, &[]),
];

const APPEARANCE: &[Variant] = &[
    var(
        "auto",
        "Automatic",
        Some("Use System Appearance"),
        Some("circle.lefthalf.filled"),
        &[],
    ),
    var(
        "light",
        "Light",
        Some("Light Appearance"),
        Some("sun.max"),
        &[],
    ),
    var("dark", "Dark", Some("Dark Appearance"), Some("moon"), &[]),
];
const TAB_LAYOUTS: &[Variant] = &[
    var(
        "sidebarLeft",
        "Sidebar on Left",
        None,
        Some("sidebar.left"),
        &[],
    ),
    var(
        "sidebarRight",
        "Sidebar on Right",
        None,
        Some("sidebar.right"),
        &[],
    ),
    var("top", "Top Tab Bar", None, Some("menubar.rectangle"), &[]),
];
const SELECT_TAB: &[Variant] = &[
    var("1", "Select Tab 1", None, None, &["⌘1"]),
    var("2", "Select Tab 2", None, None, &["⌘2"]),
    var("3", "Select Tab 3", None, None, &["⌘3"]),
    var("4", "Select Tab 4", None, None, &["⌘4"]),
    var("5", "Select Tab 5", None, None, &["⌘5"]),
    var("6", "Select Tab 6", None, None, &["⌘6"]),
    var("7", "Select Tab 7", None, None, &["⌘7"]),
    var("8", "Select Tab 8", None, None, &["⌘8"]),
];
const PINS: &[Variant] = &[
    var("tile", "Move Pinned Tab to Top Apps", None, None, &[]),
    var("row", "Move to Top Apps", None, None, &[]),
];
const BOOKMARKS_BAR: &[Variant] = &[
    var("always", "Always", None, None, &[]),
    var("newTab", "On New Tab Only", None, None, &[]),
    var("never", "Never", None, None, &[]),
];
const SWITCHER: &[Variant] = &[
    var("forward", "Tab Switcher (forward)", None, None, &["⌃⇥"]),
    var("backward", "Tab Switcher (backward)", None, None, &["⌃⇧⇥"]),
];
const AUTOFILL: &[Variant] = &[
    var("contact", "Contact…", None, None, &[]),
    var("passwords", "Passwords…", None, None, &[]),
    var("creditCard", "Credit Card…", None, None, &[]),
];

macro_rules! apply_spec {
    ($s:expr,) => { $s };
    ($s:expr, bar($v:expr) $(, $($r:tt)*)?) => {
        apply_spec!(CommandSpec { bar_title: Some($v), ..$s }, $($($r)*)?)
    };
    ($s:expr, sym($v:expr) $(, $($r:tt)*)?) => {
        apply_spec!(CommandSpec { symbol: Some($v), ..$s }, $($($r)*)?)
    };
    ($s:expr, keys($($k:expr),+) $(, $($r:tt)*)?) => {
        apply_spec!(CommandSpec { keys: &[$($k),+], ..$s }, $($($r)*)?)
    };
    ($s:expr, win $(, $($r:tt)*)?) => {
        apply_spec!(CommandSpec { scope: Scope::Window, ..$s }, $($($r)*)?)
    };
    ($s:expr, page $(, $($r:tt)*)?) => {
        apply_spec!(CommandSpec { scope: Scope::Page, little_ardia: InLittleArdia::Page, ..$s }, $($($r)*)?)
    };
    ($s:expr, little_page $(, $($r:tt)*)?) => {
        apply_spec!(CommandSpec { little_ardia: InLittleArdia::Page, ..$s }, $($($r)*)?)
    };
    ($s:expr, off $(, $($r:tt)*)?) => {
        apply_spec!(CommandSpec { little_ardia: InLittleArdia::Off, ..$s }, $($($r)*)?)
    };
    ($s:expr, win_off $(, $($r:tt)*)?) => {
        apply_spec!(CommandSpec { scope: Scope::Window, little_ardia: InLittleArdia::Off, ..$s }, $($($r)*)?)
    };
    ($s:expr, internal $(, $($r:tt)*)?) => {
        apply_spec!(CommandSpec { on_internal_pages: true, ..$s }, $($($r)*)?)
    };
    ($s:expr, toggles($v:expr) $(, $($r:tt)*)?) => {
        apply_spec!(CommandSpec { toggles: Some($v), ..$s }, $($($r)*)?)
    };
    ($s:expr, chooses($k:expr, $vs:expr) $(, $($r:tt)*)?) => {
        apply_spec!(CommandSpec { chooses: Some($k), variants: $vs, ..$s }, $($($r)*)?)
    };
    ($s:expr, variants($vs:expr) $(, $($r:tt)*)?) => {
        apply_spec!(CommandSpec { variants: $vs, ..$s }, $($($r)*)?)
    };
}

macro_rules! define_commands {
    ($($variant:ident = $key:literal, $title:literal $(=> $($opt:ident $(($($arg:expr),+))?),+)?;)+) => {
        string_enum!(Command { $($variant = $key),+ } default NewTab);
        pub const COMMANDS: &[CommandSpec] = &[
            $(apply_spec!(base_spec(Command::$variant, $title), $($($opt $(($($arg),+))?),+)?)),+
        ];
    };
}

define_commands! {
    NewTab = "newTab", "New Tab" => sym("plus"), keys("⌘T");
    NewWindow = "newWindow", "New Window" => sym("macwindow"), keys("⌘N");
    NewIncognitoWindow = "newIncognitoWindow", "New Incognito Window" => sym("eyeglasses"), keys("⇧⌘N");
    NewLittleArdia = "newLittleArdia", "New Little Ardia Window" => keys("⌥⌘N");
    ToggleOpenLinksInLittleArdia = "toggleOpenLinksInLittleArdia", "Open Links from Other Apps in Main Window";
    ReopenClosedTab = "reopenClosedTab", "Reopen Closed Tab" => sym("arrow.uturn.backward"), keys("⇧⌘T"), little_page;
    ReopenClosedWindow = "reopenClosedWindow", "Reopen Closed Window";
    RestoreClosed = "restoreClosed", "Restore Closed" => little_page;
    ClearRecentlyClosed = "clearRecentlyClosed", "Clear Recently Closed" => sym("trash");
    FocusCommandBar = "focusCommandBar", "Open Command Bar" => keys("⌘L", "⌃F5"), win;
    CloseTab = "closeTab", "Close Tab" => sym("xmark"), keys("⌘W"), win;
    CloseAllTabs = "closeAllTabs", "Close All Tabs" => sym("xmark.square"), keys("⇧⌘K"), win_off;
    CloseDuplicateTabs = "closeDuplicateTabs", "Close Duplicate Tabs" => sym("square.on.square"), win_off;
    Print = "print", "Print…" => sym("printer"), keys("⌘P"), page;
    CopyUrl = "copyUrl", "Copy URL" => sym("link"), keys("⇧⌘C"), page, internal;
    CopyUrlAsMarkdown = "copyUrlAsMarkdown", "Copy URL as Markdown" => sym("link"), keys("⌥⇧⌘C"), page, internal;
    FindInPage = "findInPage", "Find…" => bar("Find in Page"), sym("text.magnifyingglass"), keys("⌘F"), page;
    FindNext = "findNext", "Find Next" => keys("⌘G"), page;
    FindPrevious = "findPrevious", "Find Previous" => keys("⇧⌘G"), page;
    HideElement = "hideElement", "Hide Element…" => bar("Hide an Element on This Page"), sym("eye.slash"), keys("⇧⌘H"), page;
    ShowHiddenElements = "showHiddenElements", "Hidden Elements on This Site…" => bar("Show Hidden Elements on This Site"), sym("eye"), keys("⇧⌘U"), page;
    Capture = "capture", "Capture…" => bar("Capture Part of Page"), sym("camera.viewfinder"), keys("⇧⌘2", "⌘@"), page;
    CaptureVisiblePage = "captureVisiblePage", "Capture Visible Page" => sym("camera.viewfinder"), keys("⇧⌘1", "⌘!"), page;
    CaptureFullPage = "captureFullPage", "Capture Full Page" => sym("camera.viewfinder"), page;
    SetAppearance = "setAppearance", "Appearance" => chooses("appearance", APPEARANCE);
    Reload = "reload", "Refresh" => bar("Reload Page"), sym("arrow.clockwise"), keys("⌘R"), page;
    ForceReload = "forceReload", "Force Refresh the Page" => bar("Force Reload Page"), sym("arrow.clockwise"), keys("⇧⌘R"), page;
    ToggleTabLayout = "toggleTabLayout", "Show Tabs in Sidebar" => keys("⇧⌘S"), win_off;
    SetTabLayout = "setTabLayout", "Tab Layout" => win_off, variants(TAB_LAYOUTS);
    ToggleSidebarSide = "toggleSidebarSide", "Sidebar on Right" => sym("sidebar.right"), off;
    ToggleSidebar = "toggleSidebar", "Auto-Hide Tabs" => sym("sidebar.left"), keys("⌘S", "⇧⌘L", "⇧⌘F"), win_off;
    ToggleCompactToolbar = "toggleCompactToolbar", "Compact Toolbar" => sym("rectangle.compress.vertical"), toggles("compactToolbar"), off;
    TogglePinnedFold = "togglePinnedFold", "Collapse Pinned Tabs" => sym("rectangle.compress.vertical"), win_off;
    OpenSplitPane = "openSplitPane", "Open Split Pane" => keys("⌃⇧=", "⌃+"), win_off;
    OpenSplitPaneBelow = "openSplitPaneBelow", "Open Split Pane Below" => keys("⌃⇧-", "⌃_"), win_off;
    UseSelectionForFind = "useSelectionForFind", "Use Selection for Find" => keys("⌘E"), page;
    FindAndReplace = "findAndReplace", "Find and Replace…" => keys("⌥⌘F"), page;
    JumpToSelection = "jumpToSelection", "Jump to Selection" => keys("⌘J"), page;
    FocusNextPane = "focusNextPane", "Focus Next Split Pane" => keys("⌃⇧]", "⌃}"), off;
    FocusPreviousPane = "focusPreviousPane", "Focus Previous Split Pane" => keys("⌃⇧[", "⌃{"), off;
    MoveSplitPaneLeft = "moveSplitPaneLeft", "Move Split Pane Left" => keys("⌃⌥←"), win_off;
    MoveSplitPaneRight = "moveSplitPaneRight", "Move Split Pane Right" => keys("⌃⌥→"), win_off;
    MoveSplitPaneUp = "moveSplitPaneUp", "Move Split Pane Up" => keys("⌃⌥↑"), win_off;
    MoveSplitPaneDown = "moveSplitPaneDown", "Move Split Pane Down" => keys("⌃⌥↓"), win_off;
    ToggleFullUrl = "toggleFullUrl", "Show Full URL" => sym("text.alignleft"), toggles("showFullUrl"), off;
    ToggleJavaScriptFromAppleEvents = "toggleJavaScriptFromAppleEvents", "Allow JavaScript from Apple Events" => toggles("allowJavaScriptFromAppleEvents");
    ToggleAddressBar = "toggleAddressBar", "Show Address Bar in Sidebar" => off;
    ToggleMinimalism = "toggleMinimalism", "Minimalism Mode" => bar("Toggle Minimalism Mode"), sym("rectangle.leftthird.inset.filled"), keys("⌃⌘M"), toggles("minimalismMode"), off;
    Cast = "cast", "Cast…" => little_page;
    ZoomReset = "zoomReset", "Zoom to Actual Size" => bar("Actual Size"), sym("1.magnifyingglass"), keys("⌘0"), page;
    ZoomIn = "zoomIn", "Zoom In" => sym("plus.magnifyingglass"), keys("⌘+", "⌘="), page;
    ZoomOut = "zoomOut", "Zoom Out" => sym("minus.magnifyingglass"), keys("⌘-"), page;
    DevTools = "devTools", "Developer Tools" => sym("hammer"), keys("⌥⌘I"), page;
    ToggleDevTools = "toggleDevTools", "Toggle Developer Tools" => keys("F12"), page;
    JavaScriptConsole = "javaScriptConsole", "JavaScript Console" => keys("⌥⌘J"), page;
    InspectElements = "inspectElements", "Inspect Elements" => keys("⌥⌘C"), page;
    ViewSource = "viewSource", "View Source" => keys("⌥⌘U"), page;
    Back = "back", "Go Back" => keys("⌘[", "⌘←"), win, little_page;
    Forward = "forward", "Go Forward" => keys("⌘]", "⌘→"), win, little_page;
    NextTab = "nextTab", "Next Tab" => keys("⇧⌘]", "⌘}", "⌃⇟", "⌥⌘↓"), win_off;
    PreviousTab = "previousTab", "Previous Tab" => keys("⇧⌘[", "⌘{", "⌃⇞", "⌥⌘↑"), win_off;
    SelectTab = "selectTab", "Select Tab" => win_off, variants(SELECT_TAB);
    SelectLastTab = "selectLastTab", "Select Last Tab" => keys("⌘9"), win_off;
    TogglePin = "togglePin", "Move to Top Apps" => sym("pin"), win_off, variants(PINS);
    TogglePinnedRow = "togglePinnedRow", "Move to Pinned" => keys("⌥⇧⌘D"), win_off;
    DuplicateTab = "duplicateTab", "Duplicate" => bar("Duplicate Tab"), sym("plus.square.on.square"), win_off;
    MoveTabToProfile = "moveTabToProfile", "Move Tab to Profile" => win_off;
    MoveTabToWindow = "moveTabToWindow", "Move Tab to Window" => win_off;
    BookmarkPage = "bookmarkPage", "Add to Bookmarks…" => sym("bookmark"), keys("⌘D"), page, internal;
    AddBookmarkToFolder = "addBookmarkToFolder", "Add Bookmark to Folder" => page, internal;
    OpenBookmark = "openBookmark", "Open Bookmark" => win, little_page;
    AddFolderToSidebar = "addFolderToSidebar", "Add Folder to Sidebar";
    RestoreArcFolders = "restoreArcFolders", "Restore Arc Folders";
    ToggleMute = "toggleMute", "Mute Tab" => sym("speaker.slash"), page;
    TogglePageEngine = "togglePageEngine", "Open Page in WebKit";
    ToggleReader = "toggleReader", "Show Reader" => bar("Toggle Reading Mode"), sym("doc.plaintext"), keys("⌥⌘R"), page;
    Downloads = "downloads", "Downloads" => sym("arrow.down.circle"), keys("⇧⌘J", "⌥⌘L"), win, little_page;
    MergeAllWindows = "mergeAllWindows", "Merge All Windows" => sym("rectangle.stack"), win_off;
    SwitchProfile = "switchProfile", "Switch Profile" => win;
    NextProfile = "nextProfile", "Next Profile" => keys("⌥⌘→"), win;
    PreviousProfile = "previousProfile", "Previous Profile" => keys("⌥⌘←"), win;
    NewProfile = "newProfile", "New Profile…" => sym("person.crop.circle.badge.plus");
    OpenSettings = "openSettings", "Settings…" => sym("gearshape"), keys("⌘,");
    ImportBrowserData = "importBrowserData", "Import from Another Browser…" => bar("Import Browser Data"), sym("square.and.arrow.down");
    ShowHistory = "showHistory", "Show History…" => bar("History"), sym("clock"), keys("⌘Y");
    ClearBrowsingData = "clearBrowsingData", "Clear Browsing Data…" => sym("trash"), keys("⇧⌘⌫");
    ManageBookmarks = "manageBookmarks", "Manage Bookmarks" => bar("Bookmarks"), sym("book"), keys("⌥⌘B");
    ExportBookmarks = "exportBookmarks", "Export Bookmarks…" => sym("square.and.arrow.up");
    BookmarkAllTabs = "bookmarkAllTabs", "Bookmark All Tabs…" => keys("⇧⌘D"), off;
    SetBookmarksBar = "setBookmarksBar", "Show Bookmarks Bar" => chooses("bookmarksBar", BOOKMARKS_BAR), off;
    ToggleBookmarksBar = "toggleBookmarksBar", "Toggle Bookmarks Bar" => sym("menubar.rectangle"), keys("⇧⌘B"), off;
    NewTabInGroup = "newTabInGroup", "New Tab in Group" => keys("⌥⌘T", "⌃⌘C"), win_off;
    NewGroupWithTabs = "newGroupWithTabs", "New Group with Tab" => sym("folder.badge.plus"), keys("⌃⌘N", "⌃⌘P"), win_off;
    CleanUpTabs = "cleanUpTabs", "Clean Up Tabs" => sym("sparkles"), keys("⌥⌘K"), win_off;
    TidyPins = "tidyPins", "Tidy Pins" => sym("sparkles");
    SortTabs = "sortTabs", "Sort Tabs" => sym("arrow.up.arrow.down"), win_off, variants(SORT_TABS);
    SearchTabs = "searchTabs", "Search Tabs…" => sym("magnifyingglass"), keys("⇧⌘A"), win_off;
    RenameTab = "renameTab", "Rename…" => bar("Rename Tab"), sym("pencil"), win_off;
    ChangeTabIcon = "changeTabIcon", "Change Icon…" => win_off;
    ReturnToPinnedUrl = "returnToPinnedUrl", "Back to Pinned URL" => keys("⌘↩"), win_off;
    TabSwitcher = "tabSwitcher", "Tab Switcher" => win_off, variants(SWITCHER);
    Share = "share", "Share…" => sym("square.and.arrow.up"), keys("⌥⌘S"), page;
    ReportProblem = "reportProblem", "Report a Problem…" => keys("⌥⇧⌘I");
    KeyboardShortcuts = "keyboardShortcuts", "Keyboard Shortcuts" => sym("keyboard");
    CopyDiagnostics = "copyDiagnostics", "Copy Diagnostics";
    CopyLastFreeze = "copyLastFreeze", "Copy Last Freeze";
    ToolTour = "toolTour", "Tool Tour";
    VideoTour = "videoTour", "Video Tour";
    ReleaseNotes = "releaseNotes", "Release Notes";
    ShowOnboarding = "showOnboarding", "Show Onboarding";
    TaskManager = "taskManager", "Task Manager";
    OpenExtension = "openExtension", "Open Extension" => little_page;
    AddExtension = "addExtension", "Add Extension…" => little_page;
    ManageExtensions = "manageExtensions", "Manage Extensions…";
    PinExtensions = "pinExtensions", "Pin Extensions…";
    ManagePlugins = "managePlugins", "Plugins…" => sym("puzzlepiece.extension");
    Autofill = "autofill", "Autofill" => little_page, variants(AUTOFILL);
    OpenFile = "openFile", "Open File…" => keys("⌘O");
    SavePage = "savePage", "Save Page As…" => page;
    EmailPageLocation = "emailPageLocation", "Email Page Location" => keys("⇧⌘I"), page;
    PrintWithSystemDialog = "printWithSystemDialog", "Print Using System Dialog…" => keys("⌥⌘P"), page;
    Stop = "stop", "Stop" => keys("⌘."), page;
    CaretBrowsing = "caretBrowsing", "Caret Browsing" => keys("F7"), page;
    MoveTabDown = "moveTabDown", "Move Tab Down" => keys("⌃⇧⇟"), win_off;
    MoveTabUp = "moveTabUp", "Move Tab Up" => keys("⌃⇧⇞"), win_off;
    CloseTabGroup = "closeTabGroup", "Close Group" => keys("⌃⌘W"), win_off;
    OpenProfileMenu = "openProfileMenu", "Show Profiles Menu" => keys("⇧⌘M"), win;
    OpenPeekAsTab = "openPeekAsTab", "Open as Tab" => sym("arrow.up.left.and.arrow.down.right"), win_off;
    ClosePeek = "closePeek", "Close Peek" => win_off;
    UndoClearTabs = "undoClearTabs", "Undo Clear" => win_off;
    Quit = "std:quit:", "Quit Ardia" => keys("⌘Q");
    Hide = "std:hide:", "Hide Ardia" => keys("⌘H");
    HideOthers = "std:hideOtherApplications:", "Hide Others" => keys("⌥⌘H");
    ShowAll = "std:unhideAllApplications:", "Show All";
    CloseWindow = "std:closeWindow:", "Close Window" => keys("⇧⌘W");
    Undo = "std:undo:", "Undo" => keys("⌘Z");
    Redo = "std:redo:", "Redo" => keys("⇧⌘Z");
    Cut = "std:cut:", "Cut" => keys("⌘X");
    Copy = "std:copy:", "Copy" => keys("⌘C");
    Paste = "std:paste:", "Paste" => keys("⌘V");
    PasteAndMatchStyle = "std:pasteAndMatchStyle:", "Paste and Match Style" => keys("⇧⌘V", "⌥⇧⌘V");
    SelectAll = "std:selectAll:", "Select All" => keys("⌘A");
    ToggleFullScreen = "std:toggleFullScreen:", "Enter Full Screen" => keys("🌐F", "⌃⌘F");
    Minimize = "std:performMiniaturize:", "Minimize" => keys("⌘M");
    MinimizeAll = "std:miniaturizeAll:", "Minimize All" => keys("⌥⌘M");
    Zoom = "std:performZoom:", "Zoom";
    ArrangeInFront = "std:arrangeWindowsInFront:", "Arrange in Front";
}

pub const DESKTOP_KEYS: &[(&str, &[&str])] = &[
    ("focusCommandBar", &["⌘L", "F6", "⌥D"]),
    ("reload", &["⌘R", "F5"]),
    ("forceReload", &["⇧⌘R", "⇧F5"]),
    ("devTools", &["⇧⌘I", "⌥⌘I"]),
    ("emailPageLocation", &[]),
    ("jumpToSelection", &[]),
    ("downloads", &["⌘J", "⌥⌘L"]),
    ("javaScriptConsole", &["⇧⌘J", "⌥⌘J"]),
    ("zoomIn", &["⌘=", "⇧⌘=", "⌘+"]),
    ("openSplitPane", &["⌘\\"]),
    ("back", &["⌘[", "⌥←"]),
    ("forward", &["⌘]", "⌥→"]),
    ("nextTab", &["⇧⌘]", "⌘⇟", "⌥⌘↓"]),
    ("previousTab", &["⇧⌘[", "⌘⇞", "⌥⌘↑"]),
    ("openSplitPaneBelow", &["⇧⌘\\"]),
    ("moveSplitPaneLeft", &["⌥⇧←"]),
    ("moveSplitPaneRight", &["⌥⇧→"]),
    ("moveSplitPaneUp", &["⌥⇧↑"]),
    ("moveSplitPaneDown", &["⌥⇧↓"]),
    ("tabSwitcher:forward", &["⌘⇥"]),
    ("tabSwitcher:backward", &["⇧⌘⇥"]),
    ("std:quit:", &["⇧⌘Q"]),
    ("std:toggleFullScreen:", &["F11"]),
    ("std:hide:", &[]),
    ("std:hideOtherApplications:", &[]),
    ("std:unhideAllApplications:", &[]),
    ("std:performMiniaturize:", &[]),
    ("std:miniaturizeAll:", &[]),
];

impl Command {
    pub fn spec(self) -> &'static CommandSpec {
        &COMMANDS[self as usize]
    }

    pub fn acts_on_peek(self) -> bool {
        use Command::*;
        const PEEK: &[Command] = &[
            Reload,
            ForceReload,
            Stop,
            Back,
            Forward,
            ZoomIn,
            ZoomOut,
            ZoomReset,
            DevTools,
            ToggleDevTools,
            JavaScriptConsole,
            InspectElements,
            ViewSource,
            HideElement,
            ToggleMute,
            CopyUrl,
            CopyUrlAsMarkdown,
            Cast,
            Share,
            Print,
            SavePage,
            PrintWithSystemDialog,
            ToggleReader,
            FindInPage,
            FindAndReplace,
            UseSelectionForFind,
            FindNext,
            FindPrevious,
        ];
        PEEK.contains(&self)
    }

    pub fn id(self) -> &'static str {
        self.key()
    }

    pub fn title(self, arg: Option<&str>) -> &'static str {
        self.spec().shown_title(arg)
    }

    pub fn parse_id(id: &str) -> Option<(Command, Option<&str>)> {
        if let Some(command) = Command::from_key(id) {
            return Some((command, None));
        }
        let (name, arg) = id.split_once(':')?;
        Some((Command::from_key(name)?, Some(arg)))
    }

    pub fn is_app_wide(self) -> bool {
        self.spec().scope == Scope::App
    }

    pub fn allowed_in_little_ardia(self) -> bool {
        self.spec().little_ardia != InLittleArdia::Off
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_command_has_its_spec_at_its_own_index() {
        assert_eq!(COMMANDS.len(), Command::ALL.len());
        for (i, &command) in Command::ALL.iter().enumerate() {
            assert_eq!(COMMANDS[i].command, command, "{command:?}");
            assert_eq!(command.spec().command, command);
        }
    }

    #[test]
    fn titles_variants_and_ids() {
        assert_eq!(Command::NewTab.title(None), "New Tab");
        assert_eq!(Command::SelectTab.title(Some("3")), "Select Tab 3");
        assert_eq!(
            Command::SetAppearance
                .spec()
                .command_bar_title(Some("dark")),
            "Dark Appearance"
        );
        assert_eq!(Command::Print.spec().command_bar_title(None), "Print");
        assert_eq!(
            Command::FindInPage.spec().command_bar_title(None),
            "Find in Page"
        );
        assert_eq!(
            Command::SetAppearance.spec().shown_symbol(Some("light")),
            Some("sun.max")
        );
        assert_eq!(
            Command::parse_id("selectTab:4"),
            Some((Command::SelectTab, Some("4")))
        );
        assert_eq!(Command::parse_id("std:quit:"), Some((Command::Quit, None)));
        assert_eq!(
            Command::parse_id("switchProfile:p-1"),
            Some((Command::SwitchProfile, Some("p-1")))
        );
        assert_eq!(Command::parse_id("nope"), None);
        assert!(Command::OpenSettings.is_app_wide());
        assert!(!Command::CloseAllTabs.allowed_in_little_ardia());
        assert_eq!(
            Command::ToggleMinimalism.spec().toggles,
            Some("minimalismMode")
        );
    }

    #[test]
    fn desktop_overrides_name_real_ids() {
        for (id, _) in DESKTOP_KEYS {
            assert!(Command::parse_id(id).is_some(), "{id}");
        }
    }
}
