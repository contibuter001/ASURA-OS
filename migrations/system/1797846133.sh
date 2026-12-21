#!/bin/sh
echo "Quiet boot and a more responsive kernel on the GRUB command line"

# Two things the installer's kernel command line now carries, added to
# machines installed before it did:
#
#   quiet splash loglevel=3 rd.udev.log_level=3 udev.log_level=3
#   vt.global_cursor_default=0
#       keep the boot on the splash instead of scrolling kernel, udev and
#       runit text over the screen. Older installs boot with some of these
#       missing and show a text console for most of the boot.
#   preempt=full nowatchdog
#       Void's kernel is built with PREEMPT_DYNAMIC and boots "voluntary";
#       full preemption lets the desktop's threads run sooner under load.
#       nowatchdog drops the soft-lockup watchdog's timer wakeups.
#
# Only missing words are added, so anything the user put on the line stays,
# and a machine that already has them is left alone. The new line takes effect
# at the next boot.
set -eu

ROOT="${ROOT:-}"

[ ! -f "$ROOT/etc/toren-live" ] || exit 0
if [ ! -f "$ROOT/etc/os-release" ] || ! grep -qx 'ID=toren' "$ROOT/etc/os-release"; then
	exit 0
fi

GRUB="$ROOT/etc/default/grub"
[ -f "$GRUB" ] || exit 0

line=$(sed -n 's/^GRUB_CMDLINE_LINUX_DEFAULT="\(.*\)"[[:space:]]*$/\1/p' "$GRUB" | tail -n 1)
if ! grep -q '^GRUB_CMDLINE_LINUX_DEFAULT=' "$GRUB"; then
	line=""
fi

new="$line"
for word in quiet splash loglevel=3 rd.udev.log_level=3 udev.log_level=3 \
	vt.global_cursor_default=0 preempt=full nowatchdog; do
	key=${word%%=*}
	case " $new " in
	*" $word "*) continue ;;
	# the same option with another value: the user's choice wins
	*" $key="*) continue ;;
	esac
	new="${new:+$new }$word"
done

[ "$new" != "$line" ] || exit 0

tmp="$GRUB.toren-new"
if grep -q '^GRUB_CMDLINE_LINUX_DEFAULT=' "$GRUB"; then
	awk -v v="$new" '
		/^GRUB_CMDLINE_LINUX_DEFAULT=/ { print "GRUB_CMDLINE_LINUX_DEFAULT=\"" v "\""; next }
		{ print }
	' "$GRUB" >"$tmp"
else
	cat "$GRUB" >"$tmp"
	printf 'GRUB_CMDLINE_LINUX_DEFAULT="%s"\n' "$new" >>"$tmp"
fi
mv -f "$tmp" "$GRUB"
echo "  kernel command line: $new"

# Regenerate grub.cfg only on the running system; an image build makes its own.
if [ -z "$ROOT" ] && [ -f /boot/grub/grub.cfg ] && command -v grub-mkconfig >/dev/null 2>&1; then
	grub-mkconfig -o /boot/grub/grub.cfg >/dev/null 2>&1 ||
		echo "  grub-mkconfig failed; run: sudo update-grub"
fi
