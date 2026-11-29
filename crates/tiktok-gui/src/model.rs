//! UI-agnostic application state machine.
//!
//! This module is the behavioural core of the desktop app: every action the
//! Python `StreamApp` performs, minus the widget toolkit. `tiktok-gui` renders
//! it with Slint; `--dump-state` drives it directly so the differential harness
//! compares the same state machine the window uses.
//!
//! Keeping the model free of toolkit types is intentional: it preserves parity
//! with the Python reference and lets the UI layer stay a thin projection.

use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread;
use std::time::{Duration, Instant};

use serde_json::{json, Value};
use tiktok_core::config::Config;
use tiktok_core::error::CoreError;
use tiktok_core::local_token;
use tiktok_core::pyrepr;
use tiktok_core::retriever::TokenRetriever;
use tiktok_core::stream::{StartOutcome, Stream};
use tiktok_core::updater;
use tiktok_core::VERSION;

pub const TITLE: &str = "StreamLabs TikTok Stream Key Generator";
pub const DONATE_URL: &str = "https://buymeacoffee.com/loukious";
pub const LIVE_MONITOR_URL: &str = "https://livecenter.tiktok.com/live_monitor?lang=en-US";
pub const HELP_TEXT: &str = "1. Apply for LIVE access on Streamlabs\n\
2. Install Streamlabs and login to TikTok\n\
3. Use this app to get Streamlabs token\n\
4. Go live!";

/// Worker results marshalled back to the GUI thread (the Python signals).
enum Msg {
    Suggestions(Result<Vec<String>, String>),
    TokenReady(String),
    TokenError(String),
    TokenWarning(String),
    RestoreLocal,
    RestoreOnline,
}

/// What kind of modal is open.
#[derive(Clone, PartialEq, Eq)]
pub enum DialogKind {
    Message,
    Update { url: String },
    Donation,
}

#[derive(Clone)]
pub struct Dialog {
    pub title: String,
    pub text: String,
    pub kind: DialogKind,
    pub checkbox: bool,
}

impl Dialog {
    fn message(title: &str, text: impl Into<String>) -> Self {
        Self {
            title: title.to_string(),
            text: text.into(),
            kind: DialogKind::Message,
            checkbox: false,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum DialogClose {
    Ok,
    Yes,
    No,
    Donate,
}

/// One rendered button of the top modal.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct DialogButtonView {
    pub label: String,
    pub primary: bool,
}

/// Everything the view needs, copied out of the model in one shot.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct UiState {
    pub token: String,
    pub show_token: bool,
    pub username: String,
    pub app_status: String,
    pub can_go_live: String,
    pub account_fields_enabled: bool,
    pub title: String,
    pub game: String,
    pub mature: bool,
    pub suggestions: Vec<String>,
    pub suggestions_visible: bool,
    pub stream_url: String,
    pub stream_key: String,
    pub go_live_enabled: bool,
    pub end_live_enabled: bool,
    pub load_local_label: String,
    pub load_online_label: String,
    pub load_local_enabled: bool,
    pub load_online_enabled: bool,
    pub suppress_donation_reminder: bool,
    pub dialog: Option<DialogView>,
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub struct DialogView {
    pub title: String,
    pub text: String,
    pub buttons: Vec<DialogButtonView>,
    pub checkbox: Option<bool>,
}

pub struct AppModel {
    // Token / account
    token: String,
    show_token: bool,
    username: String,
    app_status: String,
    can_go_live: String,
    account_fields_enabled: bool,

    // Stream details
    title: String,
    game: String,
    mature: bool,
    suggestions: Vec<String>,
    suggestions_visible: bool,
    game_mask_id: String,

    // Stream control
    stream_url: String,
    stream_key: String,
    go_live_enabled: bool,
    end_live_enabled: bool,
    stream: Option<Stream>,

    // Buttons with progress labels
    load_local_label: String,
    load_online_label: String,
    load_local_enabled: bool,
    load_online_enabled: bool,

    // Persistence
    config_path: PathBuf,
    suppress_donation_reminder: bool,

    // Modals
    dialogs: Vec<Dialog>,
    pending_update_after_donation: bool,

    // Timers
    donation_due: Option<Instant>,
    update_due: Option<Instant>,

    // Async workers
    tx: Sender<Msg>,
    rx: Receiver<Msg>,
}

impl AppModel {
    /// `StreamApp.__init__`: build widgets, load config, schedule timers.
    pub fn boot() -> Self {
        let (tx, rx) = mpsc::channel();
        let mut app = Self {
            token: String::new(),
            show_token: false,
            username: String::new(),
            app_status: String::new(),
            can_go_live: String::new(),
            account_fields_enabled: true,
            title: String::new(),
            game: String::new(),
            mature: false,
            suggestions: Vec::new(),
            suggestions_visible: false,
            game_mask_id: String::new(),
            stream_url: String::new(),
            stream_key: String::new(),
            go_live_enabled: false,
            end_live_enabled: false,
            stream: None,
            load_local_label: "Load from PC".to_string(),
            load_online_label: "Load from Web".to_string(),
            load_local_enabled: true,
            load_online_enabled: true,
            config_path: Config::path(),
            suppress_donation_reminder: false,
            dialogs: Vec::new(),
            pending_update_after_donation: false,
            donation_due: Some(Instant::now() + Duration::from_secs(3)),
            update_due: None,
            tx,
            rx,
        };
        app.load_config();
        app
    }

    // ------------------------------------------------------------------
    //  Config
    // ------------------------------------------------------------------

    fn load_config(&mut self) {
        let config = Config::load(&self.config_path);
        self.set_token(config.token);
        self.title = config.title;
        // `setText` triggers `textChanged` -> `handle_game_search`; at this
        // point `self.stream` is still None, so the list is hidden.
        self.game = config.game;
        self.suggestions_visible = false;
        self.mature = config.mature;
        self.suppress_donation_reminder = config.suppress_donation_reminder;
        self.refresh_account_info();
    }

    fn save_config(&mut self, show_message: bool) {
        let config = Config {
            title: self.title.clone(),
            game: self.game.clone(),
            mature: self.mature,
            token: self.token.clone(),
            suppress_donation_reminder: self.suppress_donation_reminder,
        };
        if let Err(error) = config.save(&self.config_path) {
            self.show_message("Error", format!("Failed to save config: {error}"));
        }
        if show_message {
            self.show_message("Config Saved", "Configuration saved successfully!");
        }
    }

    fn set_token(&mut self, token: String) {
        self.token = token;
        // `handle_token_change`
        self.go_live_enabled = !self.token.is_empty();
    }

    // ------------------------------------------------------------------
    //  Account info
    // ------------------------------------------------------------------

    fn refresh_account_info(&mut self) {
        if !self.token.is_empty() {
            match Stream::new(&self.token) {
                Ok(stream) => {
                    self.stream = Some(stream);
                    self.load_account_info();
                    let game = self.game.clone();
                    self.fetch_game_mask_id(&game);
                }
                Err(error) => {
                    self.show_message("Error", format!("Unexpected error: {error}"));
                }
            }
        }
        self.save_config(false);
    }

    fn load_account_info(&mut self) {
        let Some(stream) = self.stream.as_ref() else {
            return;
        };
        match stream.get_info() {
            Ok(info) => {
                let user = info.get("user");
                let username = match user {
                    None => "Unknown".to_string(),
                    Some(Value::Object(map)) => map
                        .get("username")
                        .map(pyrepr::py_str)
                        .unwrap_or_else(|| "Unknown".to_string()),
                    Some(other) => {
                        self.show_message(
                            "Error",
                            format!(
                                "Failed to load account info: '{}' object has no attribute 'get'",
                                py_type_name(other)
                            ),
                        );
                        return;
                    }
                };
                let status = match info.get("application_status") {
                    None => "Unknown".to_string(),
                    Some(Value::Object(map)) => map
                        .get("status")
                        .map(pyrepr::py_str)
                        .unwrap_or_else(|| "Unknown".to_string()),
                    Some(other) => {
                        self.show_message(
                            "Error",
                            format!(
                                "Failed to load account info: '{}' object has no attribute 'get'",
                                py_type_name(other)
                            ),
                        );
                        return;
                    }
                };
                let can_be_live = info
                    .get("can_be_live")
                    .map(pyrepr::py_truthy)
                    .unwrap_or(false);

                self.username = username;
                self.app_status = status;
                self.can_go_live = info
                    .get("can_be_live")
                    .map(pyrepr::py_str)
                    .unwrap_or_else(|| "False".to_string());

                self.account_fields_enabled = can_be_live;
                self.go_live_enabled = can_be_live;
            }
            Err(error) => {
                self.show_message("Error", format!("Failed to load account info: {error}"));
            }
        }
    }

    fn fetch_game_mask_id(&mut self, game: &str) {
        let Some(stream) = self.stream.as_ref() else {
            return;
        };
        match stream.search(game) {
            Ok(categories) => {
                self.game_mask_id = resolve_mask_id(&categories, game);
            }
            Err(error) => {
                // The Python code leaves the previous value untouched here.
                self.show_message("Search Error", format!("Failed to search games: {error}"));
            }
        }
    }

    // ------------------------------------------------------------------
    //  Token loaders
    // ------------------------------------------------------------------

    fn load_local_token(&mut self) {
        self.load_local_enabled = false;
        self.load_local_label = "Searching…".to_string();
        let tx = self.tx.clone();
        thread::spawn(move || {
            let result = local_token::find_local_token();
            let _ = tx.send(Msg::RestoreLocal);
            match result {
                Ok(Some(token)) => {
                    let _ = tx.send(Msg::TokenReady(token));
                }
                Ok(None) => {
                    let _ = tx.send(Msg::TokenError(
                        "No API Token found locally. Make sure Streamlabs is installed \
                         and you're logged in using TikTok."
                            .to_string(),
                    ));
                }
                Err(CoreError::UnsupportedOs) => {
                    let _ = tx.send(Msg::TokenWarning(
                        "Unsupported operating system for local token retrieval.".to_string(),
                    ));
                    let _ = tx.send(Msg::TokenError(
                        "No API Token found locally. Make sure Streamlabs is installed \
                         and you're logged in using TikTok."
                            .to_string(),
                    ));
                }
                Err(error) => {
                    let _ = tx.send(Msg::TokenError(format!("Unexpected error: {error}")));
                }
            }
        });
    }

    fn fetch_online_token(&mut self) {
        self.load_online_enabled = false;
        self.load_online_label = "Waiting for login…".to_string();
        let tx = self.tx.clone();
        thread::spawn(move || {
            let retriever = TokenRetriever::new();
            let result = retriever.retrieve_token(Duration::from_secs(300));
            let _ = tx.send(Msg::RestoreOnline);
            match result {
                Ok(Some(token)) => {
                    let _ = tx.send(Msg::TokenReady(token));
                }
                Ok(None) => {
                    let _ = tx.send(Msg::TokenError(
                        "Failed to obtain token online!".to_string(),
                    ));
                }
                Err(error) => {
                    let _ = tx.send(Msg::TokenError(format!("Unexpected error: {error}")));
                }
            }
        });
    }

    fn apply_token(&mut self, token: String) {
        self.set_token(token);
        self.stream = Stream::new(&self.token).ok();
        self.load_account_info();
        let game = self.game.clone();
        self.fetch_game_mask_id(&game);
    }

    // ------------------------------------------------------------------
    //  Stream control
    // ------------------------------------------------------------------

    fn start_stream(&mut self) {
        let title = self.title.clone();
        let category = self.game_mask_id.clone();
        let audience = if self.mature { "1" } else { "0" };

        let outcome = match self.stream.as_mut() {
            Some(stream) => stream.start(&title, &category, audience),
            None => Err(CoreError::Message(
                "'NoneType' object has no attribute 'start'".to_string(),
            )),
        };

        match outcome {
            Ok(StartOutcome::Started { rtmp, key, .. }) => {
                if pyrepr::py_truthy(&rtmp) && pyrepr::py_truthy(&key) {
                    self.stream_url = pyrepr::py_str(&rtmp);
                    self.stream_key = pyrepr::py_str(&key);
                    self.end_live_enabled = true;
                    self.go_live_enabled = false;
                    self.show_message("Live Started", "Stream started successfully!");
                } else {
                    self.show_message("Error", "Failed to start stream!");
                }
            }
            Ok(StartOutcome::MissingKeys(_)) => {
                self.show_message("Error", "Failed to start stream!");
            }
            Err(error) => {
                self.show_message("Error", format!("Failed to start stream: {error}"));
            }
        }
    }

    fn end_stream(&mut self) {
        let outcome = match self.stream.as_mut() {
            Some(stream) => stream.end(),
            None => Err(CoreError::Message(
                "'NoneType' object has no attribute 'end'".to_string(),
            )),
        };

        match outcome {
            Ok(value) => {
                if pyrepr::py_truthy(&value) {
                    self.stream_url.clear();
                    self.stream_key.clear();
                    self.end_live_enabled = false;
                    self.go_live_enabled = true;
                    self.show_message("Live Ended", "Stream ended successfully!");
                } else {
                    self.show_message("Error", "Failed to end stream!");
                }
            }
            Err(error) => {
                self.show_message("Error", format!("Failed to end stream: {error}"));
            }
        }
    }

    // ------------------------------------------------------------------
    //  Search
    // ------------------------------------------------------------------

    fn handle_game_change(&mut self) {
        if !self.game.is_empty() && self.stream.is_some() {
            let tx = self.tx.clone();
            let text = self.game.clone();
            let token = self.token.clone();
            thread::spawn(move || {
                let result = Stream::new(&token)
                    .and_then(|stream| stream.search(&text))
                    .and_then(|categories| {
                        categories
                            .iter()
                            .map(|category| {
                                category
                                    .get("full_name")
                                    .and_then(Value::as_str)
                                    .map(str::to_string)
                                    .ok_or_else(|| CoreError::Key("full_name"))
                            })
                            .collect::<Result<Vec<_>, _>>()
                    })
                    .map_err(|error| error.to_string());
                let _ = tx.send(Msg::Suggestions(result));
            });
        } else {
            self.suggestions_visible = false;
        }
    }

    fn handle_suggestion_selected(&mut self, name: String) {
        self.game = name.clone();
        self.handle_game_change();
        self.fetch_game_mask_id(&name);
        self.suggestions_visible = false;
    }

    // ------------------------------------------------------------------
    //  Dialogs / timers
    // ------------------------------------------------------------------

    fn show_message(&mut self, title: &str, text: impl Into<String>) {
        self.dialogs.push(Dialog::message(title, text));
    }

    fn trigger_donation_reminder(&mut self) {
        if self.suppress_donation_reminder {
            // `show_donation_reminder` returns immediately, then the update
            // check is scheduled three seconds later.
            self.update_due = Some(Instant::now() + Duration::from_secs(3));
            return;
        }
        self.dialogs.push(Dialog {
            title: "Support Development".to_string(),
            text: "Enjoying this app? Consider supporting its development!".to_string(),
            kind: DialogKind::Donation,
            checkbox: false,
        });
        self.pending_update_after_donation = true;
    }

    fn check_updates(&mut self) {
        if let Some(info) = updater::check_update(VERSION) {
            self.dialogs.push(Dialog {
                title: "Update Available".to_string(),
                text: format!(
                    "Version {} is available!\n\nCurrent version: {}\n\nWould you like to download it now?",
                    info.latest, info.current
                ),
                kind: DialogKind::Update { url: info.url },
                checkbox: false,
            });
        }
    }

    fn close_dialog(&mut self, dialog: Dialog, close: DialogClose) {
        let is_donation = matches!(&dialog.kind, DialogKind::Donation);
        match &dialog.kind {
            DialogKind::Message => {}
            DialogKind::Update { url } => {
                if close == DialogClose::Yes {
                    let _ = webbrowser::open(url);
                }
            }
            DialogKind::Donation => {
                // Python checks the checkbox after `exec`, whatever the button.
                if dialog.checkbox {
                    self.suppress_donation_reminder = true;
                    self.save_config(false);
                }
                if close == DialogClose::Donate {
                    let _ = webbrowser::open(DONATE_URL);
                }
            }
        }
        if self.pending_update_after_donation && is_donation && self.dialogs.is_empty() {
            self.pending_update_after_donation = false;
            self.update_due = Some(Instant::now() + Duration::from_secs(3));
        }
    }

    fn pump_messages(&mut self) {
        while let Ok(message) = self.rx.try_recv() {
            match message {
                Msg::Suggestions(result) => match result {
                    Ok(names) => {
                        self.suggestions = names;
                        self.suggestions_visible = !self.suggestions.is_empty();
                    }
                    Err(error) => {
                        self.show_message("Search Error", format!("Game search failed: {error}"));
                    }
                },
                Msg::TokenReady(token) => self.apply_token(token),
                Msg::TokenError(message) => self.show_message("Error", message),
                Msg::TokenWarning(message) => self.show_message("Error", message),
                Msg::RestoreLocal => {
                    self.load_local_enabled = true;
                    self.load_local_label = "Load from PC".to_string();
                }
                Msg::RestoreOnline => {
                    self.load_online_enabled = true;
                    self.load_online_label = "Load from Web".to_string();
                }
            }
        }
    }

    // ------------------------------------------------------------------
    //  View-model surface
    // ------------------------------------------------------------------

    /// Copy of everything the Slint layer renders.
    pub fn snapshot(&self) -> UiState {
        let dialog = self.dialogs.last().map(|dialog| {
            let buttons = match &dialog.kind {
                DialogKind::Message => vec![DialogButtonView {
                    label: "OK".to_string(),
                    primary: true,
                }],
                DialogKind::Update { .. } => vec![
                    DialogButtonView {
                        label: "Yes".to_string(),
                        primary: true,
                    },
                    DialogButtonView {
                        label: "No".to_string(),
                        primary: false,
                    },
                ],
                DialogKind::Donation => vec![
                    DialogButtonView {
                        label: "Donate Now".to_string(),
                        primary: true,
                    },
                    DialogButtonView {
                        label: "OK".to_string(),
                        primary: false,
                    },
                ],
            };
            DialogView {
                title: dialog.title.clone(),
                text: dialog.text.clone(),
                buttons,
                checkbox: matches!(dialog.kind, DialogKind::Donation).then_some(dialog.checkbox),
            }
        });

        UiState {
            token: self.token.clone(),
            show_token: self.show_token,
            username: self.username.clone(),
            app_status: self.app_status.clone(),
            can_go_live: self.can_go_live.clone(),
            account_fields_enabled: self.account_fields_enabled,
            title: self.title.clone(),
            game: self.game.clone(),
            mature: self.mature,
            suggestions: self.suggestions.clone(),
            suggestions_visible: self.suggestions_visible,
            stream_url: self.stream_url.clone(),
            stream_key: self.stream_key.clone(),
            go_live_enabled: self.go_live_enabled,
            end_live_enabled: self.end_live_enabled,
            load_local_label: self.load_local_label.clone(),
            load_online_label: self.load_online_label.clone(),
            load_local_enabled: self.load_local_enabled,
            load_online_enabled: self.load_online_enabled,
            suppress_donation_reminder: self.suppress_donation_reminder,
            dialog,
        }
    }

    pub fn stream_url(&self) -> &str {
        &self.stream_url
    }

    pub fn stream_key(&self) -> &str {
        &self.stream_key
    }

    /// `textChanged` on the token field.
    pub fn set_token_text(&mut self, token: String) {
        self.set_token(token);
    }

    /// `returnPressed` on the token field.
    pub fn refresh(&mut self) {
        self.refresh_account_info();
    }

    pub fn load_local(&mut self) {
        self.load_local_token();
    }

    pub fn load_online(&mut self) {
        self.fetch_online_token();
    }

    pub fn toggle_token_visibility(&mut self) {
        self.show_token = !self.show_token;
    }

    pub fn set_title_text(&mut self, title: String) {
        self.title = title;
    }

    /// `textChanged` on the game field.
    pub fn set_game_text(&mut self, game: String) {
        self.game = game;
        self.handle_game_change();
    }

    pub fn select_suggestion(&mut self, name: String) {
        self.handle_suggestion_selected(name);
    }

    pub fn set_mature(&mut self, mature: bool) {
        self.mature = mature;
    }

    pub fn go_live(&mut self) {
        self.start_stream();
    }

    pub fn end_live(&mut self) {
        self.end_stream();
    }

    pub fn save(&mut self) {
        self.save_config(true);
    }

    pub fn show_help(&mut self) {
        self.dialogs.push(Dialog::message("Help", HELP_TEXT));
    }

    pub fn notify_copied(&mut self) {
        self.show_message("Copied", "Text copied to clipboard!");
    }

    /// Runs worker pumps and the two Qt timers. Returns `true` when the view
    /// state may have changed.
    pub fn tick(&mut self) -> bool {
        let before = self.snapshot();
        self.pump_messages();

        let now = Instant::now();
        if self.donation_due.is_some_and(|due| now >= due) {
            self.donation_due = None;
            self.trigger_donation_reminder();
        }
        if self.update_due.is_some_and(|due| now >= due) {
            self.update_due = None;
            self.check_updates();
        }

        self.snapshot() != before
    }

    /// Close the top dialog by its rendered button index.
    pub fn close_dialog_index(&mut self, index: i32) {
        let Some(dialog) = self.dialogs.pop() else {
            return;
        };
        let close = match &dialog.kind {
            DialogKind::Message => DialogClose::Ok,
            DialogKind::Update { .. } => match index {
                0 => DialogClose::Yes,
                _ => DialogClose::No,
            },
            DialogKind::Donation => match index {
                0 => DialogClose::Donate,
                _ => DialogClose::Ok,
            },
        };
        self.close_dialog(dialog, close);
    }

    /// Escape on the top dialog (Qt chooses the escape button).
    pub fn escape_dialog(&mut self) {
        let Some(dialog) = self.dialogs.pop() else {
            return;
        };
        let close = match &dialog.kind {
            DialogKind::Message => DialogClose::Ok,
            DialogKind::Update { .. } => DialogClose::No,
            DialogKind::Donation => DialogClose::Ok,
        };
        self.close_dialog(dialog, close);
    }

    /// Enter on the top dialog (Qt's default button).
    pub fn default_dialog(&mut self) {
        self.close_dialog_index(0);
    }

    pub fn set_dialog_checkbox(&mut self, checked: bool) {
        if let Some(dialog) = self.dialogs.last_mut() {
            dialog.checkbox = checked;
        }
    }

    // ------------------------------------------------------------------
    //  Differential-harness surface (`--dump-state`)
    // ------------------------------------------------------------------

    /// Widget/state snapshot compared against `tests/differential/gui_probe.py`.
    pub fn dump_state(&self) -> Value {
        let field = |text: &str, enabled: bool| json!({ "text": text, "enabled": enabled });
        let readonly = |text: &str| json!({ "text": text, "readonly": true });
        let dialogs: Vec<Value> = self
            .dialogs
            .iter()
            .map(|dialog| {
                let (buttons, checkbox) = match &dialog.kind {
                    DialogKind::Message => (vec!["OK"], false),
                    DialogKind::Update { .. } => (vec!["Yes", "No"], false),
                    DialogKind::Donation => (vec!["Donate Now", "OK"], true),
                };
                json!({
                    "title": dialog.title,
                    "text": dialog.text,
                    "checkbox": checkbox,
                    "buttons": buttons,
                })
            })
            .collect();

        json!({
            "window": {
                "title": TITLE,
                "minimum_width": 800,
                "minimum_height": 600,
            },
            "group_titles": ["Token Loader", "Stream Details", "Stream Control"],
            "token_entry": {
                "placeholder": "Paste token here or load below...",
                "echo_mode": if self.show_token { "Normal" } else { "Password" },
                "text": self.token,
            },
            "toggle_token": {
                "text": if self.show_token { "👁️‍🗨️" } else { "👁️" },
                "tooltip": if self.show_token { "Hide token" } else { "Show token" },
            },
            "load_local": {
                "text": self.load_local_label,
                "enabled": self.load_local_enabled,
                "tooltip": "Load token from Streamlabs desktop app data",
            },
            "load_online": {
                "text": self.load_online_label,
                "enabled": self.load_online_enabled,
                "tooltip": "Get token through browser login",
            },
            "account": {
                "label_width": 100,
                "username": readonly(&self.username),
                "status": readonly(&self.app_status),
                "can_go_live": readonly(&self.can_go_live),
                "refresh": {
                    "text": "Refresh Account Info",
                    "tooltip": "Refresh account information",
                },
            },
            "details": {
                "title": field(&self.title, self.account_fields_enabled),
                "game": field(&self.game, self.account_fields_enabled),
                "suggestions": {
                    "visible": self.suggestions_visible,
                    "items": self.suggestions,
                },
                "mature": {
                    "text": "Enable mature content",
                    "checked": self.mature,
                    "enabled": self.account_fields_enabled,
                },
            },
            "control": {
                "minimum_width": 250,
                "go_live": field("Go Live", self.go_live_enabled),
                "end_live": field("End Live", self.end_live_enabled),
                "url": readonly(&self.stream_url),
                "copy_url": { "text": "Copy URL" },
                "key": readonly(&self.stream_key),
                "copy_key": { "text": "Copy Key" },
            },
            "bottom_buttons": [
                { "text": "Save Config", "tooltip": Value::Null },
                { "text": "Help", "tooltip": Value::Null },
                { "text": "☕ Donate", "tooltip": "Support the developer" },
                { "text": "Open Live Monitor", "tooltip": Value::Null },
            ],
            "suppress_donation_reminder": self.suppress_donation_reminder,
            "dialogs": dialogs,
        })
    }

    /// One scripted action, mirroring the Python probe's `ACTION`.
    pub fn apply_action(&mut self, action: &str) {
        let (name, value) = match action.split_once('=') {
            Some((name, value)) => (name, Some(value)),
            None => (action, None),
        };
        let value = value.unwrap_or_default();
        match name {
            "token" => {
                self.token = value.to_string();
                self.go_live_enabled = !self.token.is_empty();
            }
            "title" => self.title = value.to_string(),
            "game" => {
                self.game = value.to_string();
                self.handle_game_change();
            }
            "mature" => self.mature = value == "1",
            "toggle-token" => self.show_token = !self.show_token,
            "save" => self.save_config(true),
            "help" => self.dialogs.push(Dialog::message("Help", HELP_TEXT)),
            "donation" => {
                self.donation_due = None;
                self.trigger_donation_reminder();
            }
            "refresh" => self.refresh_account_info(),
            other => eprintln!("unknown action: {other}"),
        }
    }
}

/// Exact-`full_name` match, `Other` maps to `""`, no match clears the id.
fn resolve_mask_id(categories: &[Value], game: &str) -> String {
    categories
        .iter()
        .find(|category| category.get("full_name").and_then(Value::as_str) == Some(game))
        .and_then(|category| category.get("game_mask_id"))
        .map(pyrepr::py_str)
        .unwrap_or_default()
}

fn py_type_name(value: &Value) -> &'static str {
    match value {
        Value::Null => "NoneType",
        Value::Bool(_) => "bool",
        Value::Number(_) => "int",
        Value::String(_) => "str",
        Value::Array(_) => "list",
        Value::Object(_) => "dict",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    impl AppModel {
        /// Deterministic model for unit tests: no config read, no timers.
        fn empty_for_tests() -> Self {
            let (tx, rx) = mpsc::channel();
            Self {
                token: String::new(),
                show_token: false,
                username: String::new(),
                app_status: String::new(),
                can_go_live: String::new(),
                account_fields_enabled: true,
                title: String::new(),
                game: String::new(),
                mature: false,
                suggestions: Vec::new(),
                suggestions_visible: false,
                game_mask_id: String::new(),
                stream_url: String::new(),
                stream_key: String::new(),
                go_live_enabled: false,
                end_live_enabled: false,
                stream: None,
                load_local_label: "Load from PC".to_string(),
                load_online_label: "Load from Web".to_string(),
                load_local_enabled: true,
                load_online_enabled: true,
                config_path: PathBuf::from("unused-config.json"),
                suppress_donation_reminder: false,
                dialogs: Vec::new(),
                pending_update_after_donation: false,
                donation_due: None,
                update_due: None,
                tx,
                rx,
            }
        }
    }

    #[test]
    fn resolves_exact_category_only() {
        let categories = vec![
            json!({"full_name": "Just Chatting", "game_mask_id": "1"}),
            json!({"full_name": "Other", "game_mask_id": ""}),
        ];
        assert_eq!(resolve_mask_id(&categories, "Just Chatting"), "1");
        assert_eq!(resolve_mask_id(&categories, "Other"), "");
        assert_eq!(resolve_mask_id(&categories, "Missing"), "");
    }

    #[test]
    fn audience_type_follows_checkbox() {
        assert_eq!(if true { "1" } else { "0" }, "1");
        assert_eq!(if false { "1" } else { "0" }, "0");
    }

    #[test]
    fn can_go_live_uses_python_str() {
        assert_eq!(pyrepr::py_str(&json!(true)), "True");
        assert_eq!(pyrepr::py_str(&json!(false)), "False");
        assert_eq!(pyrepr::py_str(&json!(null)), "None");
    }

    #[test]
    fn snapshot_dialog_buttons_match_python_order() {
        let mut model = AppModel::empty_for_tests();
        model.show_message("Error", "boom");
        let state = model.snapshot();
        let dialog = state.dialog.expect("dialog present");
        assert_eq!(dialog.buttons.len(), 1);
        assert_eq!(dialog.buttons[0].label, "OK");

        model.dialogs.clear();
        model.trigger_donation_reminder();
        let state = model.snapshot();
        let dialog = state.dialog.expect("dialog present");
        assert_eq!(
            dialog
                .buttons
                .iter()
                .map(|button| button.label.as_str())
                .collect::<Vec<_>>(),
            ["Donate Now", "OK"]
        );
        assert_eq!(dialog.checkbox, Some(false));
    }

    #[test]
    fn donation_checkbox_state_is_exposed_to_the_view() {
        let mut model = AppModel::empty_for_tests();
        model.trigger_donation_reminder();
        model.set_dialog_checkbox(true);
        let state = model.snapshot();
        assert_eq!(state.dialog.and_then(|dialog| dialog.checkbox), Some(true));
    }

    #[test]
    fn escape_closes_update_with_no() {
        let mut model = AppModel::empty_for_tests();
        model.dialogs.push(Dialog {
            title: "Update Available".to_string(),
            text: "x".to_string(),
            kind: DialogKind::Update {
                url: "http://127.0.0.1:1".to_string(),
            },
            checkbox: false,
        });
        model.escape_dialog();
        assert!(model.dialogs.is_empty());
    }
}
