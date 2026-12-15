# Hardware

- Consult the [Hardware Compatibility & Support Matrix](../hardware.md) for laptop line support levels, component details, and how to submit a hardware report.
- `toren hardware report`: what Toren found in your machine.
  `toren hardware report --submit` prepares a redacted report and opens a pre-filled GitHub issue in your browser.
  `toren hardware report --profile` prints a candidate profile you can share when you
  report a problem (add `--out FILE` to save it to a file); it helps Toren support your model.
- **Two graphics cards** (laptops): `toren gpu status` shows them;
  `toren gpu run APP` (or `prime-run APP`) runs an app on the faster one.
  `toren gpu switch hybrid|integrated|discrete` sets how the discrete card is powered.
- **Power**: `toren power status`; `toren power profile balanced|performance|battery`.
  Battery charge limit: `toren power threshold PCT` (20–100) sets it where the
  firmware exposes a charge-control node, and keeps it across reboots;
  `toren power threshold` shows the current limit, and
  `toren power threshold reset` drops your limit from the next boot.
- **Brightness**: `toren brightness get|set VALUE|up [N]|down [N]|list`, with
  `--device panel|kbd|external|NAME` (panel is the default);
  `toren brightness list` shows every backlight and DDC/CI monitor it finds.
- **Audio**: the volume keys run `toren-volume up` and `toren-volume down`
  (capped at 100%, or 150% with the volume boost toggle on);
  **Super + Shift + A** runs `toren-restart-audio` to restart the PipeWire stack.
- **Monitors**: **Super + P** toggles between mirroring every display and
  extending them side by side; your pins go in
  `~/.config/toren/hyprland/monitors-user.lua` (or `monitors-user.conf` on
  Hyprland builds before 0.57, which read the older config format).
- **Kernels**: Switch Void kernel series with `toren kernel [list | set NAME | remove NAME]`.
  Series include `linux` (stable), `linux-lts` (long-term support), and `linux-mainline`.
  `set` installs the kernel, updates GRUB, and preserves the current kernel as fallback.
  If an NVIDIA driver package (`nvidia`, `nvidia-dkms`, or `nvidia-open`) is
  installed, `set` verifies the matching `<kernel>-headers` package exists in
  the repositories — refusing the switch if it does not — and installs it too.
- **Firmware**: `toren firmware` (see the updates chapter).
- **Secure Boot** is not supported yet: keep it off in your firmware settings.
