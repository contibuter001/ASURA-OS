# The launcher

**Super+Space** opens the desktop's overview with its search box focused: one box for
apps, the calculator, the clipboard, emoji, shell commands, web search and quick actions.
Under the default desktop (`org.toren.shell desktop-shell` = `desktop`) the launcher _is_
the overview's search; there is no separate launcher window.

| Part             | Where                                                                             |
| ---------------- | --------------------------------------------------------------------------------- |
| the keybind      | `session/hyprland/binds.lua`: `toren ipc call toren togglePopover launcher`       |
| the IPC handler  | `shell-desktop/toren/TorenBridge.qml` (`togglePopover` opens the overview)        |
| the search box   | `shell-desktop/modules/ii/overview/` (`SearchWidget.qml`, `SearchBar.qml`)        |
| the result model | `shell-desktop/services/LauncherSearch.qml`, `AppSearch.qml`, `Cliphist.qml`, ... |
| its settings     | `~/.config/toren/desktop/config.json`, `search.*`                                 |

## Prefixes

Typed first, a prefix sends the query to one kind of result. They are settings, shown in
**Settings → Desktop → Tools → Search prefixes**:

| Prefix | Searches        | Setting                     |
| ------ | --------------- | --------------------------- |
| `>`    | apps only       | `search.prefix.app`         |
| `;`    | the clipboard   | `search.prefix.clipboard`   |
| `:`    | emoji           | `search.prefix.emojis`      |
| `=`    | the calculator  | `search.prefix.math`        |
| `$`    | a shell command | `search.prefix.shellCommand` |
| `?`    | the web         | `search.prefix.webSearch`   |
| `/`    | quick actions   | `search.prefix.action`      |

The web search opens `search.engineBaseUrl` with the query appended. **Forgiving search**
(`search.sloppy`) matches apps despite typos, at some cost on machines with many apps.

## History

Toren's own shell (`shell/`, removed in `acca0f6`) had a separate launcher window in
`shell/modules/launcher/`, styled from `~/.config/toren/launcher.json` with providers for
files, packages and radio. None of that runs under the default desktop, and the Hub's
**App Launcher** page, which edits `launcher.json`, shows only when the removed shell is
selected.
