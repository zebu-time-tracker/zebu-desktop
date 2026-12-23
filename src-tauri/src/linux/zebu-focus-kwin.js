// Tells Zebu's own Focus tab which window is in front (KDE Plasma 5 and 6).
// Loaded while focus tracking is on and unloaded when it is turned off.
var NAME = 'work.zebu.desktop.Focus';
var followed = null;

function report(window) {
    var app = window ? String(window.desktopFileName || window.resourceClass || '') : '';
    callDBus(NAME, '/work/zebu/desktop/Focus', NAME, 'Report', app, window ? String(window.caption || '') : '');
}

function captionChanged() {
    report(followed);
}

function follow(window) {
    if (followed) {
        try {
            followed.captionChanged.disconnect(captionChanged);
        } catch (e) {
            // the window is gone, and its connections with it
        }
    }
    followed = window;
    if (window) window.captionChanged.connect(captionChanged);
    report(window);
}

(workspace.windowActivated || workspace.clientActivated).connect(follow);
follow(workspace.activeWindow || workspace.activeClient || null);
