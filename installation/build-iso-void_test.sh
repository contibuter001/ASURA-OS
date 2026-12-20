#!/bin/sh
set -eu

REPO_ROOT=$(CDPATH= cd -- "$(dirname -- "$0")/.." && pwd)
SCRIPT="$REPO_ROOT/installation/build-iso-void.sh"
MANIFEST="$REPO_ROOT/system/packages-void.yaml"

if [ ! -x "$SCRIPT" ]; then
	echo "build-iso-void_test: build-iso-void.sh is not executable" >&2
	exit 1
fi

if ! sh -n "$SCRIPT"; then
	echo "build-iso-void_test: shell syntax check failed on build-iso-void.sh" >&2
	exit 1
fi

if ! sh -n "$REPO_ROOT/session/runit/toren-user-services"; then
	echo "build-iso-void_test: shell syntax check failed on toren-user-services" >&2
	exit 1
fi

for run_script in "$REPO_ROOT/system/runit/user-services"/*/run "$REPO_ROOT/system/runit/services"/*/run "$REPO_ROOT/installation/toren-installer.sh"; do
	if ! sh -n "$run_script"; then
		echo "build-iso-void_test: shell syntax check failed on $run_script" >&2
		exit 1
	fi
done

if [ ! -f "$MANIFEST" ]; then
	echo "build-iso-void_test: system/packages-void.yaml missing" >&2
	exit 1
fi

grep -Fq 'system/packages-void.yaml' "$SCRIPT"
grep -Fq 'void-linux' "$SCRIPT"
grep -Fq 'toren-linux-x86_64' "$SCRIPT"
grep -Fq -- '-v linux' "$SCRIPT"
grep -Fq 'LIBSEAT_BACKEND=seatd' "$SCRIPT"
grep -Fq 'void-mklive' "$SCRIPT"
grep -Fq 'toren-user-services' "$SCRIPT"
grep -Fq 'toren-sysd' "$SCRIPT"
grep -Fq 'toren-userd' "$SCRIPT"
grep -Fq 'etc/sv/toren-sysd' "$SCRIPT"
! grep -Fq 'NVreg_DynamicPowerManagement=0x02' "$SCRIPT"
grep -Fq '99-toren-power.rules' "$SCRIPT"
grep -Fq '99-toren-performance.conf' "$SCRIPT"
grep -Fq '99-toren-coredump.conf' "$SCRIPT"
grep -Fq 'toren-crash-capture' "$SCRIPT"
test -s "$REPO_ROOT/system/sysctl.d/99-toren-coredump.conf"
test -s "$REPO_ROOT/session/scripts/toren-crash-capture"
grep -Fq 'turnstile.conf' "$SCRIPT"
grep -Fq 'pam_elogind.so' "$SCRIPT"
grep -Fq '90-toren-powerkey.conf' "$SCRIPT"
grep -Fq 'system/xbps.d/toren.conf' "$SCRIPT"
grep -Fq 'boot-splash.png' "$SCRIPT"
grep -Fq 'Welcome to Toren Linux!' "$SCRIPT"
grep -Fq 'nowatchdog mitigations=off preempt=full' "$SCRIPT"
grep -Fq 'os-ctl' "$SCRIPT"
grep -Fq 'etc/issue' "$SCRIPT"
grep -Fq 'etc/motd' "$SCRIPT"
grep -Fq 'DejaVuSans.ttf' "$SCRIPT"
grep -Fq 'plymouth --quit' "$SCRIPT"
grep -Fq 'add_dracutmodules+=" crypt btrfs plymouth "' "$SCRIPT"
grep -Fq 'compress="zstd -3 -T0"' "$SCRIPT"
grep -Fq -- '-i zstd' "$SCRIPT"
grep -Fq 'rootfs.btrfs.zst' "$SCRIPT"
grep -Fq 'btrfs subvolume create "$IMAGE_MNT/@"' "$SCRIPT"
grep -Fq 'btrfs subvolume create "$IMAGE_MNT/@home"' "$SCRIPT"
grep -Fq 'btrfs subvolume create "$IMAGE_MNT/@snapshots"' "$SCRIPT"
grep -Fq 'SHA256SUM' "$SCRIPT"
grep -Fq 'toren.console=1' "$SCRIPT"
grep -Fq 'Console Quick-Install' "$SCRIPT"
grep -Fq "exec sudo -n toren install" "$REPO_ROOT/session/toren-session"
grep -Fq 'toren-store' "$SCRIPT"
grep -Fq 'toren-prowl' "$SCRIPT"
grep -Fq 'packaging/xbps/build-prowl.sh' "$SCRIPT"
test -s "$REPO_ROOT/shell/agent/skills/toren/prowl.md"
test -s "$REPO_ROOT/shell/agent/skills/toren-prowl/SKILL.md"
test -s "$REPO_ROOT/packaging/xbps/toren-prowl/template"
grep -Fq 'build_style=cargo' "$REPO_ROOT/packaging/xbps/toren-prowl/template"
grep -Fq 'make_install_args="--path .' "$REPO_ROOT/packaging/xbps/toren-prowl/template"
! grep -Fq 'cmd/toren-prowl' "$REPO_ROOT/packaging/xbps/toren-prowl/template"
! grep -Fq 'go_import_path' "$REPO_ROOT/packaging/xbps/toren-prowl/template"
! grep -Fq 'go_package' "$REPO_ROOT/packaging/xbps/toren-prowl/template"
if ! sh -n "$REPO_ROOT/packaging/xbps/build-prowl.sh"; then
	echo "build-iso-void_test: shell syntax check failed on packaging/xbps/build-prowl.sh" >&2
	exit 1
fi
grep -Fq 'toren-store.desktop' "$SCRIPT"
grep -Fq 'toren-store' "$REPO_ROOT/shell/Services/Dock.qml"
test -s "$REPO_ROOT/session/applications/toren-store.desktop"

# Verify boot splash asset exists
if [ ! -f "$REPO_ROOT/public/branding/boot-splash.png" ]; then
	echo "build-iso-void_test: public/branding/boot-splash.png missing" >&2
	exit 1
fi

# Verify Plymouth splash theme assets exist and are valid non-empty files
for asset in logo.png window.png progress_box.png progress_bar.png toren.plymouth toren.script; do
	if [ ! -s "$REPO_ROOT/system/plymouth/toren/$asset" ]; then
		echo "build-iso-void_test: system/plymouth/toren/$asset missing or empty" >&2
		exit 1
	fi
done

# Verify udev power rules exist
if [ ! -s "$REPO_ROOT/system/udev/99-toren-power.rules" ]; then
	echo "build-iso-void_test: system/udev/99-toren-power.rules missing or empty" >&2
	exit 1
fi

# Verify packages in packages-void.yaml
grep -Fq 'base-system' "$MANIFEST"
grep -Fq 'linux' "$MANIFEST"
grep -Fq 'flatpak' "$MANIFEST"
grep -Fq 'hyprland' "$MANIFEST"
grep -Fq 'qt6-declarative' "$MANIFEST"
grep -Fq 'ghostty' "$MANIFEST"
grep -Fq 'pipewire' "$MANIFEST"
grep -Fq 'wireplumber' "$MANIFEST"
grep -Fq 'libspa-bluetooth' "$MANIFEST"
grep -Fq 'seatd' "$MANIFEST"
grep -Fq 'turnstile' "$MANIFEST"
grep -Eq '^[[:space:]]+- tlp$' "$MANIFEST"
for f in "$SCRIPT" "$REPO_ROOT/installation/toren-installer.sh"; do
	grep -E '^for svc in ' "$f" | grep -Fqw tlp || { echo "build-iso-void_test: tlp not enabled in $f" >&2; exit 1; }
done
# toren-sysd owns governor, EPP and platform profile: tlp must leave all three alone in every profile
for param in CPU_SCALING_GOVERNOR CPU_ENERGY_PERF_POLICY PLATFORM_PROFILE; do
	for prof in AC BAT SAV; do
		grep -Fqx "${param}_ON_${prof}=\"\"" "$REPO_ROOT/system/tlp.d/01-toren-cpu.conf" || { echo "build-iso-void_test: tlp.d does not disable ${param}_ON_${prof}" >&2; exit 1; }
	done
done
grep -Fq 'btrfs-progs' "$MANIFEST"
grep -Fq 'cryptsetup' "$MANIFEST"
! grep -Fq 'gamemode' "$MANIFEST"
grep -Fq 'zramen' "$MANIFEST"
! grep -Fq 'scx' "$MANIFEST"
! grep -Fq 'scx-loader' "$MANIFEST"
grep -Fq 'mimalloc' "$MANIFEST"
grep -Fq 'podman' "$MANIFEST"
grep -Fq 'docker' "$MANIFEST"
# Daily-driver basics: clock sync, firewall, removable media, firmware, printing
for pkg in chrony nftables udisks2 fwupd cups cups-filters; do
	grep -Eq "^[[:space:]]+- ${pkg}\$" "$MANIFEST" || { echo "build-iso-void_test: $pkg missing from packages-void.yaml" >&2; exit 1; }
done
for f in "$SCRIPT" "$REPO_ROOT/installation/toren-installer.sh"; do
	for svc in chronyd nftables cupsd; do
		grep -E '^for svc in ' "$f" | grep -Fqw "$svc" || { echo "build-iso-void_test: $svc not enabled in $f" >&2; exit 1; }
	done
done
test -s "$REPO_ROOT/system/nftables/nftables.conf"
grep -Fq 'policy drop' "$REPO_ROOT/system/nftables/nftables.conf"
! grep -Fq 'flush ruleset' "$REPO_ROOT/system/nftables/nftables.conf"
grep -Fq 'system/nftables/nftables.conf' "$SCRIPT"
test -x "$REPO_ROOT/system/helpers/systemctl"
test -x "$REPO_ROOT/system/helpers/journalctl"
test -x "$REPO_ROOT/system/helpers/toren-gpu"
grep -Fq 'systemctl' "$SCRIPT"

# LAYER 2: Verify Compiler, Kernel & Direct Hardware sysfs/udev
grep -Fq 'CONFIG_SCHED_BORE=y' "$REPO_ROOT/system/kernel/x86_64-dotconfig-toren"
grep -Fq 'CONFIG_HZ=1000' "$REPO_ROOT/system/kernel/x86_64-dotconfig-toren"
grep -Fq 'CONFIG_PREEMPT=y' "$REPO_ROOT/system/kernel/x86_64-dotconfig-toren"
grep -Fq 'CONFIG_SCHED_CLASS_EXT=y' "$REPO_ROOT/system/kernel/x86_64-dotconfig-toren"
grep -Fq 'cachyos-bore' "$REPO_ROOT/system/kernel/fleet.yaml"
grep -Fq 'march=x86-64-v3' "$REPO_ROOT/packaging/xbps/conf/xbps-v3.conf"
grep -Fq 'flto=auto' "$REPO_ROOT/packaging/xbps/conf/xbps-v3.conf"
grep -Fq -- '--emit-relocs' "$REPO_ROOT/packaging/xbps/conf/xbps-v3.conf"
grep -Fq 'profile-use' "$REPO_ROOT/packaging/xbps/conf/xbps-v3.conf"
test -s "$REPO_ROOT/system/udev/80-nvidia-pm.rules"
grep -Fq 'NVreg_DynamicPowerManagement=0x02' "$REPO_ROOT/system/modprobe.d/nvidia-optimus.conf"
grep -Fq 'charge_control_end_threshold' "$REPO_ROOT/system/udev/99-battery-threshold.rules"
grep -Fq 'pwm' "$REPO_ROOT/system/udev/70-pwm-fan.rules"

# LAYER 3: Verify Process, Memory & Storage Tuning
grep -Fq 'scx_lavd' "$REPO_ROOT/system/runit/services/scx-lavd/run"
grep -Fq 'scx-lavd' "$SCRIPT"
grep -Fq 'ananicy-cpp' "$REPO_ROOT/system/runit/services/ananicy-cpp/run"
grep -Fq 'ananicy-cpp' "$SCRIPT"
grep -Fq 'compiler' "$REPO_ROOT/system/ananicy/00-toren-rules.rules"
grep -Fq 'scanner' "$REPO_ROOT/system/ananicy/00-toren-rules.rules"
test -x "$REPO_ROOT/system/helpers/with-mimalloc"
! grep -Fq 'echo "/usr/lib/libmimalloc.so.3" > "$INCLUDE_DIR/etc/ld.so.preload"' "$SCRIPT"
! grep -Fq 'echo "/usr/lib/libmimalloc.so.3" > "$TARGET_DIR/etc/ld.so.preload"' "$REPO_ROOT/installation/toren-installer.sh"
grep -Fq 'ZRAM_COMP_ALGORITHM=zstd' "$SCRIPT"
grep -Fq 'ZRAM_COMP_ALGORITHM=zstd' "$REPO_ROOT/installation/toren-installer.sh"
grep -Fq 'compress=zstd:1' "$REPO_ROOT/installation/toren-installer.sh"
grep -Fq 'kyber' "$REPO_ROOT/system/udev/60-io-schedulers.rules"
grep -Fq 'bfq' "$REPO_ROOT/system/udev/60-io-schedulers.rules"

# STAGE 1: Security Verifications
test -s "$REPO_ROOT/installation/binary-checksums.txt"
grep -Fq 'verify_checksum' "$SCRIPT"
grep -Fq 'toren-hw' "$REPO_ROOT/system/udev/70-pwm-fan.rules"
if grep -Fq '0666' "$REPO_ROOT/system/udev/70-pwm-fan.rules"; then
	echo "build-iso-void_test: 0666 found in 70-pwm-fan.rules" >&2
	exit 1
fi
grep -Fq 'toren-hw' "$SCRIPT"
grep -Fq 'toren-hw' "$REPO_ROOT/installation/toren-installer.sh"
grep -Fq 'chpasswd' "$REPO_ROOT/installation/toren-installer.sh"
grep -Fq '%wheel ALL=(ALL:ALL) ALL' "$REPO_ROOT/installation/toren-installer.sh"

# STAGE 2: Installer Reliability Verifications
grep -Fq 'subvol=@' "$REPO_ROOT/installation/toren-installer.sh"
grep -Fq 'subvol=@home' "$REPO_ROOT/installation/toren-installer.sh"
grep -Fq 'POST-INSTALLATION VERIFICATION' "$REPO_ROOT/installation/toren-installer.sh"
grep -Fq -- '--dry-run' "$REPO_ROOT/installation/toren-installer.sh"
grep -Fq 'parted' "$MANIFEST"
grep -Fq 'dosfstools' "$MANIFEST"
grep -Fq 'e2fsprogs' "$MANIFEST"
grep -Fq 'rsync' "$MANIFEST"
grep -Fq 'grub' "$MANIFEST"
grep -Fq 'grub-x86_64-efi' "$MANIFEST"
printf "\n\n\n\n" | sh "$REPO_ROOT/installation/toren-installer.sh" --dry-run /dev/sda >/dev/null

# STAGE 3: Packaging Integrity & Developer OS Verifications
grep -Fq 'toren-linux.github.io/void-packages/current' "$SCRIPT"
grep -Fq '$repo_args' "$SCRIPT"
grep -Fxq 'repository=https://toren-linux.github.io/void-packages/current' "$REPO_ROOT/system/xbps.d/toren.conf"
test -e "$REPO_ROOT/system/xbps.d/00-repository-main.conf"
if grep -Fq 'vm.max_map_count' "$REPO_ROOT/system/sysctl.d/99-toren-performance.conf"; then
	echo "build-iso-void_test: gaming vm.max_map_count found in 99-toren-performance.conf" >&2
	exit 1
fi
if grep -Fq 'steam' "$REPO_ROOT/system/ananicy/00-toren-rules.rules"; then
	echo "build-iso-void_test: gaming steam rule found in 00-toren-rules.rules" >&2
	exit 1
fi

# STAGE 4: Config Bug Fixes Verifications
grep -Fq 'NVreg_DynamicPowerManagement=0x02' "$REPO_ROOT/system/modprobe.d/nvidia.conf"
grep -Fq 'tcp_bbr' "$REPO_ROOT/system/modules-load.d/bbr.conf"
grep -Fq 'system/modules-load.d' "$SCRIPT"
grep -Fq 'ctrl+shift+c=copy_to_clipboard' "$REPO_ROOT/apps/ghostty/config"
grep -Fq 'gtk-titlebar = true' "$REPO_ROOT/apps/ghostty/config"
grep -Fq 'ATTR{type}=="Mains"' "$REPO_ROOT/system/udev/99-toren-power.rules"
test -x "$REPO_ROOT/system/runit/services/toren-sysd/log/run"
grep -Fq 'svlogd' "$REPO_ROOT/system/runit/services/toren-sysd/log/run"
grep -Eq '^[[:space:]]+- greetd$' "$MANIFEST"
grep -Eq '^[[:space:]]+- weston$' "$MANIFEST"
grep -Fq 'install -m 0755 "$REPO_ROOT/session/$s" "$INCLUDE_DIR/usr/share/toren/session/$s"' "$SCRIPT"
if grep -Fq 'sddm' "$MANIFEST"; then
	echo "build-iso-void_test: sddm found in manifest" >&2
	exit 1
fi
# The login surface and its greetd configuration are staged for the installer.
grep -Fq 'session/greeter' "$SCRIPT"
grep -Fq 'session/greetd' "$SCRIPT"
grep -Fq 'zoxide' "$MANIFEST"
grep -Fq 'fzf' "$MANIFEST"
# Neovim is the primary editor ($EDITOR / $VISUAL).
grep -Eq '^[[:space:]]+- neovim$' "$MANIFEST"
grep -Fq 'nvim' "$REPO_ROOT/apps/zsh/toren.zsh"
grep -Fq 'zsh-autosuggestions' "$MANIFEST"
grep -Fq 'zsh-syntax-highlighting' "$MANIFEST"
grep -Fq 'eza' "$MANIFEST"
grep -Fq 'atuin' "$MANIFEST"
grep -Fq 'mise' "$MANIFEST"
grep -Fq 'gcc' "$MANIFEST"
grep -Fq 'make' "$MANIFEST"
grep -Fq 'cmake' "$MANIFEST"
grep -Fq 'nvim' "$REPO_ROOT/session/hyprland/env.conf"

# STAGE 5: Performance & Light Cleanup Verifications
grep -Fq 'xdg-desktop-portal-lxqt' "$MANIFEST"
grep -Fq 'xdg-desktop-portal-hyprland' "$MANIFEST"
grep -Fq 'xdg-desktop-portal-gtk' "$MANIFEST"
grep -Fq 'elogind' "$MANIFEST"
grep -Fq 'seatd' "$MANIFEST"
grep -Fq 'turnstile' "$MANIFEST"
if grep -Fq 'swayidle' "$MANIFEST" || grep -Fq 'swaylock' "$MANIFEST"; then
	echo "build-iso-void_test: swayidle/swaylock found in manifest" >&2
	exit 1
fi
grep -Fq 'hypridle' "$MANIFEST"
grep -Fq 'hyprlock' "$MANIFEST"
if grep -Fq '"name": "git"' "$REPO_ROOT/system/ananicy/00-toren-rules.rules" || \
   grep -Fq '"name": "fzf"' "$REPO_ROOT/system/ananicy/00-toren-rules.rules" || \
   grep -Fq '"name": "rg"' "$REPO_ROOT/system/ananicy/00-toren-rules.rules"; then
	echo "build-iso-void_test: interactive tools still in ananicy scanner class" >&2
	exit 1
fi
grep -Fq '"nice": 10' "$REPO_ROOT/system/ananicy/00-toren-types.types"
grep -Fq 'compinit -C' "$REPO_ROOT/apps/zsh/toren.zsh"
grep -Fq '_toren_cache_eval' "$REPO_ROOT/apps/zsh/toren.zsh"

# STAGE 6: Kernel and CI Verifications
grep -Fq 'grub-reboot' "$REPO_ROOT/system/runit/services/toren-boot-guard/run"
grep -Fq '/.snapshots' "$REPO_ROOT/system/runit/services/toren-boot-guard/run"
grep -Fq 'qemu64' "$REPO_ROOT/installation/ci/qemu-boot-test.sh"
grep -Fq 'installation/ci/qemu-boot-test.sh' "$REPO_ROOT/.github/actions/build-iso/action.yml"
grep -Fq './.github/actions/build-iso' "$REPO_ROOT/.github/workflows/ci.yml"

# The Hyprland stack is installed as packages from the stack repository: the
# manifest lists it, and the ISO neither unpacks prebuilt packages by hand nor
# takes them from a third-party repository.
for pkg in hyprland xdg-desktop-portal-hyprland hypridle hyprlock; do
	grep -Eq "^[[:space:]]*-[[:space:]]*$pkg([[:space:]]|\$)" "$MANIFEST" || {
		echo "build-iso-void_test: $pkg is not in system/packages-void.yaml" >&2
		exit 1
	}
done
if grep -Eq 'HYPR_PKGS|HYPR_CACHE|raw.githubusercontent.com/[^/]+/hyprland-void' "$SCRIPT"; then
	echo "build-iso-void_test: the ISO stages Hyprland packages by hand again" >&2
	exit 1
fi

echo "build-iso-void_test: ok"

