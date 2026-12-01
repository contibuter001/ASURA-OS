#!/bin/sh
echo "Apply Finder-style Dolphin defaults and Qt6/KDE palette wiring"

cfg="${XDG_CONFIG_HOME:-$HOME/.config}"
mkdir -p "$cfg/qt6ct/colors"

# Apply clean Dolphin defaults if missing or still unconfigured by Toren
if [ ! -f "$cfg/dolphinrc" ] || ! grep -q '^ShowStatusBar=false' "$cfg/dolphinrc" 2>/dev/null; then
	cat >"$cfg/dolphinrc" <<'EOF'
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
fi

if [ ! -f "$cfg/qt6ct/qt6ct.conf" ]; then
	cat >"$cfg/qt6ct/qt6ct.conf" <<EOF
[Appearance]
color_scheme_path=$cfg/qt6ct/colors/toren.conf
custom_palette=true
icon_theme=Papirus-Dark
standard_dialogs=xdgdesktopportal
style=Fusion

[Fonts]
fixed="JetBrainsMono Nerd Font,11,-1,5,400,0,0,0,0,0,0,0,0,0,0,1"
general="Inter,11,-1,5,400,0,0,0,0,0,0,0,0,0,0,1"
EOF
fi

state="${XDG_STATE_HOME:-$HOME/.local/state}"
mkdir -p "$state"
cat >"$state/dolphinstaterc" <<'EOF'
[FoldersPanel]
Visible=false

[InformationPanel]
Visible=false

[PlacesPanel]
Visible=true

[TerminalPanel]
Visible=false
EOF

if [ ! -f "$cfg/kdeglobals" ]; then
	cat >"$cfg/kdeglobals" <<'EOF'
[General]
ColorScheme=Toren

[Icons]
Theme=Papirus-Dark
EOF
fi
command -v toren >/dev/null 2>&1 && toren theme render >/dev/null 2>&1 || true
exit 0
