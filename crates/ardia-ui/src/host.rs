use std::collections::HashMap;
use std::sync::Arc;

use ardia_engine::{
    DevToolsLayout, DownloadCommand, NativeViewHandle, PageFrame, PermissionResult, Rect,
};
use ardia_state::air_traffic::SourceApp;
use ardia_state::downloads::TrashRequest;
use ardia_state::live::{LiveCommand, LiveState};
use ardia_state::model::PageEngine;
use ardia_state::new_tab_extensions::NewTabChoice;
use ardia_state::ntp_extras::{NtpExtras, NtpExtrasChange};
use ardia_state::omnibox::providers::{PluginProvider, ProviderRow};
use ardia_state::settings::EngineMode;
use ardia_state::shortcuts::Modifiers;
use ardia_state::{Action, BrowserStore, ProfileId, TabId, WindowId};
use ardia_telemetry::{AskPlacement, SharingSource};
use ardia_theme::IconTheme;
use futures::channel::{mpsc, oneshot};
use gpui::{AnyWindowHandle, App, ExternalWindowHandle, Image, RenderImage, Window};

use crate::host_data::{
    CaptureBadge, CastPanel, CastRouteInfo, ExtensionInstallView, ExtensionList,
    ExtensionPopupView, HostSignal, ImportBrowser, ImportPlan, ImportProgress, MediaCapture,
    SidePanelView, SyncStatus,
};
use crate::icon_picker::symbols::SymbolRequest;
use crate::live::{CalendarCommand, CalendarView};
use crate::media::session::{MediaAction, Session};
use crate::media::share::{DisplayRequest, DisplaySource, TabShare};
use crate::ntp::power_up::{PowerUpFrame, PowerUpRequest};
use crate::pages::reader::ReaderStatus;
use crate::plugins::PluginHost;
use crate::primitives::favicon::{Favicon, FaviconInker};
use crate::report::state::{ReportCommand, ReportView};
use crate::settings::automations::{AppLink, AutomationRulesView, ConnectProgress, LiveConnect};
use crate::settings::data::{CallReply, SettingsCall, SettingsQuery};
use crate::settings::engines::PasskeyAccess;
use crate::sidebar::edge_peek::{SidebarEdgeSink, SidebarEdgeWatch};
use crate::site::model::{
    ContentBlockerCommand, ContentBlockerView, PageSelection, TranslateLanguage, TranslateView,
};
use crate::site::{SiteAnswer, SitePage, SitePanel};
use crate::sync_api::{SyncAction, SyncAnswer, SyncReply};
use crate::window::capture::{CaptureRect, CaptureShown};
use crate::window::page_overlays::{NavigationStep, PageOverlay, ProgramControl};
use crate::window::swipe_overlay::{PageSwipe, SwipeHaptic};
use crate::window::swipe_tracker::ScrollInput;

pub const SETTINGS_WINDOW_ID: &str = "settings";

fn ready<T>(value: T) -> oneshot::Receiver<T> {
    let (tx, rx) = oneshot::channel();
    let _ = tx.send(value);
    rx
}

#[derive(Clone, Debug)]
pub struct HostTabView {
    pub tab_id: TabId,
    pub page_view: Option<NativeViewHandle>,
    pub devtools_view: Option<NativeViewHandle>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RetiringPage {
    pub view: NativeViewHandle,
    pub above: bool,
}

#[derive(Clone, Debug, Default)]
pub struct OpenWindowTarget {
    pub window_id: WindowId,
    pub host_window: Option<ExternalWindowHandle>,
    pub background: bool,
}

macro_rules! host_defaults {
    ($(fn $fn:ident(&$this:ident $(, $arg:ident: $ty:ty)*) $(-> $ret:ty)? $(= $val:expr)?;)*) => {
        $(
            #[allow(unused_variables)]
            fn $fn(&$this $(, $arg: $ty)*) $(-> $ret)? {
                $($val)?
            }
        )*
    };
}

pub trait UiHost: Send + Sync + 'static {
    fn store(&self) -> &Arc<BrowserStore>;
    fn dispatch(&self, action: Action);
    fn navigate(&self, window_id: WindowId, tab_id: TabId, input: String);
    fn go_back(&self, tab_id: TabId);
    fn go_forward(&self, tab_id: TabId);
    fn reload(&self, tab_id: TabId, ignore_cache: bool);
    fn stop_loading(&self, tab_id: TabId);
    fn set_muted(&self, tab_id: TabId, muted: bool);
    fn set_zoom(&self, tab_id: TabId, factor: f64);
    fn zoom_step(&self, tab_id: TabId, direction: i32);
    fn find_in_page(&self, tab_id: TabId, query: String, forward: bool);
    fn stop_finding(&self, tab_id: TabId);
    fn toggle_devtools(&self, tab_id: TabId);
    fn enter_pip(&self, tab_id: TabId);
    fn show_cast(&self, tab_id: TabId);
    fn share_tab(&self, tab_id: TabId);
    fn copy_screenshot(&self, tab_id: TabId);
    fn tab_native_views(&self, tab_id: TabId) -> Option<HostTabView>;
    fn icon_theme_for(&self, tab_id: TabId) -> Option<IconTheme>;
    fn download_command(&self, download_id: String, command: DownloadCommand);
    fn reveal_path(&self, path: String);
    fn resolve_permission(&self, request_id: String, result: PermissionResult, remember: bool);
    fn resolve_password_prompt(
        &self,
        tab_id: TabId,
        action: String,
        username: Option<String>,
        password: Option<String>,
    );
    fn resolve_autofill_prompt(&self, tab_id: TabId, prompt_id: i64, action: String);
    fn execute_extension_action(&self, tab_id: TabId, extension_id: String);
    fn open_little_ardia_in_main(&self, window_id: WindowId);
    fn open_utility_window(&self, kind: UtilityWindowKind);
    fn start_import(&self, source: String, profile_id: ProfileId);
    fn request_window_close(&self, window_id: WindowId);
    fn register_gpui_window(&self, window_id: WindowId, handle: AnyWindowHandle);
    fn unregister_gpui_window(&self, window_id: WindowId);

    host_defaults! {
        fn sleep_tabs_from_menu(&self, tabs: Vec<TabId>) = self.dispatch(Action::SleepTabs { tabs });
        fn note_typed_navigation(&self, tab_id: &TabId, url: &str);
        fn note_bar_load(&self, tab_id: &TabId);
        fn is_launch_card(&self, tab_id: &TabId) -> bool = false;
        fn tracks_page_slots(&self) -> bool = false;
        fn page_slots(
            &self,
            window: WindowId,
            frames: Vec<(TabId, Rect)>,
            holes: Vec<(TabId, ardia_engine::PageHole)>
        );
        fn devtools_layout(&self, tab_id: TabId, size: [f32; 2]) -> Option<DevToolsLayout> = None;
        fn toast_command(&self, command: &str) -> bool = false;
        fn toast_copied_url(&self, tab: TabId, message: String) -> bool = false;
        fn awaits_first_page(&self, tab: &TabId) -> bool = false;
        fn resolve_shown_password_prompt(&self, tab_id: TabId, generation: u64, action: String, username: Option<String>, password: Option<String>) = self.resolve_password_prompt(tab_id, action, username, password);
        fn raise_window(&self, window_id: WindowId);
        fn settings_pane_shown(&self, pane: Option<&'static str>);
        fn replace_in_page(&self, tab_id: TabId, query: String, replacement: String, all: bool);
        fn replace_note(&self, tab_id: &TabId) -> Option<ReplaceNote> = None;
        fn host_signal(&self) -> Option<&HostSignal> = None;
        fn extensions(&self, window_id: &WindowId) -> ExtensionList = ExtensionList::default();
        fn new_tab_home(&self, window_id: &WindowId) -> NewTabChoice = NewTabChoice::without_extensions(&self.store().snapshot().settings);
        fn settle_new_tab_home(&self, window_id: &WindowId, tab_id: &TabId);
        fn cancel_late_new_tab_home(&self, tab_id: &TabId);
        fn open_home_window(&self, profile: Option<ProfileId>) = self.dispatch(Action::OpenWindow { kind: ardia_state::windows::WindowKind::Main, profile, url: NewTabChoice::without_extensions(&self.store().snapshot().settings).url, frame: None });
        fn set_extension_pinned(&self, window_id: WindowId, extension_id: String, pinned: bool);
        fn extension_popup(&self, window_id: &WindowId) -> Option<ExtensionPopupView> = None;
        fn close_extension_popup(&self, window_id: WindowId);
        fn remove_extension(&self, window_id: WindowId, extension_id: String);
        fn cast_panel(&self, tab_id: &TabId) -> Option<CastPanel> = None;
        fn start_casting(&self, tab_id: TabId, device_id: String);
        fn stop_casting(&self, tab_id: TabId, device_id: String);
        fn set_cast_source(&self, tab_id: TabId, screen: bool);
        fn casting(&self, window_id: &WindowId) -> bool = !self.cast_routes(window_id).is_empty();
        fn cast_routes(&self, window_id: &WindowId) -> Vec<CastRouteInfo> = Vec::new();
        fn stop_cast_route(&self, route_id: String);
        fn move_extension(&self, window_id: WindowId, extension_id: String, to: usize);
        fn side_panel(&self, window_id: &WindowId) -> Option<SidePanelView> = None;
        fn toggle_side_panel(&self, window_id: WindowId, extension_id: String);
        fn close_side_panel(&self, window_id: WindowId);
        fn side_panel_wanted(&self, window_id: &WindowId) -> bool = self.side_panel(window_id).is_some();
        fn extension_install(&self, window_id: &WindowId) -> Option<ExtensionInstallView> = None;
        fn resolve_extension_install(&self, request_id: String, accepted: bool);
        fn pin_dialog_open(&self, window_id: &WindowId) -> bool = false;
        fn set_pin_dialog(&self, window_id: WindowId, open: bool);
        fn install_crx(&self, window_id: WindowId, path: String);
        fn tab_capture(&self, tab_id: &TabId) -> Option<CaptureBadge> = None;
        fn media_session(&self, tab_id: &TabId) -> Option<Session> = None;
        fn media_action(&self, tab_id: TabId, action: MediaAction);
        fn dismiss_player(&self, tab_id: TabId);
        fn hover_player_waits_for_playback(&self, tab_id: &TabId) -> bool = false;
        fn menu_bar_shown_over(&self, window: &gpui::Window) -> bool = false;
        fn shows_mini_player(&self, tab_id: &TabId) -> bool = false;
        fn sidebar_player_tab(&self, window_id: &WindowId, profile_id: &ProfileId) -> Option<TabId> = None;
        fn media_pip_open(&self, tab_id: &TabId) -> bool = false;
        fn display_request(&self, tab_id: &TabId) -> Option<DisplayRequest> = None;
        fn answer_display_request(&self, tab_id: TabId, source: Option<String>, audio: bool);
        fn share_tab_with(&self, tab_id: TabId, shared: TabId, audio: bool);
        fn display_sources(&self) -> Vec<DisplaySource> = Vec::new();
        fn screen_recording_allowed(&self) -> bool = false;
        fn request_screen_recording(&self);
        fn display_thumbnails(&self, ids: &[String], width: f64, picker: &str) -> HashMap<String, Arc<Image>> = HashMap::new();
        fn share_bar(&self, tab_id: &TabId) -> Option<(TabId, TabShare)> = None;
        fn stop_sharing(&self, capturer: TabId);
        fn share_instead(&self, capturer: TabId, tab_id: TabId);
        fn dismiss_share_bar(&self, capturer: TabId, tab_id: TabId);
        fn pip_window_is_key(&self) -> bool = false;
        fn toggle_media_pip(&self, tab_id: TabId) = self.enter_pip(tab_id);
        fn import_progress(&self) -> Option<ImportProgress> = None;
        fn import_browsers(&self) -> Option<Vec<ImportBrowser>> = Some(Vec::new());
        fn refresh_import_browsers(&self);
        fn run_import(&self, plan: ImportPlan);
        fn cancel_import(&self);
        fn forget_import_keys(&self);
        fn safari_access(&self) -> bool = false;
        fn unlock_import(&self, browser_id: String, browser_name: String) -> oneshot::Receiver<Result<(), String>> = ready(Ok(()));
        fn browser_icon(&self, browser_id: &str, points: f32) -> Option<Arc<Image>> = None;
        fn app_icon_for_pid(&self, pid: i32, points: f32) -> Option<Arc<Image>> = None;
        fn tab_preview(&self, tab_id: &TabId) -> Option<Arc<Image>> = None;
        fn open_full_disk_access_settings(&self);
        fn open_extension_store_pages(&self, profile_id: ProfileId, urls: Vec<String>);
        fn note_store_pages_opened(&self);
        fn note_theme_preset(&self, event: ThemePresetEvent);
        fn sync_status(&self) -> SyncStatus = SyncStatus::default();
        fn refresh_sync_status(&self);
        fn set_sync_type(&self, data_type: String, on: bool);
        fn set_open_tabs_synced(&self, on: bool);
        fn set_profile_synced(&self, profile: ProfileId, on: bool);
        fn set_profile_tabs_synced(&self, profile: ProfileId, on: bool);
        fn sync_action(&self, action: SyncAction) -> SyncReply = crate::sync_api::answered(SyncAnswer::Failed("unavailable".to_owned()));
        fn haptic_alignment(&self);
        fn favicon_image(&self, profile: &ProfileId, url: &str) -> Option<Arc<Image>> = None;
        fn pinned_backdrop(&self, icon: &Favicon, look: PinnedBackdrop) -> Option<Arc<RenderImage>> = None;
        fn has_retired_backdrops(&self) -> bool = false;
        fn take_retired_backdrops(&self) -> Vec<Arc<RenderImage>> = Vec::new();
        fn favicon_inker(&self, url: &str) -> Option<FaviconInker> = None;
        fn open_file(&self, window_id: WindowId);
        fn page_command(&self, tab_id: TabId, command: PageCommand);
        fn show_devtools_panel(&self, tab_id: TabId, panel: DevToolsPanel) = self.toggle_devtools(tab_id);
        fn jump_to_selection(&self, tab_id: TabId);
        fn run_app_command(&self, window_id: WindowId, command: &str);
        fn clear_site_data(&self, tab_id: TabId);
        fn back_to_new_tab(&self, tab_id: &TabId) -> bool = false;
        fn page_holds_pointer(&self, tab_id: &TabId) -> bool = false;
        fn page_full_screen_takes_window(&self, tab_id: &TabId) -> bool = true;
        fn exit_page_full_screen(&self, tab_id: TabId);
        fn act_window_full_screen(&self, window_id: WindowId, on: bool);
        fn move_window_to_display(&self, window_id: WindowId, display: String);
        fn window_transitions(&self, window_id: &WindowId) -> u64 = 0;
        fn cover_page(&self, tab_id: TabId, keep_shape: bool) -> oneshot::Receiver<Option<u64>> = ready(None);
        fn uncover_page(&self, tab_id: TabId, cover: u64, fade: bool);
        fn page_frame(&self, tab_id: &TabId) -> Option<PageFrame> = None;
        fn page_draw_state(&self, tab_id: TabId) -> oneshot::Receiver<Option<PageDrawState>> = ready(None);
        fn new_tab_shown(&self, tab_id: &TabId) -> bool = false;
        fn scrolled_down(&self, tab_id: &TabId) -> bool = false;
        fn reveal_toolbar(&self, tab_id: &TabId);
        fn media_access(&self, tab_id: &TabId) -> MediaCapture = MediaCapture::default();
        fn run_bookmarklet(&self, tab_id: TabId, url: String);
        fn start_dictation(&self);
        fn power_up_frame(&self, request: &PowerUpRequest) -> Option<PowerUpFrame> = None;
        fn search_suggestions(&self, profile_id: ProfileId, url: String) -> oneshot::Receiver<Option<String>> = ready(None);
        fn ntp_extras(&self) -> NtpExtras = NtpExtras::default();
        fn change_ntp_extras(&self, change: NtpExtrasChange);
        fn export_bookmarks(&self, window_id: WindowId, profile_id: ProfileId);
        fn confirm_attached(&self, window: &mut Window, question: Confirmation) -> oneshot::Receiver<bool> = self.confirm_in_window(WindowId::new(SETTINGS_WINDOW_ID), question);
        fn confirm_in_window(&self, window_id: WindowId, question: Confirmation) -> oneshot::Receiver<bool> = ready(false);
        fn clear_browsing_data(&self, profile_id: ProfileId, request: ClearBrowsingData) -> oneshot::Receiver<bool> = ready(false);
        fn show_menu(&self, items: Vec<NativeMenuItem>) -> Option<oneshot::Receiver<Option<String>>> = None;
        fn native_menus(&self) -> bool = false;
        fn prompt_in_window(&self, window: WindowId, prompt: TextPrompt) -> Option<oneshot::Receiver<Option<String>>> = None;
        fn arc_themes(&self) -> oneshot::Receiver<Vec<ArcThemeChoice>> = ready(Vec::new());
        fn page_favicon(&self, profile: &ProfileId, url: &str) -> Option<Arc<Image>> = None;
        fn page_favicon_inker(&self, profile: &ProfileId, url: &str) -> Option<FaviconInker> = None;
        fn file_icon(&self, path: &str, points: f32) -> Option<Arc<Image>> = None;
        fn open_path(&self, path: String);
        fn open_download(&self, path: String) = self.open_path(path);
        fn move_to_trash(&self, request: TrashRequest) -> oneshot::Receiver<bool> = ready(false);
        fn opens_when_done(&self, download_id: &str) -> bool = false;
        fn toggle_open_when_done(&self, download_id: String);
        fn site_page(&self, tab_id: &TabId) -> Option<SitePage> = None;
        fn site_panel(&self, tab_id: &TabId) -> SitePanel = SitePanel::default();
        fn refresh_site_panel(&self, tab_id: TabId);
        fn site_answer(&self, tab_id: TabId, answer: SiteAnswer);
        fn page_selection(&self, tab_id: &TabId) -> Option<PageSelection> = None;
        fn selection_for_find(&self, tab_id: TabId) -> oneshot::Receiver<Option<String>> = ready(self.page_selection(&tab_id).map(|s| s.text));
        fn translate_view(&self, tab_id: &TabId) -> TranslateView = TranslateView::default();
        fn translate_languages(&self, tab_id: &TabId) -> Vec<TranslateLanguage> = Vec::new();
        fn content_blocker(&self) -> Option<ContentBlockerView> = None;
        fn content_blocker_command(&self, command: ContentBlockerCommand);
        fn reader_status(&self, tab_id: &TabId) -> ReaderStatus = ReaderStatus::default();
        fn toggle_reader(&self, tab_id: TabId);
        fn note_system_dark(&self, dark: bool);
        fn plugins(&self) -> Option<Arc<dyn PluginHost>> = None;
        fn live(&self) -> Option<Arc<LiveState>> = None;
        fn live_command(&self, command: LiveCommand);
        fn report(&self) -> Option<Arc<ReportView>> = None;
        fn report_command(&self, command: ReportCommand);
        fn report_record(&self, window: &mut Window, cx: &mut App);
        fn report_player(&self, path: Option<&str>) -> Option<NativeViewHandle> = None;
        fn calendar(&self) -> Option<Arc<CalendarView>> = None;
        fn calendar_command(&self, command: CalendarCommand);
        fn live_status_text(&self, folder: &str) -> String = String::new();
        fn symbol_image(&self, request: SymbolRequest<'_>) -> Option<Arc<Image>> = None;
        fn take_page_swipes(&self, window_id: &WindowId) -> Vec<PageSwipe> = Vec::new();
        fn note_swipe_list(&self, window_id: &WindowId, open: bool);
        fn take_user_zooms(&self, window_id: &WindowId) -> Vec<TabId> = Vec::new();
        fn page_scroll(&self, window_id: &WindowId, tab_id: Option<&TabId>, input: ScrollInput) -> bool = false;
        fn swipe_haptic(&self, haptic: SwipeHaptic);
        fn frozen_picture(&self, window_id: &WindowId) -> Option<Arc<Image>> = None;
        fn tab_picture(&self, tab_id: &TabId) -> Option<Arc<RenderImage>> = None;
        fn remember_tab_picture(&self, tab_id: &TabId);
        fn has_retired_tab_pictures(&self) -> bool = false;
        fn take_page_press(&self, window: &WindowId) -> bool = false;
        fn set_page_inert(&self, window: WindowId, inert: bool);
        fn take_retired_tab_pictures(&self) -> Vec<Arc<RenderImage>> = Vec::new();
        fn tab_switch_ticket(&self, window_id: &WindowId, tab_id: &TabId) -> u64 = 0;
        fn finish_tab_switch(&self, window_id: &WindowId, tab_id: &TabId, ticket: u64);
        fn capture_shown(&self, window_id: &WindowId) -> Option<CaptureShown> = None;
        fn start_capture(&self, window_id: &WindowId, tab_id: &TabId) -> bool = false;
        fn end_capture(&self, window_id: &WindowId);
        fn capture_area(&self, window_id: &WindowId, frame: u64, area: CaptureRect) -> bool = false;
        fn capture_scrolled(&self, window_id: &WindowId);
        fn refresh_capture(&self, window_id: &WindowId);
        fn capture_lookup(&self, window_id: &WindowId, ask: u64, point: (f32, f32));
        fn capture_block(&self, window_id: &WindowId, frame: u64, block: CaptureRect) -> bool = false;
        fn switcher_keys_held(&self, binding: Modifiers) -> bool = true;
        fn video_tour(&self) -> bool = false;
        fn page_overlay(&self, tab_id: &TabId) -> PageOverlay = PageOverlay::default();
        fn navigation_steps(&self, tab_id: &TabId) -> Vec<NavigationStep> = Vec::new();
        fn program_control(&self) -> ProgramControl = ProgramControl::default();
        fn stop_program_control(&self);
        fn program_control_note(&self) -> Option<String> = None;
        fn dismiss_control_pill(&self);
        fn focus_page(&self, tab_id: TabId) -> Option<bool> = None;
        fn go_to_offset(&self, tab_id: TabId, offset: i32);
        fn recover_crashed_page(&self, tab_id: TabId) = self.reload(tab_id, false);
        fn resolve_unresponsive(&self, tab_id: TabId, exit: bool);
        fn open_meadow(&self, night: bool, creeper: bool) -> Option<NativeViewHandle> = None;
        fn meadow_events(&self) -> Vec<String> = Vec::new();
        fn set_meadow_alpha(&self, alpha: f64);
        fn close_meadow(&self);
        fn app_active(&self) -> bool = true;
        fn watch_sidebar_edge(&self, window: &Window, window_id: WindowId, watch: Option<(SidebarEdgeWatch, SidebarEdgeSink)>);
        fn cover_screen(&self, window: &Window);
        fn play_intro_music(&self, muted: bool);
        fn set_intro_music_muted(&self, muted: bool);
        fn stop_intro_music(&self, fade: f64);
        fn intro_music_muted(&self) -> bool = false;
        fn save_intro_music_muted(&self, muted: bool);
        fn official_plugins(&self) -> Option<Vec<OfficialPlugin>> = None;
        fn updater(&self) -> Option<UpdaterState> = None;
        fn set_automatic_updates(&self, on: bool);
        fn set_update_channel(&self, channel: UpdateChannel);
        fn check_for_updates(&self);
        fn pending_update(&self) -> Option<PendingUpdate> = None;
        fn install_update(&self);
        fn plugin_detail(&self, name: &str) -> Option<PluginDetail> = None;
        fn plugin_command(&self, name: &str, command: PluginCommand);
        fn install_official_plugin(&self, name: String) -> Option<oneshot::Receiver<Result<(), String>>> = None;
        fn cancel_official_install(&self, name: String);
        fn official_install_progress(&self, name: String) -> Option<OfficialInstallPhase> = None;
        fn linked_programs(&self, plugin: String) -> Vec<LinkedProgram> = Vec::new();
        fn install_id(&self) -> String = "00000000-0000-4000-8000-000000000000".to_owned();
        fn icon_theme_of(&self, bytes: &[u8]) -> IconTheme = IconTheme::Default;
        fn onboarding_record(&self) -> Option<OnboardingRecord> = None;
        fn save_onboarding(&self, record: OnboardingRecord);
        fn onboarding_system(&self) -> OnboardingSystem = OnboardingSystem::default();
        fn apply_onboarding_system(&self, choice: OnboardingSystemChoice);
        fn sharing(&self) -> bool = false;
        fn set_sharing(&self, on: bool, source: SharingSource, placement: Option<AskPlacement>);
        fn default_browser(&self) -> Option<bool> = None;
        fn make_default_browser(&self);
        fn open_at_login(&self) -> Option<LoginItemState> = None;
        fn set_open_at_login(&self, on: bool);
        fn app_icons(&self) -> Vec<AppIconChoice> = Vec::new();
        fn app_icon_count(&self) -> usize = self.app_icons().len();
        fn current_app_icon(&self) -> Option<String> = None;
        fn set_app_icon(&self, id: String);
        fn about(&self) -> Option<AboutInfo> = None;
        fn open_page_in(&self, tab_id: TabId, engine: PageEngine);
        fn toggle_page_engine(&self, tab_id: TabId);
        fn reset_page_engine(&self, tab_id: TabId);
        fn retiring_page(&self, tab_id: TabId) -> Option<RetiringPage> = None;
        fn set_engine_mode(&self, mode: EngineMode);
        fn engine_mode_switching(&self) -> bool = false;
        fn webkit_passkeys_entitled(&self) -> bool = false;
        fn webkit_passkey_access(&self) -> PasskeyAccess = if self.webkit_passkeys_entitled() { PasskeyAccess::AUTHORIZED } else { PasskeyAccess::default() };
        fn request_webkit_passkey_access(&self);
        fn webkit_passkey_requesting(&self) -> bool = false;
        fn offers_engine_choice(&self) -> bool = false;
        fn settings_value(&self, query: &SettingsQuery) -> Option<serde_json::Value> = None;
        fn settings_revision(&self, query: &SettingsQuery) -> Option<u64> = None;
        fn settings_call(&self, call: SettingsCall) -> CallReply = ready(Err("unavailable".to_owned()));
        fn profile_flags(&self, profile: &ProfileId) -> Option<ProfileFlags> = None;
        fn set_profile_flag(&self, profile: ProfileId, flag: ProfileFlagKind, on: bool);
        fn plugin_rows(&self) -> Vec<PluginRow> = Vec::new();
        fn plugin_folder(&self) -> Option<String> = None;
        fn turn_plugin_off(&self, name: String);
        fn download_settings(&self, profile: &ProfileId) -> Option<DownloadSettings> = None;
        fn set_download_settings(&self, profiles: Vec<ProfileId>, folder: Option<String>, ask_where_to_save: Option<bool>);
        fn app_links(&self, profile: &ProfileId) -> Option<Vec<AppLink>> = None;
        fn remove_app_link(&self, profile: ProfileId, origin: String, scheme: String);
        fn recent_source_apps(&self) -> Vec<SourceApp> = Vec::new();
        fn cancel_live_connect(&self);
        fn automation_rules(&self) -> AutomationRulesView = AutomationRulesView::default();
        fn approve_automation_rule(&self, key: String);
        fn revoke_automation_rule(&self, key: String);
        fn automation_approved(&self, key: &str) -> bool = false;
        fn hook_omnibox_providers(&self) -> Vec<PluginProvider> = Vec::new();
        fn query_hook_omnibox_provider(&self, id: &str, text: &str) -> oneshot::Receiver<Vec<ProviderRow>> = ready(Vec::new());
    }

    fn live_connect(&self, request: LiveConnect) -> mpsc::UnboundedReceiver<ConnectProgress> {
        let _ = request;
        let (sender, receiver) = mpsc::unbounded();
        let _ = sender.unbounded_send(ConnectProgress::Done(Err("Couldn't connect".into())));
        receiver
    }
}

#[derive(Clone, Debug)]
pub struct AppIconChoice {
    pub id: String,
    pub name: String,
    pub flat: bool,
    pub preview: Option<Arc<Image>>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AboutInfo {
    pub app_version: String,
    pub chromium_version: Option<String>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ProfileFlags {
    pub passwords_offered: bool,
    pub addresses_autofilled: bool,
    pub cards_autofilled: bool,
    pub preload_pages: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProfileFlagKind {
    PasswordsOffered,
    AddressesAutofilled,
    CardsAutofilled,
    PreloadPages,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PluginRow {
    pub name: String,
    pub active: bool,
    pub problems: Vec<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DownloadSettings {
    pub folder: String,
    pub ask_where_to_save: bool,
    pub managed: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LoginItemState {
    pub on: bool,
    pub needs_approval: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct OnboardingRecord {
    pub completed: bool,
    pub step: Option<String>,
    pub source: Option<String>,
    pub preset: Option<String>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct OnboardingSystem {
    pub is_default: bool,
    pub in_dock: bool,
    pub dock_available: bool,
    pub login_enabled: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct OnboardingSystemChoice {
    pub set_default: bool,
    pub trial: bool,
    pub login: bool,
    pub dock: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Confirmation {
    pub title: String,
    pub message: String,
    pub confirm: String,
    pub destructive: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ThemePresetEvent {
    Edited,
    Reset,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ArcThemeChoice {
    pub id: String,
    pub title: String,
    pub swatch: u32,
    pub theme: ardia_theme::ProfileTheme,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TextPrompt {
    pub title: String,
    pub message: String,
    pub value: String,
    pub placeholder: String,
    pub confirm: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct NativeMenuItem {
    pub id: String,
    pub title: String,
    pub symbol: Option<String>,
    pub swatch: Option<u32>,
    pub enabled: bool,
    pub checked: bool,
    pub alternate: bool,
    pub separator: bool,
    pub key: String,
    pub modifiers: Vec<String>,
    pub children: Vec<NativeMenuItem>,
}

impl NativeMenuItem {
    pub fn new(id: &str, title: impl Into<String>, symbol: &str) -> Self {
        NativeMenuItem {
            id: id.to_owned(),
            title: title.into(),
            symbol: (!symbol.is_empty()).then(|| symbol.to_owned()),
            enabled: true,
            ..NativeMenuItem::default()
        }
    }

    pub fn separator() -> Self {
        NativeMenuItem {
            separator: true,
            ..NativeMenuItem::default()
        }
    }

    pub fn enabled(mut self, enabled: bool) -> Self {
        self.enabled = enabled;
        self
    }

    pub fn checked(mut self, checked: bool) -> Self {
        self.checked = checked;
        self
    }

    pub fn alternate(mut self) -> Self {
        self.alternate = true;
        self
    }

    pub fn swatch(mut self, rgb: u32) -> Self {
        self.swatch = Some(rgb);
        self
    }

    pub fn children(mut self, children: Vec<NativeMenuItem>) -> Self {
        self.children = children;
        self
    }

    pub fn key_equivalent(mut self, key: impl Into<String>, modifiers: &[&str]) -> Self {
        self.key = key.into();
        self.modifiers = modifiers.iter().map(|m| (*m).to_owned()).collect();
        self
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ClearBrowsingData {
    pub history: bool,
    pub site_data: bool,
    pub since: Option<i64>,
    pub started_at: i64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OfficialPluginState {
    Available,
    Installed,
    ComingSoon,
    Unsupported,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LinkedProgram {
    pub program: String,
    pub version: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OfficialInstallPhase {
    Downloading { received: u64, total: u64 },
    Asking,
    Installing,
}

impl OfficialInstallPhase {
    pub fn status(&self) -> Option<String> {
        match self {
            OfficialInstallPhase::Downloading { received, total } if *total > 0 => Some(format!(
                "Downloading\u{2026} {}%",
                (received.saturating_mul(100) / total).min(100)
            )),
            OfficialInstallPhase::Downloading { .. } => Some("Downloading\u{2026}".to_owned()),
            OfficialInstallPhase::Asking => None,
            OfficialInstallPhase::Installing => Some("Installing\u{2026}".to_owned()),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OfficialPlugin {
    pub name: String,
    pub title: String,
    pub blurb: String,
    pub icon: String,
    pub state: OfficialPluginState,
    pub version: Option<String>,
    pub update: Option<String>,
    pub example: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum DevToolsPanel {
    Console,
    Inspect,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum PageCommand {
    Print,
    PrintWithSystemDialog,
    SavePage,
    ViewSource,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PageDrawState {
    pub width: f64,
    pub height: f64,
    pub full_screen: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum UtilityWindowKind {
    Settings,
    Import,
    Onboarding,
    Intro,
}

impl UtilityWindowKind {
    pub fn from_app_url(url: &str) -> Option<Self> {
        let page = url
            .strip_prefix("ardia://")?
            .split(['/', '?', '#'])
            .next()?;
        match page {
            "import" => Some(Self::Import),
            "onboarding" | "welcome" => Some(Self::Onboarding),
            _ => None,
        }
    }
}

pub fn bind_global_keybindings(cx: &mut App) {
    crate::keybindings::follow_platform_shift_layer(cx);
    crate::keybindings::bind_defaults(cx);
}

pub const REPLACE_NOTE_MS: i64 = 2200;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReplaceNote {
    pub text: String,
    pub error: bool,
    pub at_ms: i64,
}

impl ReplaceNote {
    pub fn of(field: bool, count: u32, all: bool, at_ms: i64) -> Option<ReplaceNote> {
        if !field {
            return Some(ReplaceNote {
                text: "Not in a text field".to_owned(),
                error: true,
                at_ms,
            });
        }
        if !all && count > 0 {
            return None;
        }
        Some(ReplaceNote {
            text: if count > 0 {
                format!("{count} replaced")
            } else {
                "No matches".to_owned()
            },
            error: count == 0,
            at_ms,
        })
    }

    pub fn shown_at(&self, now_ms: i64) -> bool {
        now_ms >= self.at_ms && now_ms - self.at_ms < REPLACE_NOTE_MS
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PinnedBackdrop {
    pub width: f32,
    pub height: f32,
    pub radius: f32,
    pub stroke: f32,
    pub dark: bool,
    pub glass: bool,
    pub scale: f32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UpdateChannel {
    Stable,
    Nightly,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SwitchPhase {
    Waiting,
    Checking,
    Found,
    UpToDate,
    NewerThanLatest,
    Failed,
    Downloading,
    Installing,
    Ready,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UpdaterReport {
    pub phase: SwitchPhase,
    pub channel: UpdateChannel,
    pub version: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PendingUpdate {
    pub version: String,
    pub downloaded: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct UpdaterState {
    pub configured: bool,
    pub automatic_checks: bool,
    pub automatic_downloads: bool,
    pub can_check: bool,
    pub session_in_progress: bool,
    pub last_check_ms: Option<f64>,
    pub version: String,
    pub display_version: String,
    pub channel: UpdateChannel,
    pub switch_check: Option<UpdaterReport>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PluginLine {
    pub icon: String,
    pub text: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PluginDetail {
    pub name: String,
    pub title: String,
    pub version: Option<String>,
    pub description: String,
    pub icon: Option<String>,
    pub loads: bool,
    pub official: bool,
    pub ignores_user_folder: bool,
    pub active: bool,
    pub enabled: bool,
    pub needs_review: bool,
    pub status: Option<String>,
    pub program: Option<(String, String)>,
    pub programs: Vec<String>,
    pub full_control: bool,
    pub consent: Vec<PluginLine>,
    pub problems: Vec<String>,
    pub password_manager: bool,
    pub plugins_folder: String,
    pub unsaved: bool,
    pub auto_update: Option<(String, String)>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PluginCommand {
    Restart,
    ShowLog,
    Remove,
}
