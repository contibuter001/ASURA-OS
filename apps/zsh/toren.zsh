# Toren OS zsh configuration
[[ ${__TOREN_ZSH_LOADED:-0} == 1 ]] && return
__TOREN_ZSH_LOADED=1

typeset -U path
path=(
  "$HOME/.local/bin"
  "$HOME/.local/share/mise/shims"
  "$HOME/.opencode/bin"
  "$HOME/.cargo/bin"
  "$HOME/.bun/bin"
  $path
)

export NVM_DIR="${NVM_DIR:-$HOME/.nvm}"
if [[ -s "$NVM_DIR/nvm.sh" ]]; then
  [[ -d "$NVM_DIR/versions/node" ]] && {
    _node_bin=$(ls -d "$NVM_DIR/versions/node"/*/bin 2>/dev/null | tail -n 1)
    [[ -n "$_node_bin" ]] && path=("$_node_bin" $path)
  }
fi

# Editor selection. $EDITOR and $VISUAL are what terminal tools open: git
# commit, sudoedit, crontab -e, visudo. They get a terminal editor, Neovim
# first, so the same editor answers in a Ghostty window, a TTY, an SSH login
# or a recovery shell, where Zed cannot start. Zed is the graphical default:
# files opened from the desktop reach it through mimeapps. An EDITOR or
# VISUAL already set (in ~/.zshrc, or `export EDITOR="zed --wait"`) wins.
for _editor in nvim nano vi; do
  if command -v "$_editor" >/dev/null 2>&1; then
    export EDITOR="${EDITOR:-$_editor}" VISUAL="${VISUAL:-$_editor}"
    break
  fi
done
unset _editor

[[ -o interactive ]] || return

_toren_cfg=${XDG_CONFIG_HOME:-$HOME/.config}
_cache=${XDG_CACHE_HOME:-$HOME/.cache}/zsh
mkdir -p "$_cache"

# Persistent command history across terminals and restarts
HISTFILE="${HISTFILE:-$HOME/.zsh_history}"
HISTSIZE="${HISTSIZE:-50000}"
SAVEHIST="${SAVEHIST:-50000}"
setopt APPEND_HISTORY SHARE_HISTORY INC_APPEND_HISTORY HIST_IGNORE_DUPS HIST_IGNORE_SPACE HIST_REDUCE_BLANKS

# Helper: evaluate and cache CLI init hooks, invalidating only when binary mtime changes
_toren_cache_eval() {
  local tool="$1"
  shift
  local bin_path cache_file
  bin_path=$(command -v "$tool" 2>/dev/null) || return
  cache_file="$_cache/init_${tool}.zsh"
  if [[ ! -f "$cache_file" || "$bin_path" -nt "$cache_file" ]]; then
    "$@" >| "$cache_file" 2>/dev/null
  fi
  source "$cache_file"
}

# Determine prompt: starship (default) or oh-my-zsh
_prompt_choice="starship"
if [[ -r "$_toren_cfg/zsh/toren-prompt" ]]; then
  _prompt_choice=$(<"$_toren_cfg/zsh/toren-prompt")
fi

if [[ "$_prompt_choice" == "oh-my-zsh" ]]; then
  export ZSH="${ZSH:-$HOME/.oh-my-zsh}"
  if [[ ! -d "$ZSH" && -d "$_toren_cfg/zsh/oh-my-zsh" ]]; then
    export ZSH="$_toren_cfg/zsh/oh-my-zsh"
  elif [[ ! -d "$ZSH" && -d "/usr/share/oh-my-zsh" ]]; then
    export ZSH="/usr/share/oh-my-zsh"
  fi
  if [[ -f "$ZSH/oh-my-zsh.sh" ]]; then
    ZSH_THEME="${ZSH_THEME:-robbyrussell}"
    source "$ZSH/oh-my-zsh.sh"
  elif command -v starship >/dev/null 2>&1; then
    _toren_cache_eval starship starship init zsh
  else
    autoload -Uz colors && colors 2>/dev/null || true
    PROMPT='%F{red}toren%f %F{blue}%~%f %# '
  fi
else
  # Starship prompt (default)
  if command -v starship >/dev/null 2>&1; then
    if [[ -z $STARSHIP_CONFIG ]]; then
      if [[ -e $_toren_cfg/starship.toml ]]; then
        export STARSHIP_CONFIG=$_toren_cfg/starship.toml
      elif [[ -e $_toren_cfg/toren/apps/starship/starship.toml ]]; then
        export STARSHIP_CONFIG=$_toren_cfg/toren/apps/starship/starship.toml
      elif [[ -e /usr/share/toren/apps/starship/starship.toml ]]; then
        export STARSHIP_CONFIG=/usr/share/toren/apps/starship/starship.toml
      fi
    fi
    _toren_cache_eval starship starship init zsh
  else
    autoload -Uz colors && colors 2>/dev/null || true
    PROMPT='%F{red}toren%f %F{blue}%~%f %# '
  fi
fi
_toren_cache_eval zoxide zoxide init zsh --cmd cd
_toren_cache_eval mise mise activate zsh
_toren_cache_eval fzf fzf --zsh

autoload -Uz compinit
# Skip expensive security directory audits on every shell launch if dump is under 24 hours old
if [[ -n "$_cache/zcompdump"(#qN.m-1) ]]; then
  compinit -C -d "$_cache/zcompdump"
else
  compinit -d "$_cache/zcompdump"
fi

zstyle ':completion:*' menu select
zstyle ':completion:*' matcher-list 'm:{a-z}={A-Z}'
zstyle ':completion:*:descriptions' format '%F{yellow}-- %d --%f'

_toren() {
  local -a subcmds
  subcmds=(
    'update:pull Toren, update packages, refresh the desktop'
    'doctor:check this machine (config drift, services, session, desktop)'
    'refresh:apply installed desktop changes to the running session'
    'reload:reload the running shell and daemon'
    'status:revision, paths, and how much drift'
    'layout:manage workspace layout (tile, scroll, master, monocle, float)'
    'channel:get or set update channel (stable, unstable)'
    'theme:take the desktop colours from one image'
    'config:read and write Toren settings'
    'install:launch guided Toren Linux system installer'
    'reinstall:re-apply Toren files for currently installed commit'
    'rollback:re-materialize the previous revision'
    'materialize:re-lay the base, clobbering shipped content'
    'reset:drop one user edit back to the base'
    'hardware:read this machine and profile database'
    'kernel:manage Void Linux kernel series'
    'power:manage CPU governors, battery thresholds, and sleep modes'
    'gpu:inspect GPUs and offload commands'
    'brightness:screen and keyboard backlight control'
    'mirror:choose the Void mirror packages download from'
    'pkg:install, remove, search or move packages'
    'bundle:install curated app bundles (gaming, dev, editors, creative, office)'
    'hold:hold packages back from updates'
    'unhold:release held packages'
    'clean:remove orphaned packages and package cache'
    'firmware:check or install device firmware updates'
    'notify-updates:check once for updates or reboot and notify'
    'enable:switch an optional service on'
    'disable:switch an optional service off'
    'snapshot:take or list Btrfs snapshots'
    'hibernate:manage hibernation and swapfile'
    'fingerprint:manage fingerprint reader and PAM auth'
    'greeter:toggle or preview Toren login screen'
    'vm:manage virtual machines'
    'plugin:manage shell plugins (new, audit, install, enable, remove)'
    'role:switch system roles (developer, security, gamer)'
    'share:share files across devices with Tailscale'
    'hook:run or list user extension hooks'
    'migrate:run pending one-time fixes'
    'recovery:guided recovery menu on TTY'
    'adopt:adopt Toren shell on existing Void Linux'
    'menu:open the Toren menu'
    'manual:read the user manual'
    'map:write a machine map for people and AI agents'
    'wm:compositor seam (status, caps, act)'
    'ipc:call the running shell IPC surface'
    'apps:list applications as JSON'
    'binds:list keybindings as JSON'
    'icons:list icon index as JSON'
    'state:live desktop state as JSON'
    'windows:switchable windows in MRU order'
    'version:print version'
    'help:show help'
  )

  if (( CURRENT == 2 )); then
    _describe -V -t commands 'toren command' subcmds
    return
  fi

  case "${words[2]}" in
    layout)
      if (( CURRENT == 3 )); then
        local -a verbs=('status:show current workspace layout' 'set:set workspace layout' 'next:next layout' 'prev:previous layout' 'toggle-float:toggle floating on current workspace')
        _describe -t commands 'layout verb' verbs
      elif (( CURRENT == 4 )) && [[ "${words[3]}" == "set" ]]; then
        local -a layouts=(tile scroll master monocle float default)
        _describe -t layouts 'layout' layouts
      fi
      ;;
    update)
      _arguments '--force[apply tip without waiting for CI]' '--unstable[follow dev-unstable]' '--branch[git branch]:branch:' '--channel[channel]:channel:(stable unstable)'
      ;;
    doctor)
      _arguments '--json[output JSON]' '--fix[attempt automatic fixes]'
      ;;
    channel)
      if (( CURRENT == 3 )); then
        local -a cverbs=(get set)
        _describe -t commands 'channel verb' cverbs
      elif (( CURRENT == 4 )) && [[ "${words[3]}" == "set" ]]; then
        local -a chans=(stable unstable)
        _describe -t channels 'channel' chans
      fi
      ;;
    hardware)
      if (( CURRENT == 3 )); then
        local -a hverbs=(report match lint-profiles capture quirks)
        _describe -t commands 'hardware verb' hverbs
      fi
      ;;
    bundle)
      if (( CURRENT == 3 )); then
        local -a bundles=(gaming dev editors apps creative office)
        _describe -t bundles 'bundle' bundles
      fi
      ;;
    mirror)
      if (( CURRENT == 3 )); then
        local -a mverbs=(list set fastest)
        _describe -t commands 'mirror verb' mverbs
      fi
      ;;
    snapshot)
      if (( CURRENT == 3 )); then
        local -a sverbs=(create list delete restore)
        _describe -t commands 'snapshot verb' sverbs
      fi
      ;;
    plugin)
      if (( CURRENT == 3 )); then
        local -a pverbs=(new audit install enable disable remove list)
        _describe -t commands 'plugin verb' pverbs
      fi
      ;;
  esac
}
compdef _toren toren

# Prioritized git subcommand recommendations, delegating args/branches/files to _git
_toren_git() {
  if (( CURRENT == 2 )); then
    local -a gcmds
    gcmds=(
      'status:show working tree status'
      'add:add file contents to the index'
      'commit:record changes to the repository'
      'push:update remote refs along with associated objects'
      'pull:fetch from and integrate with another repository'
      'switch:switch branches'
      'checkout:switch branches or restore working tree files'
      'branch:list, create, or delete branches'
      'log:show commit logs'
      'diff:show changes between commits or working tree'
      'clone:clone a repository into a new directory'
      'fetch:download objects and refs from another repository'
      'stash:stash the changes in a dirty working directory'
      'rebase:reapply commits on top of another base tip'
      'merge:join two or more development histories together'
      'reset:reset current HEAD to the specified state'
      'restore:restore working tree files'
      'remote:manage set of tracked repositories'
      'tag:create, list, delete or verify a tag object'
      'cherry-pick:apply the changes introduced by existing commits'
    )
    _describe -V -t commands 'git command' gcmds
    return
  fi
  (( $+functions[_git] )) || autoload -Uz _git
  _git "$@"
}
compdef _toren_git git

ZSH_AUTOSUGGEST_STRATEGY=(history completion)
ZSH_AUTOSUGGEST_HIGHLIGHT_STYLE='fg=#8A8A8A'
for _p in \
  /usr/share/zsh/plugins/zsh-autosuggestions/zsh-autosuggestions.zsh \
  /usr/share/zsh-autosuggestions/zsh-autosuggestions.zsh; do
  if [[ -r "$_p" ]]; then
    source "$_p"
    break
  fi
done

# History substring search (up/down arrows search history with current buffer)
for _p in \
  /usr/share/zsh/plugins/zsh-history-substring-search/zsh-history-substring-search.zsh \
  /usr/share/zsh-history-substring-search/zsh-history-substring-search.zsh; do
  if [[ -r "$_p" ]]; then
    source "$_p"
    bindkey '^[[A' history-substring-search-up
    bindkey '^[[B' history-substring-search-down
    break
  fi
done

# Atuin for enhanced history (cached init)
_toren_cache_eval atuin atuin init zsh --disable-up-arrow

# Sourced last: the highlighter wraps the widgets that exist when it loads.
for _p in \
  /usr/share/zsh/plugins/zsh-syntax-highlighting/zsh-syntax-highlighting.zsh \
  /usr/share/zsh-syntax-highlighting/zsh-syntax-highlighting.zsh; do
  if [[ -r "$_p" ]]; then
    source "$_p"
    break
  fi
done
unset _p
if (( ${+ZSH_HIGHLIGHT_STYLES} )); then
  ZSH_HIGHLIGHT_STYLES[default]='none'
  ZSH_HIGHLIGHT_STYLES[command]='fg=green,bold'
  ZSH_HIGHLIGHT_STYLES[hashed-command]='fg=green,bold'
  ZSH_HIGHLIGHT_STYLES[builtin]='fg=green,bold'
  ZSH_HIGHLIGHT_STYLES[function]='fg=green,bold'
  ZSH_HIGHLIGHT_STYLES[alias]='fg=green,bold'
  ZSH_HIGHLIGHT_STYLES[suffix-alias]='fg=green,bold'
  ZSH_HIGHLIGHT_STYLES[global-alias]='fg=cyan,bold'
  ZSH_HIGHLIGHT_STYLES[reserved-word]='fg=yellow,bold'
  ZSH_HIGHLIGHT_STYLES[precommand]='fg=yellow,bold'
  ZSH_HIGHLIGHT_STYLES[commandseparator]='fg=magenta'
  ZSH_HIGHLIGHT_STYLES[single-hyphen-option]='fg=cyan'
  ZSH_HIGHLIGHT_STYLES[double-hyphen-option]='fg=cyan'
  ZSH_HIGHLIGHT_STYLES[single-quoted-argument]='fg=yellow'
  ZSH_HIGHLIGHT_STYLES[double-quoted-argument]='fg=yellow'
  ZSH_HIGHLIGHT_STYLES[dollar-quoted-argument]='fg=yellow'
  ZSH_HIGHLIGHT_STYLES[redirection]='fg=magenta'
  ZSH_HIGHLIGHT_STYLES[named-fd]='fg=magenta'
  ZSH_HIGHLIGHT_STYLES[numeric-fd]='fg=magenta'
  ZSH_HIGHLIGHT_STYLES[globbing]='fg=blue,bold'
  ZSH_HIGHLIGHT_STYLES[history-expansion]='fg=blue,bold'
  ZSH_HIGHLIGHT_STYLES[path]='underline'
  ZSH_HIGHLIGHT_STYLES[comment]='fg=#8A8A8A'
  ZSH_HIGHLIGHT_STYLES[unknown-token]='fg=red,bold'
fi

if command -v eza >/dev/null 2>&1; then
  alias ls='eza -lh --group-directories-first'
  alias lsa='ls -a'
  alias lt='eza --tree --level=2 --long --git'
  alias lta='lt -a'
fi

if command -v git >/dev/null 2>&1; then
  alias gs='git status -sb'
  alias ga='git add'
  alias gaa='git add -A'
  alias gc='git commit -m'
  alias gp='git push'
  alias gpl='git pull'
  alias gco='git checkout'
  alias gsw='git switch'
  alias gb='git branch'
  alias gd='git diff'
  alias gl='git log --oneline --graph --decorate -n 20'
fi

# Fastfetch wrapper and startup banner.
# Fastfetch has no Toren logo. With no config it follows ID_LIKE=void and
# draws Void's mark. A config wins; otherwise the shipped Toren art is used.
_toren_fastfetch() {
  local cfg="${XDG_CONFIG_HOME:-$HOME/.config}/fastfetch/config.jsonc"
  local logo="" c
  if [[ -r $cfg ]]; then
    command fastfetch "$@"
    return
  fi
  for c in \
    /usr/share/toren/branding/toren-logo.txt \
    /usr/share/toren/branding/fastfetch-ascii.txt \
    "${XDG_CONFIG_HOME:-$HOME/.config}/toren/branding/fastfetch-ascii.txt"
  do
    if [[ -r $c ]]; then
      logo=$c
      break
    fi
  done
  if [[ -n $logo ]]; then
    command fastfetch --file-raw "$logo" "$@"
  else
    command fastfetch --logo none "$@"
  fi
}

fast() {
  if [[ "$1" == "fetch" ]]; then
    shift
  fi
  _toren_fastfetch "$@"
}

if [[ -o interactive ]] && command -v fastfetch >/dev/null 2>&1; then
  # Display system summary on top-level terminal launch, suppressing in subshells
  if [[ -z "$__TOREN_FASTFETCH_SHOWN" ]]; then
    # Suppress fastfetch on bare Linux console VTs (tty1..tty7) before graphical session starts
    local _tty
    _tty=$(tty 2>/dev/null || true)
    if [[ "$_tty" != /dev/tty[0-9]* && ( -n "$WAYLAND_DISPLAY" || -n "$DISPLAY" || "$XDG_SESSION_TYPE" == "wayland" ) ]]; then
      export __TOREN_FASTFETCH_SHOWN=1
      _toren_fastfetch
    fi
  fi
fi

# Opt-in mimalloc high-performance allocator wrapper
with-mimalloc() {
  if [[ -f /usr/lib/libmimalloc.so.3 ]]; then
    LD_PRELOAD="/usr/lib/libmimalloc.so.3${LD_PRELOAD:+:$LD_PRELOAD}" "$@"
  elif [[ -f /usr/lib/libmimalloc.so ]]; then
    LD_PRELOAD="/usr/lib/libmimalloc.so${LD_PRELOAD:+:$LD_PRELOAD}" "$@"
  else
    "$@"
  fi
}

# Ghostty injects its integration into the shell it starts itself; this covers
# nested shells (exec zsh, tmux, sudo -E). The script guards against a second load.
if [[ -n $GHOSTTY_RESOURCES_DIR ]]; then
  source "$GHOSTTY_RESOURCES_DIR"/shell-integration/zsh/ghostty-integration
fi

# User overrides if present
[[ -r "$_toren_cfg/zsh/user.zsh" ]] && source "$_toren_cfg/zsh/user.zsh"

unset _toren_cfg _cache
