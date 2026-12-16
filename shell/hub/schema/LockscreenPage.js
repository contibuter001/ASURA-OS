.pragma library

// LockscreenPage schema.
// Configures session locking and inactivity timeouts backed by org.toren.desktop.
var rows = [
    {
        "id": "lockscreen.now",
        "label": "Lock screen now",
        "key": "lockscreen.now",
        "section": "lockscreen",
        "desc": "Lock the current session immediately with Toren Lock",
        "kind": "action",
        "keywords": "lock now screen toren lock security password"
    },
    {
        "id": "idle.lock",
        "label": "Lock session after",
        "key": "idle-lock-seconds",
        "section": "lockscreen",
        "desc": "Inactivity duration before the screen automatically locks",
        "kind": "choice",
        "src": "org.toren.desktop.idle-lock-seconds",
        "keywords": "lock idle timeout security password inactivity sleep"
    },
    {
        "id": "idle.dim",
        "label": "Dim display after",
        "key": "idle-dim-seconds",
        "section": "lockscreen",
        "desc": "Lowers display brightness before locking to reduce power consumption",
        "kind": "choice",
        "src": "org.toren.desktop.idle-dim-seconds",
        "keywords": "dim backlight brightness screen idle battery"
    },
    {
        "id": "idle.blank",
        "label": "Turn display off after",
        "key": "idle-blank-seconds",
        "section": "lockscreen",
        "desc": "Powers down displays via DPMS standby after prolonged inactivity",
        "kind": "choice",
        "src": "org.toren.desktop.idle-blank-seconds",
        "keywords": "display screen off blank dpms standby monitor power"
    },
    {
        "id": "idle.screensaver",
        "label": "Screensaver after",
        "key": "idle-screensaver-seconds",
        "section": "lockscreen",
        "desc": "Shows the screensaver after this long; any key or move ends it",
        "kind": "choice",
        "src": "org.toren.desktop.idle-screensaver-seconds",
        "keywords": "screensaver idle timeout curtain inactivity"
    },
    {
        "id": "idle.suspend",
        "label": "Suspend after",
        "key": "idle-suspend-seconds",
        "section": "lockscreen",
        "desc": "Puts the computer to sleep after this long; it locks first",
        "kind": "choice",
        "src": "org.toren.desktop.idle-suspend-seconds",
        "keywords": "suspend sleep idle timeout battery power"
    }
];
