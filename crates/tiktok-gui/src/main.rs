//! Desktop GUI: Slint front-end over the parity-tested state machine.
//!
//! `--dump-state` drives [`model::AppModel`] without creating a window, so the
//! differential harness keeps comparing exactly the state machine the window
//! uses.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod model;

use std::cell::RefCell;
use std::rc::Rc;
use std::time::Duration;

use slint::{ModelRc, SharedString, VecModel};
use tiktok_core::VERSION;

use model::{AppModel, DialogView, UiState, DONATE_URL, LIVE_MONITOR_URL};

slint::include_modules!();

fn main() -> Result<(), slint::PlatformError> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.first().map(String::as_str) == Some("--dump-state") {
        // Differential harness: boot the state machine exactly like the
        // windowed app, apply scripted actions, print a JSON snapshot.
        let mut app = AppModel::boot();
        for action in &args[1..] {
            app.apply_action(action);
        }
        println!("{}", app.dump_state());
        return Ok(());
    }

    let ui = AppWindow::new()?;
    ui.set_version_text(VERSION.into());

    let model = Rc::new(RefCell::new(AppModel::boot()));
    let bridge = Rc::new(Bridge::new(ui.as_weak(), model));

    bridge.sync();
    wire_callbacks(&ui, &bridge);

    // Workers and the two Qt timers are polled here instead of repainting a
    // retained-mode canvas every frame.
    let timer = slint::Timer::default();
    let tick_bridge = bridge.clone();
    timer.start(
        slint::TimerMode::Repeated,
        Duration::from_millis(60),
        move || {
            let changed = tick_bridge.model.borrow_mut().tick();
            if changed {
                tick_bridge.sync();
            }
        },
    );

    ui.run()?;
    Ok(())
}

/// Shared projection from [`AppModel`] to Slint properties.
struct Bridge {
    ui: slint::Weak<AppWindow>,
    model: Rc<RefCell<AppModel>>,
    suggestions: RefCell<Vec<String>>,
    dialog: RefCell<Option<DialogView>>,
}

impl Bridge {
    fn new(ui: slint::Weak<AppWindow>, model: Rc<RefCell<AppModel>>) -> Self {
        Self {
            ui,
            model,
            suggestions: RefCell::new(Vec::new()),
            dialog: RefCell::new(None),
        }
    }

    /// Mutate the state machine, then project the result to the view.
    fn act(&self, action: impl FnOnce(&mut AppModel)) {
        action(&mut self.model.borrow_mut());
        self.sync();
    }

    fn sync(&self) {
        let Some(ui) = self.ui.upgrade() else {
            return;
        };
        let state: UiState = self.model.borrow().snapshot();

        if state.suggestions != *self.suggestions.borrow() {
            let items: Vec<SharedString> = state
                .suggestions
                .iter()
                .map(|name| SharedString::from(name.as_str()))
                .collect();
            ui.set_suggestion_items(ModelRc::new(VecModel::from(items)));
            *self.suggestions.borrow_mut() = state.suggestions.clone();
        }

        if state.dialog != *self.dialog.borrow() {
            match &state.dialog {
                Some(dialog) => {
                    let buttons: Vec<DialogButton> = dialog
                        .buttons
                        .iter()
                        .map(|button| DialogButton {
                            label: SharedString::from(button.label.as_str()),
                            primary: button.primary,
                        })
                        .collect();
                    ui.set_dialog_buttons(ModelRc::new(VecModel::from(buttons)));
                    ui.set_dialog_title(SharedString::from(dialog.title.as_str()));
                    ui.set_dialog_text(SharedString::from(dialog.text.as_str()));
                    ui.set_dialog_has_checkbox(dialog.checkbox.is_some());
                    ui.set_dialog_checkbox_checked(dialog.checkbox.unwrap_or(false));
                    ui.set_dialog_open(true);
                }
                None => ui.set_dialog_open(false),
            }
            *self.dialog.borrow_mut() = state.dialog.clone();
        }

        ui.set_token_text(SharedString::from(state.token.as_str()));
        ui.set_token_visible(state.show_token);
        ui.set_username_text(SharedString::from(state.username.as_str()));
        ui.set_status_text(SharedString::from(state.app_status.as_str()));
        ui.set_can_go_live_text(SharedString::from(state.can_go_live.as_str()));
        ui.set_account_ready(state.account_fields_enabled);
        ui.set_account_enabled(state.account_fields_enabled);
        ui.set_title_text(SharedString::from(state.title.as_str()));
        ui.set_game_text(SharedString::from(state.game.as_str()));
        ui.set_mature_checked(state.mature);
        ui.set_suggestions_visible(state.suggestions_visible);
        ui.set_go_live_enabled(state.go_live_enabled);
        ui.set_end_live_enabled(state.end_live_enabled);
        ui.set_stream_url(SharedString::from(state.stream_url.as_str()));
        ui.set_stream_key(SharedString::from(state.stream_key.as_str()));
        ui.set_load_local_text(SharedString::from(state.load_local_label.as_str()));
        ui.set_load_online_text(SharedString::from(state.load_online_label.as_str()));
        ui.set_load_local_enabled(state.load_local_enabled);
        ui.set_load_online_enabled(state.load_online_enabled);
    }
}

fn wire_callbacks(ui: &AppWindow, bridge: &Rc<Bridge>) {
    let b = bridge.clone();
    ui.on_token_edited(move |text| b.act(|model| model.set_token_text(text.to_string())));

    let b = bridge.clone();
    ui.on_token_submitted(move |_| b.act(AppModel::refresh));

    let b = bridge.clone();
    ui.on_toggle_token(move || b.act(AppModel::toggle_token_visibility));

    let b = bridge.clone();
    ui.on_load_local(move || b.act(AppModel::load_local));

    let b = bridge.clone();
    ui.on_load_online(move || b.act(AppModel::load_online));

    let b = bridge.clone();
    ui.on_refresh(move || b.act(AppModel::refresh));

    let b = bridge.clone();
    ui.on_title_edited(move |text| b.act(|model| model.set_title_text(text.to_string())));

    let b = bridge.clone();
    ui.on_game_edited(move |text| b.act(|model| model.set_game_text(text.to_string())));

    let b = bridge.clone();
    ui.on_suggestion_selected(move |name| b.act(|model| model.select_suggestion(name.to_string())));

    let b = bridge.clone();
    ui.on_mature_toggled(move |value| b.act(|model| model.set_mature(value)));

    let b = bridge.clone();
    ui.on_go_live(move || b.act(AppModel::go_live));

    let b = bridge.clone();
    ui.on_end_live(move || b.act(AppModel::end_live));

    let b = bridge.clone();
    ui.on_copy_url(move || {
        let text = b.model.borrow().stream_url().to_string();
        copy_to_clipboard(&text);
        b.act(AppModel::notify_copied);
    });

    let b = bridge.clone();
    ui.on_copy_key(move || {
        let text = b.model.borrow().stream_key().to_string();
        copy_to_clipboard(&text);
        b.act(AppModel::notify_copied);
    });

    let b = bridge.clone();
    ui.on_save_config(move || b.act(AppModel::save));

    let b = bridge.clone();
    ui.on_show_help(move || b.act(AppModel::show_help));

    ui.on_open_donate(move || {
        let _ = webbrowser::open(DONATE_URL);
    });

    ui.on_open_monitor(move || {
        let _ = webbrowser::open(LIVE_MONITOR_URL);
    });

    let b = bridge.clone();
    ui.on_dialog_action(move |index| b.act(|model| model.close_dialog_index(index)));

    let b = bridge.clone();
    ui.on_dialog_escape(move || b.act(AppModel::escape_dialog));

    let b = bridge.clone();
    ui.on_dialog_default(move || b.act(AppModel::default_dialog));

    let b = bridge.clone();
    ui.on_dialog_checkbox_toggled(move |checked| {
        b.act(|model| model.set_dialog_checkbox(checked));
    });
}

fn copy_to_clipboard(text: &str) {
    if let Ok(mut clipboard) = arboard::Clipboard::new() {
        let _ = clipboard.set_text(text.to_string());
    }
}
