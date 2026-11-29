"""Dump the Python GUI state machine as JSON, for comparison with `tiktok-gui --dump-state`.

Run inside a scratch working directory that has no `config.json` (or with the
corpus config already written) so the probe never needs the network. When
`SL_MOCK_BASE` is set, `requests` traffic is redirected to the mock server.

Usage:  python gui_probe.py [token=...] [title=...] [game=...] [mature=1]
                            [toggle-token] [save] [help] [donation] [refresh]
"""

from __future__ import annotations

import json
import os
import sys

import requests

REFERENCE = os.environ["SL_REFERENCE_DIR"]
HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, REFERENCE)
sys.path.insert(0, HERE)

# Redirect every Streamlabs call to the mock server (host/port only).
MOCK_BASE = os.environ.get("SL_MOCK_BASE")
if MOCK_BASE:
    _original_request = requests.Session.request
    _ORIGIN = "https://streamlabs.com"

    def _mock_request(self, method, url, *args, **kwargs):
        if url.startswith(_ORIGIN):
            url = MOCK_BASE + url[len(_ORIGIN) :]
        return _original_request(self, method, url, *args, **kwargs)

    requests.Session.request = _mock_request

os.environ.setdefault("QT_QPA_PLATFORM", "offscreen")

from PySide6.QtWidgets import (  # noqa: E402
    QApplication,
    QGroupBox,
    QLineEdit,
    QMessageBox,
)

import StreamLabsTikTokStreamKeyGenerator as gui  # noqa: E402

recorded = []


class RecordingMessageBox(QMessageBox):
    """Records modal dialogs instead of blocking the probe."""

    def exec(self):
        recorded.append(
            {
                "title": self.windowTitle(),
                "text": self.text(),
                "checkbox": self.checkBox() is not None,
                "buttons": sorted_python_buttons(self),
            }
        )
        return QMessageBox.Ok

    @staticmethod
    def information(parent, title, text, *args, **kwargs):
        recorded.append(
            {"title": title, "text": text, "checkbox": False, "buttons": ["OK"]}
        )
        return QMessageBox.Ok

    @staticmethod
    def warning(parent, title, text, *args, **kwargs):
        recorded.append(
            {"title": title, "text": text, "checkbox": False, "buttons": ["OK"]}
        )
        return QMessageBox.Ok

    @staticmethod
    def critical(parent, title, text, *args, **kwargs):
        recorded.append(
            {"title": title, "text": text, "checkbox": False, "buttons": ["OK"]}
        )
        return QMessageBox.Ok


def sorted_python_buttons(box):
    # Qt sorts buttons by role; the Rust dialogs use logical order, so normalise
    # to the set defined by each dialog kind.
    texts = [button.text().replace("&", "") for button in box.buttons()]
    if "Donate Now" in texts:
        return ["Donate Now", "OK"]
    if "Yes" in texts:
        return ["Yes", "No"]
    return ["OK"]


gui.QMessageBox = RecordingMessageBox


def dump(app):
    def line_edit(widget):
        return {"text": widget.text(), "readonly": widget.isReadOnly()}

    def tooltip(widget):
        return widget.toolTip() or None

    suggestions = app.suggestions_list
    groups = app.findChildren(QGroupBox)
    control = next(group for group in groups if group.title() == "Stream Control")

    return {
        "window": {
            "title": app.windowTitle(),
            "minimum_width": app.minimumWidth(),
            "minimum_height": app.minimumHeight(),
        },
        "group_titles": [group.title() for group in groups],
        "token_entry": {
            "placeholder": app.token_entry.placeholderText(),
            "echo_mode": "Normal"
            if app.token_entry.echoMode() == QLineEdit.Normal
            else "Password",
            "text": app.token_entry.text(),
        },
        "toggle_token": {
            "text": app.toggle_token_btn.text(),
            "tooltip": app.toggle_token_btn.toolTip(),
        },
        "load_local": {
            "text": app.load_local_btn.text(),
            "enabled": app.load_local_btn.isEnabled(),
            "tooltip": app.load_local_btn.toolTip(),
        },
        "load_online": {
            "text": app.load_online_btn.text(),
            "enabled": app.load_online_btn.isEnabled(),
            "tooltip": app.load_online_btn.toolTip(),
        },
        "account": {
            "label_width": 100,
            "username": line_edit(app.tiktok_username),
            "status": line_edit(app.app_status),
            "can_go_live": line_edit(app.can_go_live),
            "refresh": {
                "text": "Refresh Account Info",
                "tooltip": "Refresh account information",
            },
        },
        "details": {
            "title": {
                "text": app.stream_title.text(),
                "enabled": app.stream_title.isEnabled(),
            },
            "game": {
                "text": app.game_category.text(),
                "enabled": app.game_category.isEnabled(),
            },
            "suggestions": {
                "visible": suggestions.isVisibleTo(app),
                "items": [
                    suggestions.item(index).text() for index in range(suggestions.count())
                ],
            },
            "mature": {
                "text": app.mature_checkbox.text(),
                "checked": app.mature_checkbox.isChecked(),
                "enabled": app.mature_checkbox.isEnabled(),
            },
        },
        "control": {
            "minimum_width": control.minimumWidth(),
            "go_live": {
                "text": app.go_live_btn.text(),
                "enabled": app.go_live_btn.isEnabled(),
            },
            "end_live": {
                "text": app.end_live_btn.text(),
                "enabled": app.end_live_btn.isEnabled(),
            },
            "url": line_edit(app.stream_url),
            "copy_url": {"text": app.copy_url_btn.text()},
            "key": line_edit(app.stream_key),
            "copy_key": {"text": app.copy_key_btn.text()},
        },
        "bottom_buttons": [
            {"text": app.save_btn.text(), "tooltip": tooltip(app.save_btn)},
            {"text": app.help_btn.text(), "tooltip": tooltip(app.help_btn)},
            {"text": app.donate_btn.text(), "tooltip": tooltip(app.donate_btn)},
            {"text": app.monitor_btn.text(), "tooltip": tooltip(app.monitor_btn)},
        ],
        "suppress_donation_reminder": app.suppress_donation_reminder,
        "dialogs": list(recorded),
    }


def apply(app, action):
    name, _, value = action.partition("=")
    if name == "token":
        app.token_entry.setText(value)
    elif name == "title":
        app.stream_title.setText(value)
    elif name == "game":
        app.game_category.setText(value)
    elif name == "mature":
        app.mature_checkbox.setChecked(value == "1")
    elif name == "toggle-token":
        app.toggle_token_visibility()
    elif name == "save":
        app.save_config()
    elif name == "help":
        app.show_help()
    elif name == "donation":
        app.show_donation_reminder()
    elif name == "refresh":
        app.refresh_account_info()
    else:
        raise SystemExit(f"unknown action: {name}")


def main():
    application = QApplication([])
    app = gui.StreamApp()
    for action in sys.argv[1:]:
        apply(app, action)
    payload = json.dumps(dump(app), ensure_ascii=False).encode("utf-8")
    sys.stdout.buffer.write(payload + b"\n")
    sys.stdout.buffer.flush()
    application.processEvents()


if __name__ == "__main__":
    main()
