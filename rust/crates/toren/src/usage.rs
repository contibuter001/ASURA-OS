//! Per-command usage texts.

pub const THEME_USAGE: &str = r#"toren theme — take the desktop's colours from one image

Usage:
  toren theme set [NAME]       switch the desktop to a named look (wallpaper,
                               light or dark, colours); no NAME lists them
  toren theme new NAME --from IMAGE [--mode dark|light] [--scheme S]
                               [--accent #RRGGBB] [--title T] [--dry-run]
                               create a user look under ~/.config/toren/themes
  toren theme remove NAME      remove a user look (shipped looks are kept)
  toren theme export NAME FILE.tar.gz   package a look for sharing
  toren theme import FILE      install a look from an exported archive
  toren theme generate [flags] IMAGE   write the shell's palette from IMAGE
  toren theme render --config CONFIG --palette CARRIER
                                fill the templates CONFIG names from CARRIER
  toren theme current          print the palette in use
  toren theme list [IMAGEDIR]  list named looks (no args) or preview IMAGEDIR
  toren theme check            assert the palette in use is readable

generate flags (matugen's names; the daemon passes them):
  --image PATH             the image, instead of the argument
  --mode dark|light|smart  smart (default) follows the image's brightness
  --scheme NAME            monochrome (default), tonal-spot, neutral, vibrant,
                           expressive, fruit-salad, rainbow, fidelity, content
  --contrast N             -1 to 1
  --lightness-dark N       --lightness-light N
  --source-color-index N   which wallpaper colour seeds the scheme, 0 is the best
  --json                   print matugen's JSON on stdout and write nothing
  --prefer, --dry-run      accepted and ignored: an explicit index wins, as in
                           matugen, and --json already writes nothing

The palette is written to $XDG_CACHE_HOME/toren/colors.json, with the tonal
ramps beside it in tones.json. The shell reads those files rather than deriving
colours itself, so picking a wallpaper repaints the system and nothing has to
restart. docs/theming.md has the keys and who writes them.
"#;

pub const RENDER_USAGE: &str = r##"Usage: toren theme render --config CONFIG --palette CARRIER

Fills every [templates.NAME] block in CONFIG (matugen's file format) from the
colours in CARRIER, a JSON file shaped {"colors": {NAME: {"default": {"hex":
"#rrggbb", ...}, "dark": ..., "light": ...}}}, and writes each output_path.
A file that is not ours, or that has a user edit, is reported and left alone.
matugen's own spelling, -c CONFIG [json] CARRIER, is accepted too.
"##;

pub const CONFIG_USAGE: &str = r#"toren config — read and write Toren's settings

Usage:
  toren config list [--page SLUG]
  toren config get SCHEMA KEY
  toren config set SCHEMA KEY VALUE
  toren config reset SCHEMA KEY
  toren config pages
  toren config export    the page registry as JSON, for the Hub window
  toren config values    every setting as JSON, for the shell

toren apps               the applications on this machine, as JSON, for the
                          shell's launcher

Every setting has a Hub page and every page has a command; "toren config
pages" prints the mapping.
"#;

pub const STATUS_USAGE: &str = r#"Usage: toren status [flags]

The current revision, the paths in use, how much drift there is, and whether
the shell and the daemon are up.

  --root DIR   operate on a tree under this directory
  --json       the update report the shell reads, as one line of JSON
"#;

pub const BINDS_USAGE: &str = r#"Usage: toren binds [flags]

Prints the keybinding catalogue as JSON: every chord, with a label and a
category. It is the same catalogue the compositor's configuration is checked
against, and the shell draws it as its cheat sheet.

  --root DIR   operate on a tree under this directory
"#;

pub const IPC_USAGE: &str = r#"Usage: toren ipc call TARGET [FUNCTION [ARGS...]]

Calls the running shell's IPC surface. The shell is found, not named: the
instance that is running is the one the call goes to, whatever tree it was
started from.

  TARGET       the shell's IPC handler, e.g. toren
  FUNCTION     the function to call, e.g. togglePopover
  ARGS...      the function's arguments, in order
"#;

pub const WM_USAGE: &str = r#"Usage: toren wm <command>

  status            the compositor, its version, workspace model and capabilities
  caps              the capability manifest, as JSON
  act <id> [args]   run a compositor action, e.g. input.touchpad toggle

act exits 3 when no compositor answers and 4 when it cannot do the action.
"#;

pub const APP_USAGE: &str = r#"Usage: toren app <subcommand> [flags]

Create and remove personal desktop apps under ~/.local/bin and
~/.local/share/applications. Updates never touch ~/.local/.

Subcommands:
  new <id>      scaffold a new app launcher script and .desktop entry
  remove <id>   remove only the files that 'toren app new' created
"#;

pub const PAGE_USAGE: &str = r#"Usage: toren page <subcommand> [flags]

Create and manage personal Settings pages under
~/.local/share/toren/hub/pages/<id>. Updates never touch /usr/share/toren/.

Subcommands:
  new <id>       scaffold Page.qml, schema.js, and manifest.json
  list           list installed user Settings pages
  remove <id>    remove a user Settings page
  audit <id|dir> audit a Settings page for imports, privilege, and commands
"#;

pub const PLUGIN_USAGE: &str = r#"Usage: toren plugin <command> [flags]

  new <id> [--bar|--desktop|--popout] [--name N] [--author "N <m>"] [--to DIR]
           [--dry-run]               scaffold a plugin folder and git-init it
                                     (--bar is the default host; adds a panel)
  audit <dir> [--json] [--allow RULE,...]
                                     check a plugin's manifest and run the static
                                     audit; --allow turns a blocking rule into a
                                     warning for this run (alias: validate)
  install <git-url|dir> [--bar] [--yes] [--allow-findings]
                                     fetch, audit and install a plugin; --bar also
                                     puts it on the bar (alias: add)
  enable <id> [--bar|--desktop|--popout|--slot S|--panel|--overlay]
                                     turn an installed plugin on
  disable <id>                       turn it off, keeping its placement
  remove <id>                        uninstall it and drop its placement
  list [--json]                      installed plugins and their placement
  catalog [--json] [--slot S]       built-in and third-party plugins
  clone <id|git-url> [--to DIR] [--id NEW]
                                     copy a plugin (a built-in included) to
                                     the user's toren-plugins folder as a new id
  update [<id>] | --all           git pull installed plugins and re-audit them

A plugin runs unsandboxed inside the shell with your permissions: install only
what you trust. See docs/plugins.md.
"#;

pub const BRIGHTNESS_USAGE: &str = r#"Usage: toren brightness <command> [--device panel|kbd|external|NAME]

  get                 the level, as a percentage
  set VALUE           40 or 40% to go there; +5, -5, 5%+ or 5%- to step
  up [N], down [N]    step N points (default 5; a keyboard steps whole levels)
  name                the backlight the device resolves to
  list                every backlight and DDC/CI monitor, and the route a change would take

--device is panel (the laptop's screen, the default), kbd (the keyboard
backlight), external (the first DDC/CI monitor), or the name of a
/sys/class/backlight or /sys/class/leds entry. A DDC/CI monitor also accepts
its ddc-N name, its DRM connector (DP-2 or card1-DP-2), or its i2c bus number.

A screen never goes below 1%. Steps are even to the eye rather than to the duty
cycle: five points of perceived brightness, so a key feels the same at 90% and at
5%. A number with no sign is a level and a number with one is a step.

A sysfs change is written through systemd-logind, which needs no privileges for
the person at the machine, then brightnessctl, then the sysfs file if it is
writable. An external monitor is written with ddcutil over its i2c bus; when the
machine has no internal panel, the default panel falls back to the first
external monitor.
"#;

pub const CLIPBOARD_USAGE: &str = r#"Usage: toren clipboard <command> [args] [--json]

  list [--json]         show clipboard history (newest first)
  clear                 clear history (keeps pinned entries)
  pin <id>              pin an entry (keeps it at top/past cap)
  unpin <id>            unpin an entry
  delete <id>           remove an entry

The shell daemon owns the clipboard history; this command talks to it.
"#;

pub const APPS_USAGE: &str = "Usage: toren apps\n       toren apps defaults [--check]\n\nPrints the applications on this machine as JSON, for the launcher.\n";

pub const UPDATE_USAGE: &str = crate::update::UPDATE_USAGE;
pub const ROLLBACK_USAGE: &str = crate::rollback::ROLLBACK_USAGE;
pub const MATERIALIZE_USAGE: &str = crate::manage::MATERIALIZE_USAGE;
pub const RESET_USAGE: &str = crate::reset::RESET_USAGE;
pub const REINSTALL_USAGE: &str = crate::reinstall::REINSTALL_USAGE;
pub const RECOVERY_USAGE: &str = crate::recovery::RECOVERY_USAGE;

pub const ICONS_USAGE: &str = r#"toren icons — the icon index the shell draws from

Usage:
  toren icons          print every icon name and its file, as JSON
  toren icons NAME...  print the file each name resolves to, one per line

The index follows the session's icon theme, the themes it inherits, Adwaita and
hicolor. An unknown name prints an empty line.
"#;
