import qs
import qs.modules.common
import QtQuick
import Quickshell
import Quickshell.Io
import Quickshell.Services.Pam

Scope {
    id: root

    enum ActionEnum { Unlock, Poweroff, Reboot }

    signal shouldReFocus()
    signal unlocked(targetAction: var)
    signal failed()

    // These properties are in the context and not individual lock surfaces
    // so all surfaces can share the same state.
    property string currentText: ""
    property bool unlockInProgress: false
    property bool showFailure: false
    property bool fingerprintsConfigured: false
    // A security key (FIDO2) unlocks too, once `toren passkey add` has
    // recorded one and passkey sign-in is on. keyPrompt is pam_u2f's cue
    // ("Please touch the device.") while it waits for a touch.
    property bool passkeysConfigured: false
    property string keyPrompt: ""
    property var targetAction: LockContext.ActionEnum.Unlock
    property bool alsoInhibitIdle: false

    function resetTargetAction() {
        root.targetAction = LockContext.ActionEnum.Unlock;
    }

    function clearText() {
        root.currentText = "";
    }

    function resetClearTimer() {
        passwordClearTimer.restart();
    }

    function reset() {
        root.resetTargetAction();
        root.clearText();
        root.unlockInProgress = false;
        stopFingerPam();
        stopKeyPam();
    }

    Timer {
        id: passwordClearTimer
        interval: 10000
        onTriggered: {
            root.reset();
        }
    }

    onCurrentTextChanged: {
        if (currentText.length > 0) {
            showFailure = false;
            GlobalStates.screenUnlockFailed = false;
        }
        GlobalStates.screenLockContainsCharacters = currentText.length > 0;
        passwordClearTimer.restart();
    }

    function tryUnlock(alsoInhibitIdle = false) {
        root.alsoInhibitIdle = alsoInhibitIdle;
        root.unlockInProgress = true;
        pam.start();
    }

    function tryFingerUnlock() {
        if (root.fingerprintsConfigured) {
            fingerPam.start();
        }
    }

    function stopFingerPam() {
        if (fingerPam.active) {
            fingerPam.abort();
        }
    }

    // Re-reads whether passkey sign-in is on (it can change while the shell
    // runs), then waits for a touch on the key.
    function tryKeyUnlock() {
        passkeyCheckProc.running = false;
        passkeyCheckProc.running = true;
    }

    function stopKeyPam() {
        keyRetry.stop();
        root.keyPrompt = "";
        if (keyPam.active) {
            keyPam.abort();
        }
    }

    function startKeyPam() {
        if (root.passkeysConfigured && GlobalStates.screenLocked && !keyPam.active) {
            keyPam.start();
        }
    }

    Process {
        id: passkeyCheckProc
        command: ["sh", "-c", "toren passkey status --json 2>/dev/null"]
        stdout: StdioCollector {
            id: passkeyOutputCollector
            onStreamFinished: {
                try {
                    root.passkeysConfigured = JSON.parse(passkeyOutputCollector.text).lock === true;
                } catch (e) {
                    root.passkeysConfigured = false;
                }
                root.startKeyPam();
            }
        }
    }

    // With no key plugged in, pam_u2f gives up at once, and a key left idle
    // times out; either way, look again shortly while the screen stays locked.
    Timer {
        id: keyRetry
        interval: 2500
        onTriggered: root.startKeyPam()
    }

    Process {
        id: fingerprintCheckProc
        running: true
        command: ["bash", "-c", "fprintd-list $(whoami)"]
        stdout: StdioCollector {
            id: fingerprintOutputCollector
            onStreamFinished: {
                root.fingerprintsConfigured = fingerprintOutputCollector.text.includes("Fingerprints for user");
            }
        }
        onExited: (exitCode, exitStatus) => {
            if (exitCode !== 0) {
                // console.warn("[LockContext] fprintd-list command exited with error:", exitCode, exitStatus);
                root.fingerprintsConfigured = false;
            }
        }
    }
    
    PamContext {
        id: pam

        // pam_unix will ask for a response for the password prompt
        onPamMessage: {
            if (this.responseRequired) {
                this.respond(root.currentText);
            }
        }

        // pam_unix won't send any important messages so all we need is the completion status.
        onCompleted: result => {
            if (result == PamResult.Success) {
                root.unlocked(root.targetAction);
                stopFingerPam();
                stopKeyPam();
            } else {
                root.clearText();
                root.unlockInProgress = false;
                GlobalStates.screenUnlockFailed = true;
                root.showFailure = true;
            }
        }
    }

    PamContext {
        id: fingerPam

        configDirectory: "pam"
        config: "fprintd.conf"

        onCompleted: result => {
            if (result == PamResult.Success) {
                root.unlocked(root.targetAction);
                stopFingerPam();
            } else if (result == PamResult.Error) { // if timeout or etc..
                tryFingerUnlock()
            }
        }
    }

    PamContext {
        id: keyPam

        configDirectory: "pam"
        config: "u2f.conf"

        onPamMessage: {
            if (this.responseRequired) {
                // A key that wants its PIN cannot be answered from here; an
                // empty answer fails this try, and the password still works.
                this.respond("");
                return;
            }
            root.keyPrompt = this.messageIsError ? "" : this.message;
        }

        onCompleted: result => {
            root.keyPrompt = "";
            if (result == PamResult.Success) {
                root.unlocked(root.targetAction);
                stopFingerPam();
                stopKeyPam();
            } else if (GlobalStates.screenLocked) {
                keyRetry.restart();
            }
        }
    }
}
