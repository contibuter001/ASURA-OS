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
    readonly property string connectedLabel: activeDeviceCount > 1
        ? Translation.tr("%1 devices connected").arg(activeDeviceCount)
        : (displayName(firstActiveDevice) || Translation.tr("Not connected"))
    readonly property string toggleLabel: activeDeviceCount > 1
        ? Translation.tr("%1 devices connected").arg(activeDeviceCount)
        : (displayName(firstActiveDevice) || Translation.tr("Bluetooth"))

    property string busyAddress: ""
    property string errorAddress: ""
    property string errorMessage: ""

    function isConnecting(device) {
        if (!device)
            return false;
        if (device.address && root.busyAddress === device.address)
            return true;
        if (device.pairing)
            return true;
        if (typeof BluetoothDeviceState !== "undefined") {
            return device.state === BluetoothDeviceState.Connecting;
        }
        return false;
    }

    function isDisconnecting(device) {
        if (!device)
            return false;
        if (typeof BluetoothDeviceState !== "undefined") {
            return device.state === BluetoothDeviceState.Disconnecting;
        }
        return false;
    }

    function isBusy(device) {
        return isConnecting(device) || isDisconnecting(device);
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
    // authorization errors. Drive bluetoothctl with a KeyboardDisplay agent,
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
    if [ -z "$line" ] && grep -qiE '^Attempting to connect' <<<"$out"; then
        line="Connection timed out"
    fi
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

# One interactive bluetoothctl owns the agent for the whole bond.
# It registers a KeyboardDisplay agent on startup, and "agent off" returns
# as soon as UnregisterAgent is sent. The commands written behind it,
# including pair, then run while that unregister is still in flight, so the
# agent is already gone when the bond starts. BlueZ answers
# "Failed to request default agent: org.bluez.Error.DoesNotExist" and the
# device returns AuthenticationFailed. Leave the agent registered. Wait
# until it is registered and is the default, then trust and pair.
# stdbuf line-buffers stdout: bluetoothctl fully buffers a pipe, and the
# next command must wait for the reply. BLE HID rejects NoInputNoOutput,
# and Intel AX201 drops SMP while a scan is running, so discovery is stopped
# first and any (yes/no) prompt is confirmed.
do_pair() {
    ensure_visible
    local d bp line clean out="" rc=1 phase=waitagent tries=0
    d=$(mktemp -d)
    mkfifo "$d/in" "$d/out"
    timeout 30 stdbuf -oL -eL bluetoothctl --agent KeyboardDisplay <"$d/in" >"$d/out" 2>&1 &
    bp=$!
    exec 3>"$d/in"
    printf 'power on\\npairable on\\n' >&3
    while IFS= read -r line; do
        clean=$(printf '%s' "$line" | sed -E 's/\\x1B\\[[0-9;]*[A-Za-z]//g' | tr -d '\\r')
        out="$out$clean"'
'
        case "$clean" in
            *"(yes/no)"*)
                printf 'yes\\n' >&3
                ;;
            *"Agent registered"*|*"Agent is already registered"*)
                if [ "$phase" = waitagent ]; then
                    phase=waitdefault
                    printf 'default-agent\\n' >&3
                fi
                ;;
            *"Default agent request successful"*)
                if [ "$phase" != pairing ]; then
                    phase=pairing
                    printf 'trust %s\\npair %s\\n' "$mac" "$mac" >&3
                fi
                ;;
            *"No agent is registered"*|*"Failed to register agent"*|*"Failed to request default agent"*)
                if [ "$phase" != pairing ] && [ "$tries" -lt 1 ]; then
                    tries=$((tries + 1))
                    phase=waitagent
                    printf 'agent KeyboardDisplay\\n' >&3
                elif [ "$phase" != pairing ]; then
                    rc=1
                    printf 'quit\\n' >&3
                    break
                fi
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
    for i in 1 2; do
        out=$(btc 12 connect "$mac")
        if grep -qiE 'Connection successful|Connected: yes|already connected' <<<"$out"; then
            return 0
        fi
        # After a disconnect, BLE devices (e.g. mice) often drop out of BlueZ's
        # advertising cache; a brief scan before retrying lets BlueZ see them.
        if [ "$i" = 1 ]; then
            timeout 4 bluetoothctl --timeout 4 scan on >/dev/null 2>&1 || true
            bluetoothctl scan off >/dev/null 2>&1 || true
        fi
        sleep 1
    done
    printf '%s\\n' "$out"
    return 1
}

if [ "$paired" = 0 ]; then
    pout=$(do_pair)
    paired_ok "$pout" || { reason "$pout"; exit 1; }
    # BlueZ can finish LE pairing while Connected=yes before HoG (org.bluez.Input1)
    # is probed; cycling the connection once ensures /dev/uhid is attached.
    dev_path="/org/bluez/hci0/dev_$(printf '%s' "$mac" | tr ':' '_')"
    if bluetoothctl info "$mac" 2>&1 | grep -qiE '^[[:space:]]*Connected:[[:space:]]*yes'; then
        if bluetoothctl info "$mac" 2>&1 | grep -qiE 'Human Interface Device|00001812'; then
            if ! busctl introspect org.bluez "$dev_path" 2>/dev/null | grep -q 'org.bluez.Input1'; then
                bluetoothctl disconnect "$mac" >/dev/null 2>&1 || true
                sleep 1
            fi
        fi
    fi
fi
btc 10 trust "$mac" >/dev/null 2>&1
cout=$(connect_try) && exit 0

# Existing bond failed. Retry from scratch only when BlueZ says the key is
# stale; a headset that is off or out of range reports "not available" or a
# timeout, and removing its bond then would drop it from the device list.
if grep -qiE 'AuthenticationFailed|AuthenticationRejected|AuthenticationCanceled|key-missing|br-connection-key|Not paired' <<<"$cout"; then
    bluetoothctl remove "$mac" >/dev/null 2>&1
    sleep 1
    pout=$(do_pair)
    paired_ok "$pout" || { reason "$pout"; exit 1; }
    btc 10 trust "$mac" >/dev/null 2>&1
    cout=$(connect_try) && exit 0
fi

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

    // BlueZ leaves Alias — Quickshell's `name` — equal to the device address,
    // dashed or colon-separated, until a name is learned. The name the device
    // itself reports is `deviceName`. A real alias wins; otherwise show that
    // reported name, and only then the address.
    function looksLikeAddress(value) {
        return /^([0-9A-Fa-f]{2}[:-]){5}[0-9A-Fa-f]{2}$/.test(String(value || "").trim());
    }

    function displayName(device) {
        if (!device)
            return "";
        const alias = String(device.name || "");
        if (alias.length > 0 && !looksLikeAddress(alias))
            return alias;
        const reported = String(device.deviceName || "");
        if (reported.length > 0)
            return reported;
        if (alias.length > 0)
            return alias;
        return String(device.address || "");
    }

    function sortFunction(a, b) {
        const aName = displayName(a);
        const bName = displayName(b);
        const aIsMac = looksLikeAddress(aName);
        const bIsMac = looksLikeAddress(bName);
        if (aIsMac !== bIsMac)
            return aIsMac ? 1 : -1;
        return aName.localeCompare(bName);
    }
    property list<var> connectedDevices: Bluetooth.devices.values.filter(d => d.connected).sort(sortFunction)
    property list<var> pairedButNotConnectedDevices: Bluetooth.devices.values.filter(d => d.paired && !d.connected).sort(sortFunction)
    property list<var> unpairedDevices: Bluetooth.devices.values.filter(d => !d.paired && !d.connected).sort(sortFunction)
    // Nearby devices that broadcast no name: BlueZ can only show their
    // address. Most use a random private address (first byte 40-7F) that
    // phones, laptops, watches and trackers rotate for privacy, and cannot be
    // told apart, so they are kept out of the main list, as GNOME does. A
    // device in pairing mode sends its name and moves into the list by itself.
    property list<var> unnamedDevices: unpairedDevices.filter(d => looksLikeAddress(displayName(d)))
    property list<var> namedUnpairedDevices: unpairedDevices.filter(d => !looksLikeAddress(displayName(d)))
    property list<var> friendlyDeviceList: [
        ...connectedDevices,
        ...pairedButNotConnectedDevices,
        ...namedUnpairedDevices
    ]
}
