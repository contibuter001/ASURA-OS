pragma Singleton
pragma ComponentBehavior: Bound

import Quickshell
import Quickshell.Bluetooth
import Quickshell.Io
import QtQuick
import qs.modules.common

Singleton {
    id: root

    readonly property bool available: Bluetooth.adapters.values.length > 0
    readonly property bool enabled: Bluetooth.defaultAdapter?.enabled ?? false
    readonly property bool blocked: (Bluetooth.defaultAdapter && typeof BluetoothAdapterState !== "undefined")
        ? Bluetooth.defaultAdapter.state === BluetoothAdapterState.Blocked
        : false
    readonly property BluetoothDevice firstActiveDevice: Bluetooth.defaultAdapter?.devices.values.find(device => device.connected) ?? null
    readonly property int activeDeviceCount: Bluetooth.defaultAdapter?.devices.values.filter(device => device.connected).length ?? 0
    readonly property bool connected: Bluetooth.devices.values.some(d => d.connected)

    property string busyAddress: ""
    property string errorAddress: ""
    property string errorMessage: ""

    function isBusy(device) {
        if (!device)
            return false;
        if (device.address && root.busyAddress === device.address)
            return true;
        if (device.pairing)
            return true;
        if (typeof BluetoothDeviceState !== "undefined") {
            return device.state === BluetoothDeviceState.Connecting
                || device.state === BluetoothDeviceState.Disconnecting;
        }
        return false;
    }

    function errorFor(device) {
        if (!device || !device.address)
            return "";
        return root.errorAddress === device.address ? root.errorMessage : "";
    }

    function enableAdapter() {
        const adapter = Bluetooth.defaultAdapter;
        if (!adapter)
            return;
        if (root.blocked || unblockProc.running) {
            if (!unblockProc.running)
                unblockProc.running = true;
            return;
        }
        adapter.enabled = true;
    }

    function disableAdapter() {
        const adapter = Bluetooth.defaultAdapter;
        if (!adapter)
            return;
        adapter.discovering = false;
        adapter.enabled = false;
    }

    function toggleAdapter() {
        if (root.enabled) {
            disableAdapter();
        } else {
            enableAdapter();
        }
    }

    // BlueZ Device1.Pair/Connect register no agent, so pairing or connecting
    // an unpaired/stale-bond device fails with br-connection-canceled or
    // authorization errors. Drive bluetoothctl with NoInputNoOutput agent,
    // holding a scan during pairing, trusting, and retrying connect for HID/audio.
    function connectDevice(device) {
        if (!device || !device.address || isBusy(device) || linkProc.running || device.connected)
            return;
        root.errorAddress = "";
        root.errorMessage = "";
        root.busyAddress = device.address;

        // Pause active discovery on the adapter before initiating LE/BR pairing
        // or connection: Intel AX201 controllers often drop SMP handshakes when
        // scanning concurrently.
        if (Bluetooth.defaultAdapter?.discovering) {
            Bluetooth.defaultAdapter.discovering = false;
        }
        console.info("[BluetoothStatus] connecting", device.address);

        const script = `
mac="$1"

reason() {
    local out=$1 line
    line=$(grep -iE 'Failed|not available|no default controller|not ready|error|refused|timed out|Authentication|Protocol|Blocked|rfkill|canceled' <<<"$out" | tail -1)
    [ -n "$line" ] || line=$(grep -v '^[[:space:]]*$' <<<"$out" | tail -1)
    printf '%s\\n' "$line"
}

btc() { local t=$1; shift; bluetoothctl --agent KeyboardDisplay --timeout "$t" "$@" 2>&1; }

if command -v rfkill >/dev/null 2>&1; then
    rfkill unblock bluetooth >/dev/null 2>&1 || true
fi

sout=$(bluetoothctl show 2>&1)
if grep -qiE 'No default controller available' <<<"$sout"; then
    printf '%s\\n' "No Bluetooth controller available"
    exit 3
fi
if grep -qiE '^[[:space:]]*Powered:[[:space:]]*no' <<<"$sout"; then
    bluetoothctl power on >/dev/null 2>&1
fi
bluetoothctl pairable on >/dev/null 2>&1 || true

paired=0
grep -qiE '^[[:space:]]*Paired:[[:space:]]*yes' <<<"$(bluetoothctl info "$mac" 2>&1)" && paired=1

ensure_visible() {
    if bluetoothctl info "$mac" 2>&1 | grep -qiE '^[[:space:]]*(Name|Alias):'; then
        bluetoothctl scan off >/dev/null 2>&1 || true
        return 0
    fi
    timeout 5 bluetoothctl --timeout 5 scan on >/dev/null 2>&1 || true
    bluetoothctl scan off >/dev/null 2>&1 || true
}

# Interactive KeyboardDisplay + default-agent + trust-before-pair:
# BLE HID devices (e.g. Logitech MX Master 2S) reject --agent NoInputNoOutput
# with org.bluez.Error.AuthenticationFailed, and Intel AX201 drops SMP when
# scanning concurrently. Keep one interactive bluetoothctl session open and
# auto-confirm any (yes/no) prompt until pairing finishes.
do_pair() {
    ensure_visible
    local d bp line clean out="" rc=1
    d=$(mktemp -d)
    mkfifo "$d/in" "$d/out"
    timeout 30 bluetoothctl <"$d/in" >"$d/out" 2>&1 &
    bp=$!
    exec 3>"$d/in"
    printf 'power on\\npairable on\\nagent off\\nagent KeyboardDisplay\\ndefault-agent\\ntrust %s\\npair %s\\n' "$mac" "$mac" >&3
    while IFS= read -r line; do
        clean=$(printf '%s' "$line" | sed -E 's/\\x1B\\[[0-9;]*[A-Za-z]//g' | tr -d '\\r')
        out="$out$clean"'
'
        case "$clean" in
            *"(yes/no)"*)
                printf 'yes\\n' >&3
                ;;
            *"Pairing successful"*|*"AlreadyExists"*|*"already paired"*|*"Paired: yes"*)
                rc=0
                printf 'quit\\n' >&3
                break
                ;;
            *"Failed to pair"*|*"not available"*|*"AuthenticationFailed"*|*"AuthenticationRejected"*|*"AuthenticationCanceled"*|*"ConnectionAttemptFailed"*)
                rc=1
                printf 'quit\\n' >&3
                break
                ;;
        esac
    done <"$d/out"
    exec 3>&-
    wait "$bp" 2>/dev/null || true
    rm -rf "$d"
    printf '%s\\n' "$out"
    return "$rc"
}
paired_ok() { grep -qiE 'Pairing successful|already[ -]?paired|Paired: yes|AlreadyExists' <<<"$1"; }

connect_try() {
    local out i
    for i in 1 2 3; do
        out=$(btc 20 connect "$mac")
        if grep -qiE 'Connection successful|Connected: yes|already connected' <<<"$out"; then
            return 0
        fi
        sleep 2
    done
    printf '%s\\n' "$out"
    return 1
}

if [ "$paired" = 0 ]; then
    pout=$(do_pair)
    paired_ok "$pout" || { reason "$pout"; exit 1; }
fi
btc 10 trust "$mac" >/dev/null 2>&1
cout=$(connect_try) && exit 0

# Existing bond failed (e.g. device forgot keys): clear and re-bond once.
bluetoothctl remove "$mac" >/dev/null 2>&1
sleep 1
pout=$(do_pair)
paired_ok "$pout" || { reason "$pout"; exit 1; }
btc 10 trust "$mac" >/dev/null 2>&1
cout=$(connect_try) && exit 0
reason "$cout"
exit 2
`;
        linkProc.command = ["bash", "-c", script, "bash", device.address];
        linkProc.running = true;
    }

    function pairDevice(device) {
        connectDevice(device);
    }

    function disconnectDevice(device) {
        if (!device || isBusy(device) || !device.connected)
            return;
        device.disconnect();
    }

    function forgetDevice(device) {
        if (!device || isBusy(device))
            return;
        if (root.errorAddress === device.address) {
            root.errorAddress = "";
            root.errorMessage = "";
        }
        device.forget();
    }

    Process {
        id: unblockProc
        command: ["rfkill", "unblock", "bluetooth"]
        onExited: {
            if (Bluetooth.defaultAdapter)
                Bluetooth.defaultAdapter.enabled = true;
        }
    }

    Process {
        id: linkProc
        stdout: StdioCollector {
            id: linkStdout
        }
        stderr: StdioCollector {
            id: linkStderr
        }
        onExited: exitCode => {
            const addr = root.busyAddress;
            const out = (linkStdout.text || "").trim();
            const err = (linkStderr.text || "").trim();
            root.busyAddress = "";
            if (exitCode !== 0) {
                const msg = out || err || Translation.tr("Connection failed");
                console.warn("[BluetoothStatus] failed for", addr, "exit=" + exitCode + ":", msg);
                if (addr) {
                    root.errorAddress = addr;
                    root.errorMessage = msg;
                    errorClearTimer.restart();
                }
            } else {
                console.info("[BluetoothStatus] connected", addr);
            }
        }
    }

    Timer {
        id: errorClearTimer
        interval: 6000
        repeat: false
        onTriggered: {
            root.errorAddress = "";
            root.errorMessage = "";
        }
    }

    function sortFunction(a, b) {
        // Ones with meaningful names before MAC addresses
        const macRegex = /^([0-9A-Fa-f]{2}-){5}[0-9A-Fa-f]{2}$/;
        const aName = a?.name || "";
        const bName = b?.name || "";
        const aIsMac = macRegex.test(aName);
        const bIsMac = macRegex.test(bName);
        if (aIsMac !== bIsMac)
            return aIsMac ? 1 : -1;

        // Alphabetical by name
        return aName.localeCompare(bName);
    }
    property list<var> connectedDevices: Bluetooth.devices.values.filter(d => d.connected).sort(sortFunction)
    property list<var> pairedButNotConnectedDevices: Bluetooth.devices.values.filter(d => d.paired && !d.connected).sort(sortFunction)
    property list<var> unpairedDevices: Bluetooth.devices.values.filter(d => !d.paired && !d.connected).sort(sortFunction)
    property list<var> friendlyDeviceList: [
        ...connectedDevices,
        ...pairedButNotConnectedDevices,
        ...unpairedDevices
    ]
}
