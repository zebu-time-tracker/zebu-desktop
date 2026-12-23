// Zebu Focus: tells Zebu's own Focus tab which window is in front.
//
// GNOME lets no app ask that, so Zebu's Focus tab needs this. It says nothing
// to anyone unless Zebu is running with focus tracking turned on (the bus name
// below exists only then), and Zebu keeps what it hears on this computer.

import Gio from 'gi://Gio';
import GLib from 'gi://GLib';
import Shell from 'gi://Shell';
import {Extension} from 'resource:///org/gnome/shell/extensions/extension.js';

const NAME = 'work.zebu.desktop.Focus';
const PATH = '/work/zebu/desktop/Focus';

export default class ZebuFocus extends Extension {
    enable() {
        this._watch = Gio.bus_watch_name(Gio.BusType.SESSION, NAME, Gio.BusNameWatcherFlags.NONE,
            () => this._start(), () => this._stop());
    }

    disable() {
        // also what GNOME calls when the screen locks: nothing is in front then
        if (this._focusId)
            this._send('', '');
        this._stop();
        Gio.bus_unwatch_name(this._watch);
        this._watch = 0;
    }

    _start() {
        this._stop();
        this._focusId = global.display.connect('notify::focus-window', () => this._follow());
        this._follow();
    }

    _stop() {
        if (this._focusId)
            global.display.disconnect(this._focusId);
        this._focusId = 0;
        this._leave();
    }

    _leave() {
        if (this._window)
            this._window.disconnect(this._titleId);
        this._window = null;
        this._titleId = 0;
    }

    _follow() {
        this._leave();
        this._window = global.display.focus_window;
        if (this._window)
            this._titleId = this._window.connect('notify::title', () => this._report());
        this._report();
    }

    _report() {
        const window = this._window;
        const app = window ? Shell.WindowTracker.get_default().get_window_app(window) : null;
        this._send(app?.get_name() ?? window?.get_wm_class() ?? '', window?.get_title() ?? '');
    }

    _send(app, title) {
        Gio.DBus.session.call(NAME, PATH, NAME, 'Report', new GLib.Variant('(ss)', [app, title]),
            null, Gio.DBusCallFlags.NO_AUTO_START, 1000, null, null);
    }
}
