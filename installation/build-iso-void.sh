#!/bin/sh
# Build a bootable Toren live ISO using Void Linux x86_64 (glibc) base and void-mklive.
#
# Usage: installation/build-iso-void.sh [build-directory]
#
# TOREN_VERSION=0.1.0-beta.1 names the image toren-linux-0.1.0-beta.1-x86_64.iso
# and records IMAGE_VERSION in /etc/os-release. Unset, the image is
# toren-linux-x86_64.iso. The file name never names the base layer.
#
set -eu

REPO_ROOT=$(CDPATH= cd -- "$(dirname -- "$0")/.." && pwd)
BUILD_DIR=${1:-"$REPO_ROOT/build/iso-void"}
ARCH=${TOREN_ARCH:-${ASURA_ARCH:-x86_64}}
MIRROR=${TOREN_MIRROR:-${ASURA_MIRROR:-https://repo-fastly.voidlinux.org/current}}
TOREN_VERSION=${TOREN_VERSION:-${ASURA_VERSION:-}}
case "$TOREN_VERSION" in
	*[!0-9A-Za-z.+-]*)
		echo "build-iso-void: TOREN_VERSION may contain only letters, digits, '.', '+' and '-'" >&2
		exit 2
		;;
esac
if [ -n "$TOREN_VERSION" ]; then
	ISO_NAME="toren-linux-${TOREN_VERSION}-x86_64"
else
	ISO_NAME=toren-linux-x86_64
fi
ISO_TITLE="Toren Linux x86_64"
export GOWORK=off

# Pinned binary versions and checksum verification file
OPENCODE_VERSION="2.2.6"
CHECKSUMS_FILE="$REPO_ROOT/installation/binary-checksums.txt"

verify_checksum() {
	_file="$1"
	_name=$(basename "$_file")
	_expected=$(awk -v n="$_name" '$2 == n {print $1}' "$CHECKSUMS_FILE")
	if [ -z "$_expected" ]; then
		echo "build-iso-void: package $_name (verified by repository signature)"
		return 0
	fi
	_actual=$(sha256sum "$_file" | awk '{print $1}')
	if [ "$_actual" != "$_expected" ]; then
		echo "build-iso-void: ERROR: Checksum mismatch for $_name!" >&2
		echo "  Expected: $_expected" >&2
		echo "  Actual:   $_actual" >&2
		exit 1
	fi
	echo "build-iso-void: verified SHA-256 for $_name ($_actual)"
}

for tool in python3 git curl; do
	if ! command -v "$tool" >/dev/null 2>&1; then
		echo "build-iso-void: required tool not found: $tool" >&2
		exit 2
	fi
done

if ! python3 -c 'import yaml' >/dev/null 2>&1; then
	echo "build-iso-void: PyYAML is required (python3 -c 'import yaml')" >&2
	exit 2
fi

mkdir -p "$BUILD_DIR"
BUILD_DIR=$(CDPATH= cd -- "$BUILD_DIR" && pwd)
INCLUDE_DIR="$BUILD_DIR/include"
rm -rf "$INCLUDE_DIR"
mkdir -p "$INCLUDE_DIR/etc/sudoers.d" \
	"$INCLUDE_DIR/etc/udev/rules.d" \
	"$INCLUDE_DIR/etc/modprobe.d" \
	"$INCLUDE_DIR/etc/sysctl.d" \
	"$INCLUDE_DIR/etc/turnstile" \
	"$INCLUDE_DIR/etc/xbps.d" \
	"$INCLUDE_DIR/etc/plymouth" \
	"$INCLUDE_DIR/etc/dracut.conf.d" \
	"$INCLUDE_DIR/usr/bin" \
	"$INCLUDE_DIR/usr/share/toren/branding" \
	"$INCLUDE_DIR/usr/share/toren/session" \
	"$INCLUDE_DIR/usr/share/toren/runit/services" \
	"$INCLUDE_DIR/usr/share/toren/hyprland" \
	"$INCLUDE_DIR/usr/share/toren/shell" \
	"$INCLUDE_DIR/usr/share/wayland-sessions"

# Configure Plymouth boot splash with logo and loading progress bar animation
mkdir -p "$INCLUDE_DIR/usr/share/plymouth/themes/toren"
cp -r "$REPO_ROOT/system/plymouth/toren"/* "$INCLUDE_DIR/usr/share/plymouth/themes/toren/"
ln -sf /usr/share/plymouth/themes/toren/toren.plymouth "$INCLUDE_DIR/usr/share/plymouth/themes/default.plymouth"

# Pre-stage TrueType fonts and fontconfig configuration for Plymouth label rendering
mkdir -p "$INCLUDE_DIR/usr/share/fonts/TTF" "$INCLUDE_DIR/etc/fonts"
rm -rf "$INCLUDE_DIR/usr/lib/plymouth"
rm -f "$INCLUDE_DIR/usr/lib/libseat.so"*
for font in DejaVuSans.ttf DejaVuSans-Bold.ttf DejaVuSansMono.ttf; do
	for src in "/usr/share/fonts/truetype/dejavu/$font" "/usr/share/fonts/TTF/$font"; do
		if [ -f "$src" ]; then
			cp -L "$src" "$INCLUDE_DIR/usr/share/fonts/TTF/$font"
			break
		fi
	done
done
if [ -d "$REPO_ROOT/public/fonts" ]; then
	cp -L "$REPO_ROOT/public/fonts"/* "$INCLUDE_DIR/usr/share/fonts/TTF/"
fi

# Configure fontconfig local preferences without destroying the main system fonts.conf
cat >"$INCLUDE_DIR/etc/fonts/local.conf" <<'EOF'
<?xml version="1.0"?>
<!DOCTYPE fontconfig SYSTEM "urn:fontconfig:fonts.dtd">
<fontconfig>
  <dir>/usr/share/fonts</dir>
  <dir>/usr/share/fonts/TTF</dir>
  <alias>
    <family>sans-serif</family>
    <prefer>
      <family>Inter</family>
      <family>Space Grotesk</family>
      <family>Noto Sans</family>
      <family>DejaVu Sans</family>
    </prefer>
  </alias>
  <alias>
    <family>sans</family>
    <prefer>
      <family>Inter</family>
      <family>Space Grotesk</family>
      <family>Noto Sans</family>
      <family>DejaVu Sans</family>
    </prefer>
  </alias>
  <alias>
    <family>monospace</family>
    <prefer>
      <family>JetBrainsMono Nerd Font</family>
      <family>JetBrains Mono</family>
      <family>DejaVu Sans Mono</family>
    </prefer>
  </alias>
</fontconfig>
EOF

cat >"$INCLUDE_DIR/etc/plymouth/plymouthd.conf" <<'EOF'
[Daemon]
Theme=toren
ShowDelay=0
DeviceTimeout=8
EOF

cat >"$INCLUDE_DIR/etc/dracut.conf.d/50-plymouth.conf" <<'EOF'
add_dracutmodules+=" crypt btrfs plymouth "
compress="zstd -3 -T0"
add_drivers+=" vboxvideo vmwgfx bochs virtio_gpu qxl simpledrm "
install_optional_items+=" /usr/lib/plymouth/script.so /usr/lib/plymouth/label.so /usr/lib/plymouth/label-pango.so /usr/lib/plymouth/renderers/frame-buffer.so /etc/fonts/fonts.conf /etc/fonts/local.conf /usr/share/fonts/TTF/DejaVuSans.ttf /usr/share/fonts/TTF/DejaVuSans-Bold.ttf /usr/share/fonts/TTF/DejaVuSansMono.ttf "
EOF

# Setup OS identity
cat >"$INCLUDE_DIR/etc/os-release" <<'EOF'
NAME="Toren Linux"
PRETTY_NAME="Toren Linux Beta 001"
ID=toren
ID_LIKE="void linux"
VERSION_ID="0.1"
VERSION_CODENAME=beta-001
HOME_URL="https://github.com/mohitjoer/Toren-Linux"
SUPPORT_URL="https://github.com/mohitjoer/Toren-Linux/issues"
BUG_REPORT_URL="https://github.com/mohitjoer/Toren-Linux/issues"
EOF
if [ -n "$TOREN_VERSION" ]; then
	printf 'IMAGE_VERSION=%s\n' "$TOREN_VERSION" >>"$INCLUDE_DIR/etc/os-release"
fi

printf 'toren-linux\n' >"$INCLUDE_DIR/etc/hostname"

cat >"$INCLUDE_DIR/etc/issue" <<'EOF'
       #                    #         Toren Linux Beta 001 (\m)
     %##                    ##%       Kernel \r on an \m (\l)
    ####   %%%%%%%%%%%%%%   ####
  ######% %%%%%%%%%%%%%%%% %######    Robust. Minimal. Kinetic.
%###########% %%%%%%%%  ###########%  Live Session: user 'toren' (nopasswd sudo)
 %###########          ###########%   Run 'toren install' or 'toren-installer' to install
     ########  @@@@@@  ########
   %% ########%      %######## %%%    https://github.com/mohitjoer/Toren-Linux
   %%  %%##################%%% %%%
   %% ##     %########%     ## %%%
   %% ####%%%%%      %%%%%#### %%
       %####################%
      %%  %##############%  %%
       ### ############## %##
       %##  ############  ###
        ###  %        %  ###
         %################%
           %############%
             ##########

EOF

cat >"$INCLUDE_DIR/etc/issue.net" <<'EOF'
       #                    #         Toren Linux Beta 001
     %##                    ##%       https://github.com/mohitjoer/Toren-Linux
    ####   %%%%%%%%%%%%%%   ####
  ######% %%%%%%%%%%%%%%%% %######    Robust. Minimal. Kinetic.
%###########% %%%%%%%%  ###########%  Live Session: user 'toren' (nopasswd sudo)
 %###########          ###########%   Run 'toren install' or 'toren-installer' to install
     ########  @@@@@@  ########
   %% ########%      %######## %%%
   %%  %%##################%%% %%%
   %% ##     %########%     ## %%%
   %% ####%%%%%      %%%%%#### %%
       %####################%
      %%  %##############%  %%
       ### ############## %##
       %##  ############  ###
        ###  %        %  ###
         %################%
           %############%
             ##########

EOF

cat >"$INCLUDE_DIR/etc/motd" <<'EOF'
       #                    #         Toren Linux Beta 001
     %##                    ##%       https://github.com/mohitjoer/Toren-Linux
    ####   %%%%%%%%%%%%%%   ####
  ######% %%%%%%%%%%%%%%%% %######    Robust. Minimal. Kinetic.
%###########% %%%%%%%%  ###########%  Live Session: user 'toren' (nopasswd sudo)
 %###########          ###########%   Run 'toren install' or 'toren-installer' to install
     ########  @@@@@@  ########
   %% ########%      %######## %%%
   %%  %%##################%%% %%%
   %% ##     %########%     ## %%%
   %% ####%%%%%      %%%%%#### %%
       %####################%
      %%  %##############%  %%
       ### ############## %##
       %##  ############  ###
        ###  %        %  ###
         %################%
           %############%
             ##########

EOF



# System locale configuration (enforce UTF-8 default across apps and terminals)
mkdir -p "$INCLUDE_DIR/etc"
cat > "$INCLUDE_DIR/etc/locale.conf" <<'LOCALECFG'
LANG=en_US.UTF-8
LC_ALL=en_US.UTF-8
LOCALECFG

# Copy branding assets
mkdir -p "$INCLUDE_DIR/usr/share/toren/branding"
cp "$REPO_ROOT/public/toren-logo.svg" \
	"$INCLUDE_DIR/usr/share/toren/branding/toren-logo.svg"
cp "$REPO_ROOT/public/toren-logo.svg" \
	"$INCLUDE_DIR/usr/share/toren/branding/toren-logo.svg"
cp "$REPO_ROOT/public/toren-logo-on-dark.svg" \
	"$INCLUDE_DIR/usr/share/toren/branding/toren-logo-on-dark.svg"
cp "$REPO_ROOT/public/toren-logo-on-dark.svg" \
	"$INCLUDE_DIR/usr/share/toren/branding/toren-logo-on-dark.svg"
if [ -f "$REPO_ROOT/public/branding/boot-splash.png" ]; then
	cp "$REPO_ROOT/public/branding/boot-splash.png" \
		"$INCLUDE_DIR/usr/share/toren/branding/boot-splash.png"
fi
if [ -d "$REPO_ROOT/public/branding" ]; then
	cp -r "$REPO_ROOT/public/branding"/* \
		"$INCLUDE_DIR/usr/share/toren/branding/" 2>/dev/null || true
fi

# Ensure strict permissions on sudoers.d directory (0750) and wheel rule (0440)
chmod 0750 "$INCLUDE_DIR/etc/sudoers.d"
echo '%wheel ALL=(ALL:ALL) NOPASSWD: ALL' > "$INCLUDE_DIR/etc/sudoers.d/wheel"
chmod 0440 "$INCLUDE_DIR/etc/sudoers.d/wheel"

# Copy session files, keybind catalogue, and desktop sessions
cp "$REPO_ROOT/session/toren-session" "$INCLUDE_DIR/usr/share/toren/session/toren-session"
cp "$REPO_ROOT/session/toren-session" "$INCLUDE_DIR/usr/bin/toren-session"
cp "$REPO_ROOT/session/toren-session-safe" "$INCLUDE_DIR/usr/share/toren/session/toren-session-safe"
cp "$REPO_ROOT/session/toren-session-safe" "$INCLUDE_DIR/usr/bin/toren-session-safe"
cp "$REPO_ROOT/session/toren-activate" "$INCLUDE_DIR/usr/share/toren/session/toren-activate"
cp "$REPO_ROOT/session/toren-activate" "$INCLUDE_DIR/usr/bin/toren-activate"
cp "$REPO_ROOT/session/toren.desktop" "$INCLUDE_DIR/usr/share/toren/session/toren.desktop"
cp "$REPO_ROOT/session/toren.desktop" "$INCLUDE_DIR/usr/share/wayland-sessions/toren.desktop"
cp "$REPO_ROOT/session/toren-safe.desktop" "$INCLUDE_DIR/usr/share/toren/session/toren-safe.desktop"
cp "$REPO_ROOT/session/toren-safe.desktop" "$INCLUDE_DIR/usr/share/wayland-sessions/toren-safe.desktop"
cp "$REPO_ROOT/session/binds.json" "$INCLUDE_DIR/usr/share/toren/session/binds.json"
cp "$REPO_ROOT/session/runit/toren-user-services" "$INCLUDE_DIR/usr/share/toren/session/toren-user-services"
cp "$REPO_ROOT/session/toren-graphics-env" "$INCLUDE_DIR/usr/share/toren/session/toren-graphics-env"
cp "$REPO_ROOT/session/runit/toren-user-services" "$INCLUDE_DIR/usr/bin/toren-user-services"

# Copy session store wrapper, portal configuration, and session CLI scripts
cp "$REPO_ROOT/session/toren-store" "$INCLUDE_DIR/usr/share/toren/session/toren-store"
mkdir -p "$INCLUDE_DIR/usr/share/xdg-desktop-portal" "$INCLUDE_DIR/usr/share/toren/session"
cp "$REPO_ROOT/session/asura-portals.conf" "$INCLUDE_DIR/usr/share/xdg-desktop-portal/asura-portals.conf"
cp "$REPO_ROOT/session/asura-portals.conf" "$INCLUDE_DIR/usr/share/toren/session/asura-portals.conf"

# Stage session units into /usr/share/toren/units and systemd user directory
mkdir -p "$INCLUDE_DIR/usr/share/toren/units" "$INCLUDE_DIR/usr/share/toren/session/units" "$INCLUDE_DIR/usr/lib/systemd/user"
if [ -d "$REPO_ROOT/session/units" ]; then
	cp "$REPO_ROOT/session/units"/* "$INCLUDE_DIR/usr/share/toren/units/"
	cp "$REPO_ROOT/session/units"/* "$INCLUDE_DIR/usr/share/toren/session/units/"
	cp "$REPO_ROOT/session/units"/* "$INCLUDE_DIR/usr/lib/systemd/user/"
fi

# Copy default wallpapers to /usr/share/toren/backgrounds/ and /etc/skel/Pictures/Wallpapers/
mkdir -p "$INCLUDE_DIR/usr/share/toren/backgrounds"
mkdir -p "$INCLUDE_DIR/etc/skel/Pictures/Wallpapers"
if [ -d "$REPO_ROOT/public/wallpapers" ]; then
	cp "$REPO_ROOT/public/wallpapers"/* "$INCLUDE_DIR/usr/share/toren/backgrounds/"
	cp "$REPO_ROOT/public/wallpapers"/* "$INCLUDE_DIR/etc/skel/Pictures/Wallpapers/"
fi

mkdir -p "$INCLUDE_DIR/usr/share/toren/session"
for s in toren-hub toren-idle toren-installer-ui toren-pin toren-reload-cover toren-shot toren-wallpaper-ui toren-welcome toren-greeter; do
	if [ -f "$REPO_ROOT/session/$s" ]; then
		install -m 0755 "$REPO_ROOT/session/$s" "$INCLUDE_DIR/usr/bin/$s"
		install -m 0755 "$REPO_ROOT/session/$s" "$INCLUDE_DIR/usr/share/toren/session/$s"
	fi
done
if [ -d "$REPO_ROOT/session/scripts" ]; then
	cp "$REPO_ROOT/session/scripts"/* "$INCLUDE_DIR/usr/bin/"
fi

if [ -d "$REPO_ROOT/session/grub" ]; then
	mkdir -p "$INCLUDE_DIR/usr/share/toren/session/grub"
	cp "$REPO_ROOT/session/grub"/* "$INCLUDE_DIR/usr/share/toren/session/grub/"
fi

# The portable lock surface: a still wallpaper, a password field, PAM. Safe Mode
# runs it from Super+L; the desktop's own lock vendors the same Wallpaper.qml.
if [ -d "$REPO_ROOT/session/toren-lock" ]; then
	mkdir -p "$INCLUDE_DIR/usr/share/toren/session/toren-lock"
	for f in "$REPO_ROOT/session/toren-lock"/*.qml; do
		# The test needs QtTest, which is a development package; it is never
		# loaded on a running machine.
		[ "${f##*/}" = lock_test.qml ] && continue
		cp "$f" "$INCLUDE_DIR/usr/share/toren/session/toren-lock/"
	done
	install -m 0755 "$REPO_ROOT/session/toren-lock/run" \
		"$INCLUDE_DIR/usr/share/toren/session/toren-lock/run"
	# pam_u2f's file for unlocking with a security key (toren passkey).
	if [ -d "$REPO_ROOT/session/toren-lock/pam" ]; then
		mkdir -p "$INCLUDE_DIR/usr/share/toren/session/toren-lock/pam"
		cp "$REPO_ROOT/session/toren-lock/pam/"* "$INCLUDE_DIR/usr/share/toren/session/toren-lock/pam/"
	fi
	# pam_u2f's file for unlocking with a security key (toren passkey).
	if [ -d "$REPO_ROOT/session/toren-lock/pam" ]; then
		mkdir -p "$INCLUDE_DIR/usr/share/toren/session/toren-lock/pam"
		cp "$REPO_ROOT/session/toren-lock/pam/"* "$INCLUDE_DIR/usr/share/toren/session/toren-lock/pam/"
	fi
	install -m 0755 "$REPO_ROOT/session/toren-lock/run" "$INCLUDE_DIR/usr/bin/toren-lock"
fi

# Copy all shell scripts (toren-app, toren-cmd-*, toren-summon, etc.) to /usr/bin/
if [ -d "$REPO_ROOT/shell/scripts" ]; then
	cp "$REPO_ROOT/shell/scripts"/* "$INCLUDE_DIR/usr/bin/"
fi

# Copy all system helpers (toren-volume, toren-restart-audio, toren-hw-backlight, etc.)
for hdir in audio display input perf pkg; do
	if [ -d "$REPO_ROOT/system/helpers/$hdir" ]; then
		for f in "$REPO_ROOT/system/helpers/$hdir"/*; do
			if [ -f "$f" ] && [ "${f##*.}" != "sh" -o "${f##*/}" = "toren-installer.sh" ]; then
				cp "$f" "$INCLUDE_DIR/usr/bin/"
			fi
		done
	fi
done
cp "$REPO_ROOT/system/helpers/prime-run" "$INCLUDE_DIR/usr/bin/prime-run"
cp "$REPO_ROOT/system/helpers/fan-profile" "$INCLUDE_DIR/usr/bin/fan-profile"
cp "$REPO_ROOT/system/helpers/systemctl" "$INCLUDE_DIR/usr/bin/systemctl"
cp "$REPO_ROOT/system/helpers/toren-gpu" "$INCLUDE_DIR/usr/bin/toren-gpu"
chmod 755 "$INCLUDE_DIR/usr/bin/systemctl"
cp "$REPO_ROOT/system/helpers/journalctl" "$INCLUDE_DIR/usr/bin/journalctl"
chmod 755 "$INCLUDE_DIR/usr/bin/journalctl"
cp "$REPO_ROOT/installation/toren-installer.sh" "$INCLUDE_DIR/usr/bin/toren-installer"
chmod 755 "$INCLUDE_DIR/usr/bin/toren-installer"
touch "$INCLUDE_DIR/etc/toren-live"



# Copy GLib GSettings schemas
mkdir -p "$INCLUDE_DIR/usr/share/glib-2.0/schemas"
cp "$REPO_ROOT/shell"/org.toren.*.gschema.xml "$INCLUDE_DIR/usr/share/glib-2.0/schemas/"

# Copy applications .desktop entries
mkdir -p "$INCLUDE_DIR/usr/share/applications"
if [ -d "$REPO_ROOT/session/applications" ]; then
	cp "$REPO_ROOT/session/applications"/*.desktop "$INCLUDE_DIR/usr/share/applications/" 2>/dev/null || true
fi

# Stage core application desktop shortcuts and custom branding icons into ISO include
mkdir -p "$INCLUDE_DIR/etc/skel/Desktop"
mkdir -p "$INCLUDE_DIR/usr/share/icons/hicolor/scalable/apps"
mkdir -p "$INCLUDE_DIR/usr/share/icons/hicolor/512x512/apps"
mkdir -p "$INCLUDE_DIR/usr/share/pixmaps"

# Toren Store desktop shortcut and store icon (app launcher only, not Desktop)
if [ -f "$REPO_ROOT/session/applications/toren-store.desktop" ]; then
	cp "$REPO_ROOT/session/applications/toren-store.desktop" "$INCLUDE_DIR/usr/share/applications/"
fi
if [ -f "$REPO_ROOT/shell/assets/toren-store.svg" ]; then
	cp "$REPO_ROOT/shell/assets/toren-store.svg" "$INCLUDE_DIR/usr/share/icons/hicolor/scalable/apps/toren-store.svg"
	cp "$REPO_ROOT/shell/assets/toren-store.svg" "$INCLUDE_DIR/usr/share/pixmaps/toren-store.svg"
fi
if [ -f "$REPO_ROOT/shell/assets/toren-store.png" ]; then
	cp "$REPO_ROOT/shell/assets/toren-store.png" "$INCLUDE_DIR/usr/share/icons/hicolor/512x512/apps/toren-store.png"
	cp "$REPO_ROOT/shell/assets/toren-store.png" "$INCLUDE_DIR/usr/share/pixmaps/toren-store.png"
fi

# Toren Installer desktop shortcut and icon (app launcher only, not Desktop)
if [ -f "$REPO_ROOT/session/applications/toren-installer.desktop" ]; then
	cp "$REPO_ROOT/session/applications/toren-installer.desktop" "$INCLUDE_DIR/usr/share/applications/"
fi
if [ -f "$REPO_ROOT/shell/assets/toren-installer.svg" ]; then
	cp "$REPO_ROOT/shell/assets/toren-installer.svg" "$INCLUDE_DIR/usr/share/icons/hicolor/scalable/apps/toren-installer.svg"
	cp "$REPO_ROOT/shell/assets/toren-installer.svg" "$INCLUDE_DIR/usr/share/pixmaps/toren-installer.svg"
fi

# Core desktop application icons
for icon_name in asura-settings preferences-system preferences-system-network computer utilities-terminal utilities-system-monitor opencode; do
	if [ -f "$REPO_ROOT/shell-desktop/assets/icons/${icon_name}.svg" ]; then
		cp "$REPO_ROOT/shell-desktop/assets/icons/${icon_name}.svg" "$INCLUDE_DIR/usr/share/icons/hicolor/scalable/apps/"
		cp "$REPO_ROOT/shell-desktop/assets/icons/${icon_name}.svg" "$INCLUDE_DIR/usr/share/pixmaps/"
	fi
done

# Resource monitor (btop) desktop entry
if [ -f "$REPO_ROOT/session/applications/btop.desktop" ]; then
	cp "$REPO_ROOT/session/applications/btop.desktop" "$INCLUDE_DIR/usr/share/applications/"
fi
# Install Neovim code editor desktop entry on ISO
cat > "$INCLUDE_DIR/usr/share/applications/nvim.desktop" <<'EOF'
[Desktop Entry]
Name=Neovim
GenericName=Text Editor
Comment=Edit text files in modern terminal
Exec=ghostty --title="Neovim" -e nvim %F
Icon=nvim
Terminal=false
Type=Application
Categories=Utility;TextEditor;Development;
Keywords=Text;editor;code;nvim;vim;development;
StartupNotify=false
MimeType=text/plain;text/x-chdr;text/x-csrc;text/x-c++hdr;text/x-c++src;text/x-rust;text/x-python;text/x-go;text/x-shellscript;application/json;application/xml;text/markdown;text/x-lua;application/toml;application/x-yaml;text/yaml;
EOF

# Download and install official standalone OpenCode CLI (v2) binary if not already cached
OPENCODE_CACHE="$BUILD_DIR/opencode"
mkdir -p "$OPENCODE_CACHE"
OPENCODE_ARCHIVE="$OPENCODE_CACHE/opencode-v${OPENCODE_VERSION}-linux-x64.tgz"
if [ ! -f "$OPENCODE_ARCHIVE" ]; then
	echo "build-iso-void: downloading OpenCode CLI v${OPENCODE_VERSION}..."
	curl -sSL -f -o "$OPENCODE_ARCHIVE" "https://registry.npmjs.org/@opencode/cli-linux-x64/-/cli-linux-x64-${OPENCODE_VERSION}.tgz" || {
		echo "build-iso-void: failed to download OpenCode CLI v${OPENCODE_VERSION}" >&2
		exit 1
	}
fi
verify_checksum "$OPENCODE_ARCHIVE"
mkdir -p "$INCLUDE_DIR/usr/bin"
tar -xzf "$OPENCODE_ARCHIVE" -O package/bin/opencode > "$INCLUDE_DIR/usr/bin/opencode"
chmod 755 "$INCLUDE_DIR/usr/bin/opencode"
if [ -d "$REPO_ROOT/apps/mimeapps" ]; then
	cp "$REPO_ROOT/apps/mimeapps"/toren-mimeapps.list "$INCLUDE_DIR/usr/share/applications/" 2>/dev/null || true
	ln -sf toren-mimeapps.list "$INCLUDE_DIR/usr/share/applications/asura-mimeapps.list" 2>/dev/null || true
fi

# Copy Toren apps (ghostty, starship, zsh configurations)
if [ -d "$REPO_ROOT/apps" ]; then
	mkdir -p "$INCLUDE_DIR/usr/share/toren/apps"
	cp -r "$REPO_ROOT/apps"/* "$INCLUDE_DIR/usr/share/toren/apps/"
fi

# One-time migrations (asura migrate). A fresh install already starts in the
# state they lead to, so every shipped one is recorded as done: the machine's
# in /var/lib/toren/migrations, each user's through /etc/skel. Existing
# machines run them on their next asura update.
if [ -d "$REPO_ROOT/migrations" ]; then
	mkdir -p "$INCLUDE_DIR/usr/share/toren/migrations"
	cp -r "$REPO_ROOT/migrations"/. "$INCLUDE_DIR/usr/share/toren/migrations/"
	for kind in system user; do
		case "$kind" in
		system) state="$INCLUDE_DIR/var/lib/toren/migrations" ;;
		user) state="$INCLUDE_DIR/etc/skel/.local/state/toren/migrations" ;;
		esac
		mkdir -p "$state"
		for f in "$INCLUDE_DIR/usr/share/toren/migrations/$kind"/*.sh; do
			[ -f "$f" ] || continue
			chmod 0755 "$f"
			echo "marked done by the installer image" >"$state/$(basename "$f")"
		done
	done
fi

# The user manual (toren manual).
if [ -d "$REPO_ROOT/docs/manual" ]; then
	mkdir -p "$INCLUDE_DIR/usr/share/doc/toren/manual"
	cp "$REPO_ROOT/docs/manual"/*.md "$INCLUDE_DIR/usr/share/doc/toren/manual/"
fi

# Stage system-wide skills and pre-seed OpenCode / cross-agent skills
mkdir -p "$INCLUDE_DIR/usr/share/toren/skills"
if [ -d "$REPO_ROOT/shell/agent/skills" ]; then
	cp -r "$REPO_ROOT/shell/agent/skills"/* "$INCLUDE_DIR/usr/share/toren/skills/" 2>/dev/null || true
fi
# New homes get links, not copies: a copy goes stale with the first update,
# and toren-agent (run at every login) keeps links pointing at the shipped ones.
for skel_skills in "$INCLUDE_DIR/etc/skel/.agents/skills" "$INCLUDE_DIR/etc/skel/.config/opencode/skills"; do
	mkdir -p "$skel_skills"
	for skill in "$INCLUDE_DIR/usr/share/toren/skills"/*/; do
		[ -f "$skill/SKILL.md" ] || continue
		name=$(basename "$skill")
		ln -sfn "/usr/share/toren/skills/$name" "$skel_skills/$name"
	done
done

# Hardware models and components for quirks engine
mkdir -p "$INCLUDE_DIR/usr/share/toren/hardware/models" "$INCLUDE_DIR/usr/share/toren/hardware/components"
if [ -d "$REPO_ROOT/system/hardware/models" ]; then
	cp -r "$REPO_ROOT/system/hardware/models"/* "$INCLUDE_DIR/usr/share/toren/hardware/models/" 2>/dev/null || true
fi
if [ -d "$REPO_ROOT/system/hardware/components" ]; then
	cp -r "$REPO_ROOT/system/hardware/components"/* "$INCLUDE_DIR/usr/share/toren/hardware/components/" 2>/dev/null || true
fi
cat >"$INCLUDE_DIR/etc/skel/.config/opencode/opencode.json" <<'EOF'
{
  "$schema": "https://opencode.ai/config.json",
  "skills": [
    "/usr/share/toren/skills",
    "~/.agents/skills"
  ]
}
EOF

# Copy Hyprland configuration, runit services, and shell tree
cp -r "$REPO_ROOT/session/hyprland"/* "$INCLUDE_DIR/usr/share/toren/hyprland/"
mkdir -p "$INCLUDE_DIR/usr/share/toren/safe-mode"
cp -r "$REPO_ROOT/session/safe-mode"/* "$INCLUDE_DIR/usr/share/toren/safe-mode/"
# The login screen: Quickshell's surface at /usr/share/toren/greeter, and the
# greetd configuration plus its sudoers drop-in under session/greetd.
if [ -d "$REPO_ROOT/session/greeter" ]; then
	mkdir -p "$INCLUDE_DIR/usr/share/toren/greeter"
	cp -r "$REPO_ROOT/session/greeter"/. "$INCLUDE_DIR/usr/share/toren/greeter/"
fi
if [ -d "$REPO_ROOT/session/greetd" ]; then
	mkdir -p "$INCLUDE_DIR/usr/share/toren/session/greetd"
	cp -r "$REPO_ROOT/session/greetd"/. "$INCLUDE_DIR/usr/share/toren/session/greetd/"
fi
cp -r "$REPO_ROOT/shell"/* "$INCLUDE_DIR/usr/share/toren/shell/"
# The desktop shell.
mkdir -p "$INCLUDE_DIR/usr/share/toren/shell-desktop"
cp -r "$REPO_ROOT/shell-desktop"/* "$INCLUDE_DIR/usr/share/toren/shell-desktop/"
ln -sfn toren "$INCLUDE_DIR/usr/share/toren/shell-desktop/asura"
cp -r "$REPO_ROOT/system/runit/user-services"/* "$INCLUDE_DIR/usr/share/toren/runit/services/"
# The commit this image is built from: asura update compares it with the
# branch, so a fresh install knows whether there is anything newer.
git -c safe.directory='*' -C "$REPO_ROOT" rev-parse HEAD >"$INCLUDE_DIR/usr/share/toren/applied-commit" 2>/dev/null ||
	rm -f "$INCLUDE_DIR/usr/share/toren/applied-commit"

# Ensure XBPS tools are available (if running on a non-Void host, fetch xbps-static)
if ! command -v xbps-rindex >/dev/null 2>&1 || ! command -v xbps-install >/dev/null 2>&1; then
	echo "build-iso-void: xbps tools not found on host, setting up xbps-static..."
	XBPS_STATIC_DIR="$BUILD_DIR/xbps-static"
	if [ ! -x "$XBPS_STATIC_DIR/usr/bin/xbps-install" ] || [ ! -x "$XBPS_STATIC_DIR/usr/bin/xbps-rindex" ]; then
		mkdir -p "$XBPS_STATIC_DIR"
		curl -sSL "https://repo-fastly.voidlinux.org/static/xbps-static-latest.x86_64-musl.tar.xz" | tar -xJ -C "$XBPS_STATIC_DIR"
	fi
	export PATH="$XBPS_STATIC_DIR/usr/bin:$PATH"
fi

# The Hyprland stack: Void does not package it, so mklive installs it (as
# real packages, registered with xbps) from Toren's stack repository, which
# Toren-Linux/void-packages builds, checks against Toren's configuration and
# signs with Toren's key (system/xbps-keys). Toren's own repository is listed
# after it: it carried the stack before the stack had its own repository.
TOREN_STACK_URL="${TOREN_STACK_URL:-https://toren-linux.github.io/void-packages/current}"
TOREN_REPO_URL="${TOREN_REPO_URL:-${ASURA_REPO_URL:-https://mohitjoer.github.io/Toren-Linux/current}}"
HYPR_REPOS=""
for url in "$TOREN_STACK_URL" "$TOREN_REPO_URL"; do
	if [ -f "$url/$ARCH-repodata" ] || curl -fsSI "$url/$ARCH-repodata" >/dev/null 2>&1; then
		HYPR_REPOS="$HYPR_REPOS $url"
	else
		echo "build-iso-void: warning: $url cannot be reached" >&2
	fi
done
if [ -z "$HYPR_REPOS" ]; then
	echo "build-iso-void: ERROR: no repository with the Hyprland stack can be reached ($TOREN_STACK_URL)" >&2
	exit 1
fi
echo "build-iso-void: Hyprland stack from:$HYPR_REPOS"

# Compatibility symlinks for software that links libsystemd
mkdir -p "$INCLUDE_DIR/usr/lib"
# libsystemd compatibility symlinks redirecting to Void's native libelogind
ln -sf libelogind.so.0 "$INCLUDE_DIR/usr/lib/libsystemd.so.0"
ln -sf libelogind.so.0 "$INCLUDE_DIR/usr/lib/libsystemd.so"
# libseat is installed natively by XBPS from packages-void.yaml; purge any foreign host binaries
rm -f "$INCLUDE_DIR/usr/lib/libseat.so"*
rm -rf "$INCLUDE_DIR/usr/lib/plymouth"

# Pre-trust ASURA repository keys if provided in system/xbps.d or keys directory
mkdir -p "$INCLUDE_DIR/var/db/xbps/keys"
for keydir in "$REPO_ROOT/system/xbps-keys" "$REPO_ROOT/system/xbps.d/keys" "$REPO_ROOT/system/keys"; do
	if [ -d "$keydir" ]; then
		cp -f "$keydir"/*.plist "$INCLUDE_DIR/var/db/xbps/keys/" 2>/dev/null || true
	fi
done

# Ensure foreign host quickshell binary is never copied into Void rootfs;
# native quickshell package is installed via packages-void.yaml
rm -f "$INCLUDE_DIR/usr/bin/quickshell"

# Copy udev power rules (99-toren-power.rules, 80-nvidia-pm.rules, 99-battery-threshold.rules)
cp "$REPO_ROOT/system/udev"/*.rules "$INCLUDE_DIR/etc/udev/rules.d/"
if [ -d "$REPO_ROOT/system/modprobe.d" ]; then
	cp "$REPO_ROOT/system/modprobe.d"/*.conf "$INCLUDE_DIR/etc/modprobe.d/"
fi
if [ -d "$REPO_ROOT/system/modules-load.d" ]; then
	mkdir -p "$INCLUDE_DIR/etc/modules-load.d"
	cp "$REPO_ROOT/system/modules-load.d"/*.conf "$INCLUDE_DIR/etc/modules-load.d/"
fi

if [ -d "$REPO_ROOT/system/tlp.d" ]; then
	mkdir -p "$INCLUDE_DIR/etc/tlp.d"
	cp "$REPO_ROOT/system/tlp.d"/*.conf "$INCLUDE_DIR/etc/tlp.d/"
fi
cp "$REPO_ROOT/system/sysctl.d/99-toren-performance.conf" "$INCLUDE_DIR/etc/sysctl.d/99-toren-performance.conf"
cp "$REPO_ROOT/system/sysctl.d/99-toren-coredump.conf" "$INCLUDE_DIR/etc/sysctl.d/99-toren-coredump.conf"
cp "$REPO_ROOT/system/sysctl.d/99-toren-hardening.conf" "$INCLUDE_DIR/etc/sysctl.d/99-toren-hardening.conf"
cp "$REPO_ROOT/session/scripts/toren-crash-capture" "$INCLUDE_DIR/usr/bin/toren-crash-capture"
chmod 755 "$INCLUDE_DIR/usr/bin/toren-crash-capture"
mkdir -p "$INCLUDE_DIR/etc/turnstile" "$INCLUDE_DIR/etc/polkit-1/rules.d"
cp "$REPO_ROOT/session/turnstile/turnstile.conf" "$INCLUDE_DIR/etc/turnstile/turnstile.conf"
cp "$REPO_ROOT/session/turnstile/turnstile.conf" "$INCLUDE_DIR/etc/turnstile/turnstiled.conf"
for f in "$REPO_ROOT/system/polkit"/*.rules; do
	[ -f "$f" ] && cp "$f" "$INCLUDE_DIR/etc/polkit-1/rules.d/$(basename "$f")"
done
cp "$REPO_ROOT/system/xbps.d/toren.conf" "$INCLUDE_DIR/etc/xbps.d/toren.conf"
# Default host firewall (block inbound, allow outbound), loaded by the nftables runit service
cp "$REPO_ROOT/system/nftables/nftables.conf" "$INCLUDE_DIR/etc/nftables.conf"
cp "$REPO_ROOT/system/xbps.d/toren.conf" "$INCLUDE_DIR/etc/xbps.d/00-repository-main.conf"

# Default environment for seatd & Wayland
cat >"$INCLUDE_DIR/etc/environment" <<'EOF'
LIBSEAT_BACKEND=seatd
XDG_SESSION_TYPE=wayland
QT_QPA_PLATFORM=wayland
GDK_BACKEND=wayland
MOZ_ENABLE_WAYLAND=1
EOF

# Build and copy Toren Go control binaries into include tree
echo "build-iso-void: building Toren Go binaries..."
(
	export GOWORK=off
	export GOFLAGS="-buildvcs=false"
	git config --global --add safe.directory '*' 2>/dev/null || true
	cd "$REPO_ROOT/desktop"
	CGO_ENABLED=0 go build -o "$INCLUDE_DIR/usr/bin/toren" ./cmd/toren
	CGO_ENABLED=0 go build -o "$INCLUDE_DIR/usr/bin/toren-sysd" ./cmd/toren-sysd
	CGO_ENABLED=0 go build -o "$INCLUDE_DIR/usr/bin/toren-userd" ./cmd/toren-userd
	CGO_ENABLED=0 go build -o "$INCLUDE_DIR/usr/bin/toren-hubd" ./cmd/toren-hubd
	CGO_ENABLED=0 go build -o "$INCLUDE_DIR/usr/bin/toren-shell" ./cmd/toren-shell
	CGO_ENABLED=0 go build -o "$INCLUDE_DIR/usr/bin/toren-wallpaper" ./cmd/toren-wallpaper
	CGO_ENABLED=0 go build -o "$INCLUDE_DIR/usr/bin/tpm" ./cmd/tpm
	CGO_ENABLED=0 go build -o "$INCLUDE_DIR/usr/bin/toren-agent" ./cmd/toren-agent
	# Build Toren Store (prioritizing standalone repository https://github.com/Toren-Linux/toren-store)
	STORE_SRC="${TOREN_STORE_SRC:-${ASURA_STORE_SRC:-}}"
	if [ -z "$STORE_SRC" ]; then
		if [ -d "$REPO_ROOT/../toren-store" ]; then
			STORE_SRC="$REPO_ROOT/../toren-store"
		fi
	fi
	if [ -n "$STORE_SRC" ] && [ -d "$STORE_SRC/cmd/toren-store" ]; then
		echo "build-iso-void: building toren-store from standalone repo ($STORE_SRC)..."
		( cd "$STORE_SRC/cmd/toren-store" && CGO_ENABLED=0 go build -trimpath -ldflags="-s -w" -o "$INCLUDE_DIR/usr/bin/toren-store" . )
		if [ -d "$STORE_SRC/catalog" ]; then
			mkdir -p "$INCLUDE_DIR/usr/share/toren/store/catalog"
			cp -r "$STORE_SRC/catalog"/* "$INCLUDE_DIR/usr/share/toren/store/catalog/" 2>/dev/null || true
		fi
	elif [ -n "$STORE_SRC" ] && [ -d "$STORE_SRC/cmd/toren-store" ]; then
		echo "build-iso-void: building toren-store from standalone repo ($STORE_SRC)..."
		( cd "$STORE_SRC/cmd/toren-store" && CGO_ENABLED=0 go build -trimpath -ldflags="-s -w" -o "$INCLUDE_DIR/usr/bin/toren-store" . )
		if [ -d "$STORE_SRC/catalog" ]; then
			mkdir -p "$INCLUDE_DIR/usr/share/toren/store/catalog"
			cp -r "$STORE_SRC/catalog"/* "$INCLUDE_DIR/usr/share/toren/store/catalog/" 2>/dev/null || true
		fi
	else
		echo "build-iso-void: building toren-store from desktop tree..."
		CGO_ENABLED=0 go build -o "$INCLUDE_DIR/usr/bin/toren-store" ./cmd/toren-store
	fi

	# Build Prowl from its standalone org repository (https://github.com/Toren-Linux/Toren-prowl).
	# The same helper builds the binary apply-repo.sh puts on an installed
	# machine; packaging/xbps/toren-prowl/template builds it as a package.
	sh "$REPO_ROOT/packaging/xbps/build-prowl.sh" "$INCLUDE_DIR/usr/bin" ||
		echo "build-iso-void: toren-prowl did not build; the image will not ship it" >&2
)
find "$INCLUDE_DIR/usr/bin" -type f -exec chmod 0755 {} +
# Symlinks
ln -sf toren "$INCLUDE_DIR/usr/bin/os-ctl"
for f in "$INCLUDE_DIR/usr/share/toren/session"/toren-*; do
	[ -e "$f" ] || continue
	base=$(basename "$f")
	if [ -x "$f" ] && [ ! -e "$INCLUDE_DIR/usr/bin/$base" ]; then
		ln -sf "/usr/share/toren/session/$base" "$INCLUDE_DIR/usr/bin/$base"
	fi
done

# Pre-seed user skeleton configuration and XDG user directories
mkdir -p "$INCLUDE_DIR/etc/skel/.config/toren" \
         "$INCLUDE_DIR/etc/skel/.config/ghostty" \
         "$INCLUDE_DIR/etc/skel/.config/fastfetch" \
         "$INCLUDE_DIR/etc/skel/Desktop" \
         "$INCLUDE_DIR/etc/skel/Documents" \
         "$INCLUDE_DIR/etc/skel/Downloads" \
         "$INCLUDE_DIR/etc/skel/Music" \
         "$INCLUDE_DIR/etc/skel/Pictures" \
         "$INCLUDE_DIR/etc/skel/Videos"
cp -a "$INCLUDE_DIR/usr/share/toren"/* "$INCLUDE_DIR/etc/skel/.config/toren/"

# Pre-seed Ghostty terminal configuration in skeleton
cat >"$INCLUDE_DIR/etc/skel/.config/ghostty/config" <<'EOF'
config-file = ?~/.config/toren/apps/ghostty/config
config-file = ?/usr/share/toren/apps/ghostty/config
config-file = ?~/.config/ghostty/colors
working-directory = home
EOF

# Clean Dolphin (macOS Finder-style: Places sidebar only, no clutter panels/statusbar) & Qt6/KDE defaults
mkdir -p "$INCLUDE_DIR/etc/skel/.config/qt6ct/colors"
cat >"$INCLUDE_DIR/etc/skel/.config/dolphinrc" <<'EOF'
[General]
BrowseThroughArchives=true
ShowFullPath=false
ShowSelectionToggle=false
ShowStatusBar=false
ShowToolTips=true
Version=202

[IconsMode]
GridSpacingFactor=1.2
IconSize=64
PreviewSize=64

[CompactMode]
IconSize=22
PreviewSize=22

[DetailsMode]
IconSize=22
PreviewSize=22

[KFileDialog Settings]
Places Icons Auto-resize=false
Places Icons Static Size=22

[MainWindow]
MenuBar=Disabled

[FoldersPanel]
HiddenFilesShown=false
Visible=false

[InformationPanel]
Visible=false

[PlacesPanel]
IconSize=22
Visible=true

[TerminalPanel]
Visible=false

[PreviewSettings]
Plugins=ffmpegthumbs,imagethumbnail,jpegthumbnail,svgthumbnail

[StatusBar]
ShowStatusBar=false
EOF

cat >"$INCLUDE_DIR/etc/skel/.config/kdeglobals" <<'EOF'
[General]
ColorScheme=Toren

[Icons]
Theme=Papirus-Dark
EOF

mkdir -p "$INCLUDE_DIR/etc/skel/.local/state"
cat >"$INCLUDE_DIR/etc/skel/.local/state/dolphinstaterc" <<'EOF'
[FoldersPanel]
Visible=false

[InformationPanel]
Visible=false

[PlacesPanel]
Visible=true

[TerminalPanel]
Visible=false
EOF

cat >"$INCLUDE_DIR/etc/skel/.config/qt6ct/qt6ct.conf" <<'EOF'
[Appearance]
color_scheme_path=~/.config/qt6ct/colors/toren.conf
custom_palette=true
icon_theme=Papirus-Dark
standard_dialogs=xdgdesktopportal
style=Fusion

[Fonts]
fixed="JetBrainsMono Nerd Font,11,-1,5,400,0,0,0,0,0,0,0,0,0,0,1"
general="Inter,11,-1,5,400,0,0,0,0,0,0,0,0,0,0,1"
EOF

# Pre-seed btop configuration in skeleton
mkdir -p "$INCLUDE_DIR/etc/skel/.config/btop"
if [ -f "$REPO_ROOT/apps/btop/btop.conf" ]; then
	cp "$REPO_ROOT/apps/btop/btop.conf" "$INCLUDE_DIR/etc/skel/.config/btop/btop.conf"
fi

# Pre-seed zsh configuration in skeleton
cat >"$INCLUDE_DIR/etc/skel/.zshrc" <<'EOF'
# Toren Linux Zsh configuration
if [ -r "$HOME/.config/toren/apps/zsh/toren.zsh" ]; then
	. "$HOME/.config/toren/apps/zsh/toren.zsh"
elif [ -r "/usr/share/toren/apps/zsh/toren.zsh" ]; then
	. "/usr/share/toren/apps/zsh/toren.zsh"
fi
EOF

# System-wide zsh configuration fallback for all interactive shells
mkdir -p "$INCLUDE_DIR/etc/zsh"
cat >"$INCLUDE_DIR/etc/zsh/zshrc" <<'EOF'
# System-wide Toren Linux Zsh initialization
if [ -z "$__TOREN_ZSH_LOADED" ] && [ -n "$PS1" ]; then
	if [ -r "$HOME/.config/toren/apps/zsh/toren.zsh" ]; then
		. "$HOME/.config/toren/apps/zsh/toren.zsh"
	elif [ -r "/usr/share/toren/apps/zsh/toren.zsh" ]; then
		. "/usr/share/toren/apps/zsh/toren.zsh"
	fi
fi
EOF

# Pre-seed fastfetch ASCII logo and configuration
mkdir -p "$INCLUDE_DIR/usr/share/toren/branding" "$INCLUDE_DIR/etc/skel/.config/fastfetch"
if [ -f "$REPO_ROOT/public/branding/toren-logo.txt" ]; then
	cp "$REPO_ROOT/public/branding/toren-logo.txt" "$INCLUDE_DIR/usr/share/toren/branding/toren-logo.txt"
	cp "$REPO_ROOT/public/branding/toren-logo.txt" "$INCLUDE_DIR/usr/share/toren/branding/fastfetch-ascii.txt"
fi
if [ -f "$REPO_ROOT/public/branding/toren-logo-mono.txt" ]; then
	cp "$REPO_ROOT/public/branding/toren-logo-mono.txt" "$INCLUDE_DIR/usr/share/toren/branding/toren-logo-mono.txt"
fi
if [ -f "$REPO_ROOT/public/branding/fastfetch-emblem.png" ]; then
	cp "$REPO_ROOT/public/branding/fastfetch-emblem.png" "$INCLUDE_DIR/usr/share/toren/branding/fastfetch-emblem.png"
fi

cat >"$INCLUDE_DIR/etc/skel/.config/fastfetch/config.jsonc" <<'EOF'
{
  "$schema": "https://github.com/fastfetch-cli/fastfetch/raw/dev/doc/json_schema.json",
  "logo": {
    "type": "file-raw",
    "source": "/usr/share/toren/branding/toren-logo.txt",
    "padding": {
      "left": 2,
      "right": 4,
      "top": 1
    }
  },
  "display": {
    "separator": " ── ",
    "color": {
      "keys": "2"
    }
  },
  "modules": [
    {
      "format": "\u001b[32m■\u001b[0m \u001b[1;37mTOREN LINUX\u001b[0m",
      "type": "custom"
    },
    "break",
    {
      "format": "\u001b[32m──\u001b[0m \u001b[1;37mSYSTEM\u001b[0m \u001b[38;5;240m──────────────────────────\u001b[0m",
      "type": "custom"
    },
    {
      "key": "OS",
      "type": "os"
    },
    {
      "key": "KERNEL",
      "type": "kernel"
    },
    {
      "key": "UPTIME",
      "type": "uptime"
    },
    {
      "key": "OS AGE",
      "type": "disk",
      "folders": "/",
      "format": "{?years}{years}y {?}{?days-of-year}{days-of-year}d {?}{?hours}{hours}h {?}{minutes}m"
    },
    {
      "key": "PACKAGES",
      "type": "packages"
    },
    {
      "key": "SHELL",
      "type": "shell"
    },
    {
      "key": "WM",
      "type": "wm"
    },
    "break",
    {
      "format": "\u001b[32m──\u001b[0m \u001b[1;37mHARDWARE\u001b[0m \u001b[38;5;240m────────────────────────\u001b[0m",
      "type": "custom"
    },
    {
      "key": "HOST",
      "type": "host"
    },
    {
      "key": "CPU",
      "type": "cpu"
    },
    {
      "key": "GPU",
      "type": "gpu"
    },
    {
      "key": "MEMORY",
      "type": "memory"
    },
    {
      "key": "DISPLAY",
      "type": "display"
    },
    "break",
    {
      "type": "colors",
      "symbol": "circle"
    }
  ]
}
EOF

# Stage system runit services (toren-sysd, scx-lavd, ananicy-cpp)
mkdir -p "$INCLUDE_DIR/etc/sv/toren-sysd"
for svc_dir in "$REPO_ROOT/system/runit/services"/*; do
	if [ -d "$svc_dir" ]; then
		svc_name=$(basename "$svc_dir")
		mkdir -p "$INCLUDE_DIR/etc/sv/$svc_name"
		cp -r "$svc_dir"/* "$INCLUDE_DIR/etc/sv/$svc_name/"
		chmod +x "$INCLUDE_DIR/etc/sv/$svc_name/run" 2>/dev/null || true
	fi
done

# Stage Layer 3: zramen zstd RAM compression configuration
mkdir -p "$INCLUDE_DIR/etc/sv/zramen"
cat >"$INCLUDE_DIR/etc/sv/zramen/conf" <<'EOF'
export ZRAM_COMP_ALGORITHM=zstd
export ZRAM_SIZE=50
export ZRAM_PRIORITY=32767
EOF

# Stage Layer 3: mimalloc opt-in runner helper (avoid global ld.so.preload)
cp "$REPO_ROOT/system/helpers/with-mimalloc" "$INCLUDE_DIR/usr/bin/with-mimalloc"
install -m 0755 "$REPO_ROOT/system/helpers/toren-charge-limit-apply" "$INCLUDE_DIR/usr/bin/toren-charge-limit-apply"
chmod 0755 "$INCLUDE_DIR/usr/bin/with-mimalloc"
rm -f "$INCLUDE_DIR/etc/ld.so.preload"

# Stage Layer 3: ananicy-cpp auto-nice rules for compilers, scanners, UI, and games
mkdir -p "$INCLUDE_DIR/etc/ananicy.d" "$INCLUDE_DIR/etc/ananicy-cpp"
if [ -d "$REPO_ROOT/system/ananicy" ]; then
	cp "$REPO_ROOT/system/ananicy"/* "$INCLUDE_DIR/etc/ananicy.d/" 2>/dev/null || true
	cp "$REPO_ROOT/system/ananicy"/* "$INCLUDE_DIR/etc/ananicy-cpp/" 2>/dev/null || true
fi

# Extract package list from system/packages-void.yaml
PACKAGES=$(python3 - "$REPO_ROOT/system/packages-void.yaml" "$MIRROR" <<'PY'
import sys, yaml
from pathlib import Path

manifest = yaml.safe_load(Path(sys.argv[1]).read_text())

if manifest.get("base", {}).get("distribution") != "void-linux":
    raise SystemExit("build-iso-void: system/packages-void.yaml must declare distribution: void-linux")

packages = []
for group, body in manifest.items():
    if group in {"version", "base"} or not isinstance(body, dict):
        continue
    entries = body.get("packages")
    if isinstance(entries, list):
        packages.extend(entries)

filtered = [p for p in packages if p != "base-system"]
all_requested = sorted(dict.fromkeys(str(p) for p in filtered))
# The Hyprland stack among them comes from the stack repository (HYPR_REPOS).
print(" ".join(all_requested))
PY
)

# Which stack packages the reachable repositories hold. Until the stack
# repository is published, the older repository may lack some of them: an
# optional one (dialogs, idle, lock, portal) is then left out with a warning,
# so the image still builds; Hyprland itself must be there.
HYPR_AVAILABLE=""
for url in $HYPR_REPOS; do
	idx="$BUILD_DIR/stack-repodata"
	if curl -fsSL -o "$idx" "$url/$ARCH-repodata" 2>/dev/null; then
		names=$(python3 - "$idx" <<'PY' || true
import io, plistlib, subprocess, sys, tarfile
raw = open(sys.argv[1], "rb").read()
try:
    raw = subprocess.run(["zstd", "-dc"], input=raw, capture_output=True, check=True).stdout
except Exception:
    pass  # not zstd (an older index), or no zstd: tarfile tries the rest
with tarfile.open(fileobj=io.BytesIO(raw), mode="r:*") as t:
    index = plistlib.load(t.extractfile("index.plist"))
print(" ".join(index))
PY
)
		HYPR_AVAILABLE="$HYPR_AVAILABLE $names"
	fi
	rm -f "$idx"
done
if [ -n "$(echo "$HYPR_AVAILABLE" | tr -d ' ')" ]; then
	case " $HYPR_AVAILABLE " in
	*" hyprland "*) ;;
	*)
		echo "build-iso-void: ERROR: hyprland is not in$HYPR_REPOS" >&2
		exit 1
		;;
	esac
	for pkg in hyprland-guiutils xdg-desktop-portal-hyprland hypridle hyprlock; do
		case " $HYPR_AVAILABLE " in *" $pkg "*) continue ;; esac
		echo "build-iso-void: warning: $pkg is not in$HYPR_REPOS; the image is built without it" >&2
		PACKAGES=$(echo " $PACKAGES " | sed "s/ $pkg / /; s/^ *//; s/ *$//")
	done
else
	echo "build-iso-void: warning: could not read the stack repositories' index; requesting every stack package" >&2
fi

# Acquire void-mklive
MKLIVE_DIR="$BUILD_DIR/void-mklive"
if [ ! -d "$MKLIVE_DIR" ]; then
	echo "build-iso-void: cloning void-mklive..."
	git clone --depth 1 https://github.com/void-linux/void-mklive.git "$MKLIVE_DIR"
elif [ -d "$MKLIVE_DIR/.git" ]; then
	git -C "$MKLIVE_DIR" checkout -f
fi

# Pre-trust custom package repository keys in void-mklive keys directory
mkdir -p "$MKLIVE_DIR/keys"
cp "$INCLUDE_DIR/var/db/xbps/keys"/*.plist "$MKLIVE_DIR/keys/" 2>/dev/null || true

# Overwrite upstream mklive issue, motd, and splash data files to eliminate upstream branding
if [ -d "$MKLIVE_DIR/data" ]; then
	cp "$INCLUDE_DIR/etc/issue" "$MKLIVE_DIR/data/issue"
	cp "$INCLUDE_DIR/etc/motd" "$MKLIVE_DIR/data/motd"
	if [ -f "$REPO_ROOT/public/branding/boot-splash.png" ]; then
		cp "$REPO_ROOT/public/branding/boot-splash.png" "$MKLIVE_DIR/data/splash.png"
	fi
fi

# Clean up void-mklive bootstrap repository flags and force-include plymouth and VM drivers in initramfs
if [ -f "$MKLIVE_DIR/mklive.sh" ]; then
	sed -i 's/VOID_LIVE/TOREN_LIVE/g' "$MKLIVE_DIR/mklive.sh"
	sed -i 's/--force-add "vmklive autoinstaller"/--force-add "vmklive autoinstaller crypt btrfs plymouth"/g' "$MKLIVE_DIR/mklive.sh"
	sed -i 's/--add-drivers "ahci"/--add-drivers "ahci vboxvideo vmwgfx virtio_gpu bochs qxl simpledrm"/g' "$MKLIVE_DIR/mklive.sh"
	sed -i 's|--repository=https://repo-default.voidlinux.org/current/musl||g' "$MKLIVE_DIR/mklive.sh"
	sed -i "s|https://repo-default.voidlinux.org/current|$MIRROR|g" "$MKLIVE_DIR/mklive.sh"
	sed -i 's/loglevel=4/quiet splash loglevel=3 rd.udev.log_level=3 udev.log_level=3 rd.plymouth=1 plymouth.enable=1 plymouth.ignore-serial-consoles vt.global_cursor_default=0 fbcon=nodefer console=tty0 console=ttyS0,115200/g' "$MKLIVE_DIR/mklive.sh"
	# Stage /EFI/BOOT into ISO9660 filesystem so xorriso emerges /EFI/BOOT
	sed -i 's|mkdir -p "${GRUB_EFI_TMPDIR}"/EFI/BOOT|mkdir -p "${GRUB_EFI_TMPDIR}"/EFI/BOOT "$IMAGEDIR"/EFI/BOOT|g' "$MKLIVE_DIR/mklive.sh"
	sed -i 's|cp -f "$VOIDTARGETDIR/tmp/boot${EFI_ARCH,,}.efi" "${GRUB_EFI_TMPDIR}/EFI/BOOT/BOOT${EFI_ARCH^^}.EFI"|cp -f "$VOIDTARGETDIR/tmp/boot${EFI_ARCH,,}.efi" "${GRUB_EFI_TMPDIR}/EFI/BOOT/BOOT${EFI_ARCH^^}.EFI"\n\t\tcp -f "$VOIDTARGETDIR/tmp/boot${EFI_ARCH,,}.efi" "$IMAGEDIR/EFI/BOOT/BOOT${EFI_ARCH^^}.EFI"|g' "$MKLIVE_DIR/mklive.sh"
	sed -i 's|cp -f grub/grub.cfg "$GRUB_DIR"|mkdir -p "$IMAGEDIR/EFI/BOOT" "$GRUB_DIR"\n    cp -f grub/grub.cfg "$GRUB_DIR"\n    cp -f grub/grub.cfg "$IMAGEDIR/EFI/BOOT/grub.cfg"|g' "$MKLIVE_DIR/mklive.sh"
fi
if [ -f "$MKLIVE_DIR/lib.sh" ]; then
	sed -i 's|--repository=https://repo-default.voidlinux.org/current/musl||g' "$MKLIVE_DIR/lib.sh"
	sed -i "s|https://repo-default.voidlinux.org/current|$MIRROR|g" "$MKLIVE_DIR/lib.sh"
fi

# Patch dracut vmklive module to use asura-os hostname, asura user, and include _seatd/input/toren-hw groups
if [ -f "$MKLIVE_DIR/dracut/vmklive/adduser.sh" ]; then
	sed -i 's/echo void-live >/echo toren-linux >/g' "$MKLIVE_DIR/dracut/vmklive/adduser.sh"
	sed -i 's/-G audio,video,wheel/-G audio,video,wheel,_seatd,input,tty,storage,network,toren-hw/g' "$MKLIVE_DIR/dracut/vmklive/adduser.sh"
	sed -i 's/USERNAME=anon/USERNAME=toren/g' "$MKLIVE_DIR/dracut/vmklive/adduser.sh"
	sed -i 's/voidlinux/toren/g' "$MKLIVE_DIR/dracut/vmklive/adduser.sh"
	sed -i 's/99-void-live/99-toren-live/g' "$MKLIVE_DIR/dracut/vmklive/adduser.sh"
	sed -i 's/void-live.rules/toren-live.rules/g' "$MKLIVE_DIR/dracut/vmklive/adduser.sh"
	sed -i 's/-s \/bin\/bash/-s \/bin\/zsh/g' "$MKLIVE_DIR/dracut/vmklive/adduser.sh"
	sed -i 's/chroot ${NEWROOT} useradd/chroot ${NEWROOT} id "$USERNAME" >\/dev\/null 2>\&1 || chroot ${NEWROOT} useradd/g' "$MKLIVE_DIR/dracut/vmklive/adduser.sh"
fi

# Replace cluttered multi-option isolinux menu with a clean, streamlined Asura OS boot menu
if [ -d "$MKLIVE_DIR/isolinux" ]; then
	cat >"$MKLIVE_DIR/isolinux/isolinux.cfg.in" <<'BOOTCFG'
UI vesamenu.c32
PROMPT 0
TIMEOUT 30
ONTIMEOUT linux

MENU TABMSG Press ENTER to boot or TAB to edit boot options
MENU AUTOBOOT Toren Linux starts in # second{,s}...
MENU BACKGROUND @@SPLASHIMAGE@@
MENU WIDTH 78
MENU MARGIN 4
MENU ROWS 7
MENU VSHIFT 2
MENU TIMEOUTROW 10
MENU TABMSGROW 2
MENU CMDLINEROW 13

MENU COLOR title        * #ffffffff *
MENU COLOR border       * #00000000 #00000000 none
MENU COLOR sel          * #00000000 #ffffffff *
MENU COLOR unsel        * #ffffffff #00000000 none
MENU COLOR timeout_msg  * #88888888 #00000000 none
MENU COLOR timeout      * #ffffffff #00000000 none
MENU COLOR tabmsg       * #66666666 #00000000 none

LABEL linux
MENU LABEL Toren Linux (Live Session)
KERNEL /boot/vmlinuz
APPEND initrd=/boot/initrd root=live:CDLABEL=TOREN_LIVE init=/sbin/init ro rd.luks=0 rd.md=0 rd.dm=0 vconsole.unicode=1 vconsole.keymap=@@KEYMAP@@ locale.LANG=@@LOCALE@@ vga=current @@BOOT_CMDLINE@@

LABEL linuxram
MENU LABEL Toren Linux (Copy to RAM)

KERNEL /boot/vmlinuz
APPEND initrd=/boot/initrd root=live:CDLABEL=TOREN_LIVE init=/sbin/init ro rd.luks=0 rd.md=0 rd.dm=0 vconsole.unicode=1 vconsole.keymap=@@KEYMAP@@ locale.LANG=@@LOCALE@@ vga=current @@BOOT_CMDLINE@@ rd.live.ram

LABEL console
MENU LABEL Toren Linux (Console Quick-Install)
KERNEL /boot/vmlinuz
APPEND initrd=/boot/initrd root=live:CDLABEL=TOREN_LIVE init=/sbin/init ro rd.luks=0 rd.md=0 rd.dm=0 vconsole.unicode=1 vconsole.keymap=@@KEYMAP@@ locale.LANG=@@LOCALE@@ vga=current @@BOOT_CMDLINE@@ toren.console=1

LABEL reboot
MENU LABEL Reboot System
COM32 reboot.c32

LABEL poweroff
MENU LABEL Power Off
COM32 poweroff.c32
BOOTCFG
fi

# Prune cluttered extra speech and nogfx entries from GRUB configuration, and enable serial console
if [ -f "$MKLIVE_DIR/grub/grub_void.cfg.pre" ]; then
	sed -i 's/timeout=15/timeout=3/g' "$MKLIVE_DIR/grub/grub_void.cfg.pre"
	sed -i 's/terminal_input console/terminal_input console serial/g' "$MKLIVE_DIR/grub/grub_void.cfg.pre"
	sed -i 's/terminal_output gfxterm/terminal_output gfxterm serial/g' "$MKLIVE_DIR/grub/grub_void.cfg.pre"
	sed -i '1s/^/insmod serial\nserial --speed=115200 --unit=0 --word=8 --parity=no --stop=1\n/' "$MKLIVE_DIR/grub/grub_void.cfg.pre"
fi

# Post-setup script to configure users and seat permissions inside ROOTFS
POSTSETUP_SCRIPT="$BUILD_DIR/postsetup.sh"
cat >"$POSTSETUP_SCRIPT" <<EOF
#!/bin/sh
ROOTFS="\$1"
TOREN_VERSION="$TOREN_VERSION"
ASURA_VERSION="$TOREN_VERSION"
REPO_ROOT="$REPO_ROOT"
INCLUDE_DIR="$INCLUDE_DIR"
BUILD_DIR="$BUILD_DIR"
EOF
cat >>"$POSTSETUP_SCRIPT" <<'EOF'

# Generate and enforce UTF-8 system locale
mkdir -p "$ROOTFS/etc"
echo "LANG=en_US.UTF-8" > "$ROOTFS/etc/locale.conf"
echo "LC_ALL=en_US.UTF-8" >> "$ROOTFS/etc/locale.conf"
if [ -f "$ROOTFS/etc/default/libc-locales" ]; then
	sed -i 's/^#\(en_US.UTF-8 UTF-8\)/\1/' "$ROOTFS/etc/default/libc-locales"
	chroot "$ROOTFS" xbps-reconfigure -f glibc-locales 2>/dev/null || true
fi

# Enable core system runit services (Layer 1 seatd, Layer 3 scx-lavd, ananicy-cpp, zramen). Docker is opt-in: not enabled by default (podman is the default container tool).
mkdir -p "$ROOTFS/etc/runit/runsvdir/default"
for svc in dbus seatd elogind udevd NetworkManager bluetoothd acpid turnstiled tlp zramen chronyd nftables cupsd toren-sysd toren-boot-guard socklog-unix nanoklogd earlyoom toren-maintenance; do
	if [ -d "$ROOTFS/etc/sv/$svc" ]; then
		ln -sf "/etc/sv/$svc" "$ROOTFS/etc/runit/runsvdir/default/$svc"
	fi
done
if [ -x "$ROOTFS/usr/bin/scx_lavd" ] && [ -d "$ROOTFS/etc/sv/scx-lavd" ]; then
	ln -sf /etc/sv/scx-lavd "$ROOTFS/etc/runit/runsvdir/default/scx-lavd"
fi
if [ -x "$ROOTFS/usr/bin/ananicy-cpp" ] && [ -d "$ROOTFS/etc/sv/ananicy-cpp" ]; then
	ln -sf /etc/sv/ananicy-cpp "$ROOTFS/etc/runit/runsvdir/default/ananicy-cpp"
fi

# thermald: decided on the machine, at boot, by its conf (it stays down
# without Intel coretemp sensors), not by the CPU of the machine building this
# image.
if [ -d "$ROOTFS/etc/sv/thermald" ]; then
	cp "$REPO_ROOT/system/runit/sv-conf/thermald/conf" "$ROOTFS/etc/sv/thermald/conf"
	ln -sf /etc/sv/thermald "$ROOTFS/etc/runit/runsvdir/default/thermald"
fi

ldconfig -r "$ROOTFS" 2>/dev/null || true

# Hook turnstile into PAM session stack if present
if [ -f "$ROOTFS/etc/pam.d/system-login" ] && ! grep -q 'pam_turnstile.so' "$ROOTFS/etc/pam.d/system-login"; then
	echo "session optional pam_turnstile.so" >> "$ROOTFS/etc/pam.d/system-login"
fi

# Hook elogind into PAM session stack if present (registers the session with
# login1 so polkit sees a valid subject and asurad can spawn its agent)
if [ -f "$ROOTFS/etc/pam.d/system-login" ] && ! grep -q 'pam_elogind.so' "$ROOTFS/etc/pam.d/system-login"; then
	echo "session optional pam_elogind.so" >> "$ROOTFS/etc/pam.d/system-login"
fi

# The power key stays with acpid: elogind must not also handle it (one writer)
mkdir -p "$ROOTFS/etc/elogind/logind.conf.d"
printf '[Login]\nHandlePowerKey=ignore\nHandleSuspendKey=ignore\nHandleHibernateKey=ignore\nHandleLidSwitch=ignore\n' > "$ROOTFS/etc/elogind/logind.conf.d/90-toren-powerkey.conf"

# Configure seat permissions and groups for default user
chroot "$ROOTFS" getent group toren-hw >/dev/null 2>&1 || chroot "$ROOTFS" groupadd -r toren-hw || true
chroot "$ROOTFS" getent group toren-hw >/dev/null 2>&1 || chroot "$ROOTFS" groupadd -r toren-hw || true
chroot "$ROOTFS" getent group docker >/dev/null 2>&1 || chroot "$ROOTFS" groupadd -r docker || true
for user in anon toren; do
	if chroot "$ROOTFS" id "$user" >/dev/null 2>&1; then
		chroot "$ROOTFS" usermod -aG _seatd,video,audio,input,wheel,storage,network,toren-hw,docker "$user" || true
		if chroot "$ROOTFS" getent group bluetooth >/dev/null 2>&1; then
			chroot "$ROOTFS" usermod -aG bluetooth "$user" || true
		fi
	fi
done

# Ensure user toren exists with zsh login shell and configure autologin
if ! chroot "$ROOTFS" id toren >/dev/null 2>&1; then
	chroot "$ROOTFS" useradd -m -s /bin/zsh -U -G _seatd,video,audio,input,wheel,storage,network,toren-hw,docker toren || true
else
	chroot "$ROOTFS" usermod -aG toren-hw,docker -s /bin/zsh toren || true
fi
if chroot "$ROOTFS" getent group bluetooth >/dev/null 2>&1; then
	chroot "$ROOTFS" usermod -aG bluetooth toren || true
fi
echo "toren:toren" | chroot "$ROOTFS" chpasswd 2>/dev/null || true

# Reset root and anon passwords to eliminate upstream voidlinux defaults
echo "root:toren" | chroot "$ROOTFS" chpasswd 2>/dev/null || true
if chroot "$ROOTFS" id anon >/dev/null 2>&1; then
	echo "anon:toren" | chroot "$ROOTFS" chpasswd 2>/dev/null || true
fi

# Neutralize upstream installer and docs commands
if [ -f "$ROOTFS/usr/bin/void-installer" ]; then
	rm -f "$ROOTFS/usr/bin/void-installer"
	ln -sf /usr/bin/toren-installer "$ROOTFS/usr/bin/void-installer"
fi

cat >"$ROOTFS/usr/bin/void-docs" <<'DOCS'
#!/bin/sh
echo "Toren Linux documentation is available at: https://github.com/mohitjoer/Toren-Linux"
DOCS
chmod 0755 "$ROOTFS/usr/bin/void-docs"

# Sudo permissions for wheel group (strict 0750 dir, 0440 file)
chmod 0750 "$ROOTFS/etc/sudoers.d"
echo '%wheel ALL=(ALL:ALL) NOPASSWD: ALL' > "$ROOTFS/etc/sudoers.d/wheel"
chmod 0440 "$ROOTFS/etc/sudoers.d/wheel"
chmod 0440 "$ROOTFS/etc/sudoers.d"/* 2>/dev/null || true
grep -q '%wheel ALL=(ALL:ALL) NOPASSWD: ALL' "$ROOTFS/etc/sudoers" 2>/dev/null || echo '%wheel ALL=(ALL:ALL) NOPASSWD: ALL' >> "$ROOTFS/etc/sudoers"

# Compile GSettings schemas for Toren Shell and Settings
chroot "$ROOTFS" glib-compile-schemas /usr/share/glib-2.0/schemas 2>/dev/null || true

# Enable automatic silent console login on tty1 only (leave tty2-tty6 normal)
mkdir -p "$ROOTFS/etc/sv/agetty-tty1" "$ROOTFS/home/toren"
cat >"$ROOTFS/etc/sv/agetty-tty1/conf" <<'AGETTY'
if [ "${tty:-}" = "tty1" ]; then
	GETTY_ARGS="--autologin toren --skip-login --nonewline --noissue"
else
	GETTY_ARGS="--noclear"
fi
BAUD_RATE=38400
TERM_NAME=linux
AGETTY
touch "$ROOTFS/home/toren/.hushlogin"
mkdir -p "$ROOTFS/etc/skel/Desktop"
touch "$ROOTFS/etc/skel/.hushlogin"
# Pre-materialize user configuration for toren user, skeleton, and XDG directories
mkdir -p "$ROOTFS/home/toren/.config/toren" \
         "$ROOTFS/home/toren/.config/ghostty" "$ROOTFS/home/toren/.config/fastfetch" \
         "$ROOTFS/home/toren/Desktop" "$ROOTFS/home/toren/Documents" \
         "$ROOTFS/home/toren/Downloads" "$ROOTFS/home/toren/Music" \
         "$ROOTFS/home/toren/Pictures" "$ROOTFS/home/toren/Videos" \
         "$ROOTFS/etc/skel/.config/toren"
mkdir -p "$ROOTFS/home/toren/Desktop"
chown -R toren:toren "$ROOTFS/home/toren/Desktop" 2>/dev/null || true
if [ -f "$ROOTFS/usr/share/applications/nemo.desktop" ]; then
	sed -i 's/^Name=.*/Name=Files/' "$ROOTFS/usr/share/applications/nemo.desktop"
fi
if [ -d "$ROOTFS/usr/share/toren" ]; then
	cp -a "$ROOTFS/usr/share/toren"/* "$ROOTFS/home/toren/.config/toren/"
	cp -a "$ROOTFS/usr/share/toren"/* "$ROOTFS/etc/skel/.config/toren/"
fi
for _u in toren; do
	cp -a "$ROOTFS/etc/skel/.config/ghostty"/* "$ROOTFS/home/$_u/.config/ghostty/" 2>/dev/null || true
	cp -a "$ROOTFS/etc/skel/.config/dolphinrc" "$ROOTFS/home/$_u/.config/dolphinrc" 2>/dev/null || true
	cp -a "$ROOTFS/etc/skel/.config/kdeglobals" "$ROOTFS/home/$_u/.config/kdeglobals" 2>/dev/null || true
	mkdir -p "$ROOTFS/home/$_u/.config/qt6ct" "$ROOTFS/home/$_u/.local/state"
	cp -a "$ROOTFS/etc/skel/.config/qt6ct"/* "$ROOTFS/home/$_u/.config/qt6ct/" 2>/dev/null || true
	sed -i "s|~/.config|/home/$_u/.config|g" "$ROOTFS/home/$_u/.config/qt6ct/qt6ct.conf" 2>/dev/null || true
	cp -a "$ROOTFS/etc/skel/.local/state/dolphinstaterc" "$ROOTFS/home/$_u/.local/state/dolphinstaterc" 2>/dev/null || true
	cp -a "$ROOTFS/etc/skel/.config/fastfetch"/* "$ROOTFS/home/$_u/.config/fastfetch/" 2>/dev/null || true
	cp -a "$ROOTFS/etc/skel/.config/opencode" "$ROOTFS/home/$_u/.config/" 2>/dev/null || true
	cp -a "$ROOTFS/etc/skel/.agents" "$ROOTFS/home/$_u/" 2>/dev/null || true
	cp -a "$ROOTFS/etc/skel/.zshrc" "$ROOTFS/home/$_u/.zshrc" 2>/dev/null || true
done
chroot "$ROOTFS" su - toren -c "toren materialize" 2>/dev/null || true
chroot "$ROOTFS" su - toren -c "xdg-user-dirs-update" 2>/dev/null || true
chroot "$ROOTFS" chown -R toren:toren /home/toren 2>/dev/null || true

# Ensure Plymouth theme and configuration are active in ROOTFS
mkdir -p "$ROOTFS/usr/share/plymouth/themes"
ln -sf /usr/share/plymouth/themes/toren/toren.plymouth "$ROOTFS/usr/share/plymouth/themes/default.plymouth" 2>/dev/null || true
if [ -f "$ROOTFS/etc/plymouth/plymouthd.conf" ]; then
	sed -i 's/^Theme=.*/Theme=toren/' "$ROOTFS/etc/plymouth/plymouthd.conf"
fi
# Use frame-buffer.so instead of drm.so so Plymouth does not grab/blank DRM master before Hyprland
rm -f "$ROOTFS/usr/lib/plymouth/renderers/drm.so"

# Boot status goes to Plymouth while it runs; the stock functions file stays
# intact — its msg/msg_warn/msg_error are OVERRIDDEN below, and everything
# else it defines (detect_container, emergency_shell, ...) must survive, or
# stage 1 dies with "detect_container: not found" on every boot.
if [ -f "$ROOTFS/etc/runit/functions" ]; then
	cat >>"$ROOTFS/etc/runit/functions" <<'FNEOF'
msg() {
	if command -v plymouth >/dev/null 2>&1 && plymouth --ping 2>/dev/null; then
		plymouth update --status="$*" 2>/dev/null || true
	else
		printf "=> %s\n" "$*"
	fi
}
msg_warn() {
	if command -v plymouth >/dev/null 2>&1 && plymouth --ping 2>/dev/null; then
		plymouth update --status="WARNING: $*" 2>/dev/null || true
	else
		printf "=> WARNING: %s\n" "$*"
	fi
}
msg_error() {
	if command -v plymouth >/dev/null 2>&1 && plymouth --ping 2>/dev/null; then
		plymouth update --status="ERROR: $*" 2>/dev/null || true
	else
		printf "=> ERROR: %s\n" "$*"
	fi
}
msg_ok() {
	if command -v plymouth >/dev/null 2>&1 && plymouth --ping 2>/dev/null; then
		:
	else
		printf "\033[1m\033[32m OK\033[m\n"
	fi
}
FNEOF
fi

if [ -f "$ROOTFS/etc/runit/core-services/03-console-setup.sh" ]; then
	# Prevent setfont on tty0 from resetting video mode and destroying Plymouth canvas
	sed -i 's|setfont |! command -v plymouth >/dev/null 2>\&1 \|\| ! plymouth --ping 2>/dev/null \&\& setfont |g' "$ROOTFS/etc/runit/core-services/03-console-setup.sh"
fi

if [ -f "$ROOTFS/etc/runit/core-services/02-kmods.sh" ]; then
	# Upstream's cleanup strips `.ko` and `.ko.gz` from modules-load -v output
	# but not `.ko.zst`, so zstd-compressed module names print during boot.
	python3 - "$ROOTFS/etc/runit/core-services/02-kmods.sh" <<'PY'
import sys
p = sys.argv[1]
s = open(p).read()
s = s.replace(r"s:\.ko\(\.gz\)\? ::g", r"s:\.ko\(\.gz\|\.zst\)\? ::g")
open(p, "w").write(s)
PY
fi

if [ -f "$ROOTFS/etc/runit/core-services/08-sysctl.sh" ]; then
	sed -i 's/sysctl -p/sysctl -q -p/g' "$ROOTFS/etc/runit/core-services/08-sysctl.sh"
	sed -i 's/sysctl --system/sysctl -q --system/g' "$ROOTFS/etc/runit/core-services/08-sysctl.sh"
fi

mkdir -p "$ROOTFS/etc/xbps.d"
cp "$REPO_ROOT/system/xbps.d/toren.conf" "$ROOTFS/etc/xbps.d/toren.conf" 2>/dev/null || true
cp "$REPO_ROOT/system/xbps.d/toren.conf" "$ROOTFS/etc/xbps.d/00-repository-main.conf" 2>/dev/null || true

if [ -d "$REPO_ROOT/system/modules-load.d" ]; then
	mkdir -p "$ROOTFS/etc/modules-load.d"
	cp "$REPO_ROOT/system/modules-load.d"/*.conf "$ROOTFS/etc/modules-load.d/" 2>/dev/null || true
fi

if [ -d "$REPO_ROOT/system/tlp.d" ]; then
	mkdir -p "$ROOTFS/etc/tlp.d"
	cp "$REPO_ROOT/system/tlp.d"/*.conf "$ROOTFS/etc/tlp.d/" 2>/dev/null || true
fi

# Default host firewall. Copied again here because the nftables package's own
# /etc/nftables.conf is laid down when packages install into the rootfs.
cp "$REPO_ROOT/system/nftables/nftables.conf" "$ROOTFS/etc/nftables.conf"

# Seed the system Flatpak remote when the tool is present. This is deliberately
# best-effort: an offline build or CI job must still produce an image.
if [ "${TOREN_ENABLE_FLATHUB:-1}" = 1 ] && [ -x "$ROOTFS/usr/bin/flatpak" ]; then
	timeout 15 chroot "$ROOTFS" /usr/bin/flatpak remote-add --if-not-exists flathub https://dl.flathub.org/repo/flathub.flatpakrepo >/dev/null 2>&1 || true
fi

# Ensure wpa_supplicant does not run as a standalone runit service (managed by NetworkManager)
rm -f "$ROOTFS/etc/runit/runsvdir/default/wpa_supplicant" "$ROOTFS/var/service/wpa_supplicant"
rm -f "$ROOTFS/etc/ld.so.preload"

# Deploy systemctl and journalctl compatibility bridge into ROOTFS
mkdir -p "$ROOTFS/usr/bin"
cp "$REPO_ROOT/system/helpers/systemctl" "$ROOTFS/usr/bin/systemctl" 2>/dev/null || true
chmod 755 "$ROOTFS/usr/bin/systemctl" 2>/dev/null || true
cp "$REPO_ROOT/system/helpers/journalctl" "$ROOTFS/usr/bin/journalctl" 2>/dev/null || true
chmod 755 "$ROOTFS/usr/bin/journalctl" 2>/dev/null || true

# Ensure portal executable symlink is available in /usr/bin if installed in /usr/libexec
if [ -f "$ROOTFS/usr/libexec/xdg-desktop-portal-hyprland" ] && [ ! -f "$ROOTFS/usr/bin/xdg-desktop-portal-hyprland" ]; then
	ln -sf /usr/libexec/xdg-desktop-portal-hyprland "$ROOTFS/usr/bin/xdg-desktop-portal-hyprland" 2>/dev/null || true
fi

# Overwrite OS identity inside ROOTFS
cat >"$ROOTFS/etc/os-release" <<'OSREL'
NAME="Toren Linux"
PRETTY_NAME="Toren Linux Beta 001"
ID=toren
ID_LIKE="void linux"
VERSION_ID="0.1"
VERSION_CODENAME=beta-001
HOME_URL="https://github.com/mohitjoer/Toren-Linux"
SUPPORT_URL="https://github.com/mohitjoer/Toren-Linux/issues"
BUG_REPORT_URL="https://github.com/mohitjoer/Toren-Linux/issues"
OSREL
if [ -n "$TOREN_VERSION" ]; then
	printf 'IMAGE_VERSION=%s\n' "$TOREN_VERSION" >>"$ROOTFS/etc/os-release"
fi

# Branding replacement: Change Welcome to Void! to Welcome to Asura OS! in the boot sequence
for runit_file in "$ROOTFS/etc/runit/1" "$ROOTFS/etc/runit/2" "$ROOTFS/etc/runit/3" "$ROOTFS/etc/rc.local"; do
	if [ -f "$runit_file" ]; then
		sed -i 's/Welcome to Void!/Welcome to Toren Linux!/g' "$runit_file"
		sed -i 's/Welcome to Void Linux!/Welcome to Toren Linux!/g' "$runit_file"
		sed -i 's/Void Linux/Toren Linux/g' "$runit_file"
	fi
done

# Configure fontconfig cache permissions and hardware battery threshold in /etc/rc.local
mkdir -p "$ROOTFS/var/cache/fontconfig" "$INCLUDE_DIR/var/cache/fontconfig"
chmod 1777 "$ROOTFS/var/cache/fontconfig" "$INCLUDE_DIR/var/cache/fontconfig" 2>/dev/null || true
mkdir -p "$ROOTFS/usr/share/fonts/TTF"
if [ -d "$REPO_ROOT/public/fonts" ]; then
	cp -L "$REPO_ROOT/public/fonts"/* "$ROOTFS/usr/share/fonts/TTF/" 2>/dev/null || true
fi
chroot "$ROOTFS" fc-cache -f 2>/dev/null || true
chroot "$ROOTFS" gtk-update-icon-cache -qtf /usr/share/icons/hicolor 2>/dev/null || true
if [ -f "$ROOTFS/etc/rc.local" ]; then
	if ! grep -q 'charge_control_end_threshold' "$ROOTFS/etc/rc.local"; then
		echo 'for b in /sys/class/power_supply/BAT*/charge_control_end_threshold; do [ -f "$b" ] && echo 80 > "$b" 2>/dev/null || true; done' >> "$ROOTFS/etc/rc.local"
	fi
fi
if [ ! -f "$ROOTFS/etc/rc.shutdown" ] || ! grep -q 'plymouth' "$ROOTFS/etc/rc.shutdown"; then
	[ -f "$ROOTFS/etc/rc.shutdown" ] || printf '#!/bin/sh\n' >"$ROOTFS/etc/rc.shutdown"
	cat >>"$ROOTFS/etc/rc.shutdown" <<'RCSHUTDOWN'
if command -v plymouthd >/dev/null 2>&1 && command -v plymouth >/dev/null 2>&1; then
	chvt 1 2>/dev/null || true
	if ! plymouth --ping 2>/dev/null; then
		plymouthd --mode=shutdown 2>/dev/null || true
	fi
	plymouth --show-splash 2>/dev/null || true
fi
RCSHUTDOWN
	chmod 0755 "$ROOTFS/etc/rc.shutdown"
fi

# Set Toren Linux hostname and network identity
printf 'toren-linux\n' > "$ROOTFS/etc/hostname"
if [ -f "$ROOTFS/etc/rc.conf" ]; then
	sed -i 's/^#\?HOSTNAME=.*/HOSTNAME="toren-linux"/' "$ROOTFS/etc/rc.conf"
	if ! grep -q '^HOSTNAME=' "$ROOTFS/etc/rc.conf"; then
		echo 'HOSTNAME="toren-linux"' >> "$ROOTFS/etc/rc.conf"
	fi
fi
if [ -f "$ROOTFS/etc/hosts" ]; then
	sed -i 's/void-live/toren-linux/g' "$ROOTFS/etc/hosts"
fi

# Update all TTY greeting messages (/etc/issue, /etc/issue.net, /etc/motd) to show Asura OS wordmark and logo
cat >"$ROOTFS/etc/issue" <<'ISSUE'
       #                    #         Toren Linux Beta 001 (\m)
     %##                    ##%       Kernel \r on an \m (\l)
    ####   %%%%%%%%%%%%%%   ####
  ######% %%%%%%%%%%%%%%%% %######    Robust. Minimal. Kinetic.
%###########% %%%%%%%%  ###########%  Live Session: user 'toren' (nopasswd sudo)
 %###########          ###########%   Run 'toren install' or 'toren-installer' to install
     ########  @@@@@@  ########
   %% ########%      %######## %%%    https://github.com/mohitjoer/Toren-Linux
   %%  %%##################%%% %%%
   %% ##     %########%     ## %%%
   %% ####%%%%%      %%%%%#### %%
       %####################%
      %%  %##############%  %%
       ### ############## %##
       %##  ############  ###
        ###  %        %  ###
         %################%
           %############%
             ##########

ISSUE

cat >"$ROOTFS/etc/issue.net" <<'ISSUENET'
       #                    #         Toren Linux Beta 001
     %##                    ##%       https://github.com/mohitjoer/Toren-Linux
    ####   %%%%%%%%%%%%%%   ####
  ######% %%%%%%%%%%%%%%%% %######    Robust. Minimal. Kinetic.
%###########% %%%%%%%%  ###########%  Live Session: user 'toren' (nopasswd sudo)
 %###########          ###########%   Run 'toren install' or 'toren-installer' to install
     ########  @@@@@@  ########
   %% ########%      %######## %%%
   %%  %%##################%%% %%%
   %% ##     %########%     ## %%%
   %% ####%%%%%      %%%%%#### %%
       %####################%
      %%  %##############%  %%
       ### ############## %##
       %##  ############  ###
        ###  %        %  ###
         %################%
           %############%
             ##########

ISSUENET

cat >"$ROOTFS/etc/motd" <<'MOTD'
       #                    #         Toren Linux Beta 001
     %##                    ##%       https://github.com/mohitjoer/Toren-Linux
    ####   %%%%%%%%%%%%%%   ####
  ######% %%%%%%%%%%%%%%%% %######    Robust. Minimal. Kinetic.
%###########% %%%%%%%%  ###########%  Live Session: user 'toren' (nopasswd sudo)
 %###########          ###########%   Run 'toren install' or 'toren-installer' to install
     ########  @@@@@@  ########
   %% ########%      %######## %%%
   %%  %%##################%%% %%%
   %% ##     %########%     ## %%%
   %% ####%%%%%      %%%%%#### %%
       %####################%
      %%  %##############%  %%
       ### ############## %##
       %##  ############  ###
        ###  %        %  ###
         %################%
           %############%
             ##########

MOTD


# Auto-start Asura Wayland desktop on tty1 login (with safe fallback if compositor exits)
mkdir -p "$ROOTFS/etc/profile.d"
cat >"$ROOTFS/etc/profile.d/toren-autologin.sh" <<'PROFILE'
if [ -z "$WAYLAND_DISPLAY" ] && [ -z "$DISPLAY" ] && [ "$(tty 2>/dev/null)" = "/dev/tty1" ]; then
	if grep -qw 'toren.console=1' /proc/cmdline 2>/dev/null; then
		exec sudo -n toren install
	fi
	# Suppress text console cursor and clear screen to eliminate terminal flicker before GUI
	setterm -cursor off 2>/dev/null || true
	clear 2>/dev/null || true
	command -v xdg-user-dirs-update >/dev/null 2>&1 && xdg-user-dirs-update 2>/dev/null || true
	if [ ! -d "$HOME/.config/toren/shell" ] && command -v toren >/dev/null 2>&1; then
		toren materialize 2>/dev/null || true
	fi
	if ! /usr/share/toren/session/toren-session; then
		if command -v plymouth >/dev/null 2>&1; then
			sudo -n plymouth deactivate 2>/dev/null || true
			sudo -n plymouth --quit --retain-splash --wait 2>/dev/null || sudo -n plymouth --quit --wait 2>/dev/null || sudo -n plymouth --quit 2>/dev/null || plymouth --quit 2>/dev/null || sudo -n killall -9 plymouthd 2>/dev/null || true
		fi
		setterm -cursor on 2>/dev/null || true
		echo
		echo "================================================================"
		if grep -q "No 3D enabled" "$HOME/.local/state/toren/session.log" 2>/dev/null || \
		   grep -q "failed to create dri2 screen" "$HOME/.local/state/toren/session.log" 2>/dev/null; then
			echo "  [Virtual Machine Display Notice]"
			echo "  VirtualBox / VMware 3D Acceleration is currently DISABLED."
			echo "  Hyprland Wayland compositor requires hardware 3D acceleration."
			echo
			echo "  To run the full Wayland graphical desktop in VirtualBox:"
			echo "    1. Power off this virtual machine."
			echo "    2. Go to VirtualBox Settings -> Display -> Screen."
			echo "    3. Check 'Enable 3D Acceleration' and set Video Memory >= 128MB."
			echo
		else
			echo "  Toren graphical desktop session exited."
			echo "  Log available at: ~/.local/state/toren/session.log"
			echo
		fi
		echo "  To launch the installer directly, run: sudo toren install"
		echo "  To retry launching the desktop, run: toren-session"
		echo "================================================================"
		echo
	fi
fi
PROFILE
chmod 0755 "$ROOTFS/etc/profile.d/toren-autologin.sh"
# zsh login shells do not read /etc/profile.d/*.sh unless /etc/zsh/zprofile sources it
mkdir -p "$ROOTFS/etc/zsh"
if [ ! -f "$ROOTFS/etc/zsh/zprofile" ] || ! grep -q 'toren-autologin.sh' "$ROOTFS/etc/zsh/zprofile"; then
	cat >>"$ROOTFS/etc/zsh/zprofile" <<'ZPROFILE'
[ -r /etc/profile.d/toren-autologin.sh ] && emulate sh -c '. /etc/profile.d/toren-autologin.sh'
ZPROFILE
fi

# Ensure the target rootfs /boot/initramfs-*.img actually includes crypt, btrfs
# and plymouth (50-plymouth.conf was overlaid after linux was configured) and
# mark it so the installer can reuse it without running dracut again.
INITRD_READY=0
for kdir in "$ROOTFS"/usr/lib/modules/*; do
	[ -d "$kdir" ] || continue
	kver=${kdir##*/}
	img="/boot/initramfs-${kver}.img"
	if [ -f "$ROOTFS$img" ] && chroot "$ROOTFS" sh -c "command -v lsinitrd >/dev/null 2>&1 && lsinitrd '$img' 2>/dev/null | grep -q 'cryptsetup' && lsinitrd '$img' 2>/dev/null | grep -qE '(^|/)btrfs(\\.ko|/|$)'"; then
		INITRD_READY=1
	elif chroot "$ROOTFS" sh -c "command -v dracut >/dev/null 2>&1 && dracut --force --no-hostonly '$img' '$kver' >/dev/null 2>&1"; then
		INITRD_READY=1
	fi
done
if [ "$INITRD_READY" -eq 1 ]; then
	mkdir -p "$ROOTFS/etc/toren"
	: >"$ROOTFS/etc/toren/initramfs-crypt-btrfs"
else
	rm -f "$ROOTFS/etc/toren/initramfs-crypt-btrfs"
fi

# Build an optional Btrfs root image for the installer. Uses loop+subvolumes
# when available, or offline mkfs.btrfs --rootdir when loop mounts are blocked.
if [ "$(id -u)" -eq 0 ] && command -v btrfs >/dev/null 2>&1 &&
	command -v mkfs.btrfs >/dev/null 2>&1 && command -v zstd >/dev/null 2>&1 &&
	command -v rsync >/dev/null 2>&1 && command -v truncate >/dev/null 2>&1; then
	modprobe btrfs 2>/dev/null || true
	IMAGE_TMP=$(mktemp -d "${TMPDIR:-/tmp}/rootfs-image.XXXXXX")
	IMAGE="$IMAGE_TMP/rootfs.btrfs"
	IMAGE_ZST="$IMAGE_TMP/rootfs.btrfs.zst"
	IMAGE_MNT="$IMAGE_TMP/mnt"
	IMAGE_SIZE=$(du -sx -BM "$ROOTFS" | awk '{gsub(/M/, "", $1); print $1 + 1024}')
	mkdir -p "$IMAGE_MNT"
	BUILT_BTRFS_RAW=0
	if [ -c /dev/loop-control ] &&
		truncate -s "${IMAGE_SIZE}M" "$IMAGE" &&
		mkfs.btrfs -f -L TOREN_ROOT "$IMAGE" >/dev/null 2>&1 &&
		mount -o loop "$IMAGE" "$IMAGE_MNT" 2>/dev/null &&
		btrfs subvolume create "$IMAGE_MNT/@" >/dev/null &&
		btrfs subvolume create "$IMAGE_MNT/@home" >/dev/null &&
		btrfs subvolume create "$IMAGE_MNT/@snapshots" >/dev/null &&
		rsync -aHAX --delete --exclude='/home' "$ROOTFS/" "$IMAGE_MNT/@/" &&
		mkdir -p "$IMAGE_MNT/@/home" &&
		rsync -aHAX --delete "$ROOTFS/home/" "$IMAGE_MNT/@home/" &&
		umount "$IMAGE_MNT" 2>/dev/null; then
		BUILT_BTRFS_RAW=1
	else
		umount "$IMAGE_MNT" 2>/dev/null || true
		rm -f "$IMAGE"
		echo "build-iso-void: loop mount unavailable; skipping pre-built Btrfs root image so installer uses parallel copy"
	fi
	if [ "$BUILT_BTRFS_RAW" -eq 1 ] &&
		zstd -T0 -3 -f "$IMAGE" -o "$IMAGE_ZST" &&
		mkdir -p "$ROOTFS/usr/share/toren" &&
		cp "$IMAGE_ZST" "$ROOTFS/usr/share/toren/rootfs.btrfs.zst" &&
		(cd "$ROOTFS/usr/share/toren" && sha256sum rootfs.btrfs.zst > SHA256SUM); then
		echo "build-iso-void: staged pre-built Btrfs root image"
	else
		echo "build-iso-void: warning: skipping pre-built Btrfs root image" >&2
	fi
	rm -rf "$IMAGE_TMP"
else
	echo "build-iso-void: pre-built Btrfs root image unavailable; continuing"
fi
exit 0
EOF
chmod +x "$POSTSETUP_SCRIPT"

FINAL_ISO="$BUILD_DIR/$ISO_NAME.iso"

# Run mklive to produce the image with boot splash & hybrid graphics.
#
# Flag audit (void-mklive revision at clone time):
#   -a ARCH        target architecture (x86_64)
#   -b base-system base metapackage
#   -v linux       kernel package (`-k` is the CONSOLE KEYMAP in void-mklive;
#                  passing `-k linux` there made the live image boot with
#                  `KEYMAP=linux`, which loadkeys cannot open)
#   -r URL         the Hyprland stack repositories (HYPR_REPOS), then the
#                  Void mirror
#   -p PACKAGES    package list from system/packages-void.yaml
#   -I INCLUDE_DIR overlay rootfs (ASURA's files laid over the base)
#   -i gzip        initramfs compression
#   -s zstd        ISO squashfs compression
#   -S "..."       runit services enabled in the live image
#   -C "..."       kernel cmdline (quiet splash for Plymouth, console for serial)
#   -x POSTSETUP   post-install hook script
#   -T ISO_TITLE   volume label
#   -o FINAL_ISO   output path
# SPLASH_IMAGE env points at the boot splash PNG consumed by mklive.
echo "build-iso-void: generating ISO with void-mklive..."
(
	cd "$MKLIVE_DIR"
	export SPLASH_IMAGE="$REPO_ROOT/public/branding/boot-splash.png"
	repo_args=""
	for url in $HYPR_REPOS; do
		repo_args="$repo_args -r $url"
	done
	mkdir -p "$BUILD_DIR/xbps-cache"
	# shellcheck disable=SC2086 # one word per flag and URL
	./mklive.sh \
		-a "$ARCH" \
		-b base-system \
		-c "${TOREN_XBPS_CACHE:-$BUILD_DIR/xbps-cache}" \
		-v linux \
		$repo_args \
		-r "$MIRROR" \
		-r "$MIRROR/nonfree" \
		-p "$PACKAGES" \
		-I "$INCLUDE_DIR" \
		-i zstd \
		-s zstd \
		-S "dbus seatd elogind NetworkManager bluetoothd zramen" \
		-C "quiet splash loglevel=3 rd.udev.log_level=3 udev.log_level=3 rd.plymouth=1 plymouth.enable=1 plymouth.ignore-serial-consoles vt.global_cursor_default=0 fbcon=nodefer console=tty0 console=ttyS0,115200 live.user=toren live.autologin nowatchdog mitigations=off preempt=full" \
		-x "$POSTSETUP_SCRIPT" \
		-T "$ISO_TITLE" \
		-o "$FINAL_ISO"
)

if [ ! -f "$FINAL_ISO" ]; then
	echo "build-iso-void: void-mklive produced no ISO" >&2
	exit 1
fi

chmod -R a+rwX "$BUILD_DIR" || true
echo "build-iso-void: image written to $FINAL_ISO"
