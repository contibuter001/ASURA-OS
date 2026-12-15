import QtQuick
import QtQuick.Controls
import QtTest

// Runs the real surface against stand-ins for Quickshell: no PAM, no
// compositor, no WlSessionLock. LockSurface.qml is plain QtQuick precisely so
// that is possible. Run by session/toren-lock_test.sh when qmltestrunner is
// installed.
Item {
    id: top
    width: 1600
    height: 900

    Loader {
        id: loader
        anchors.fill: parent
        source: Qt.resolvedUrl("LockSurface.qml")
    }

    TestCase {
        name: "locksurface"
        when: windowShown

        function init() {
            loader.active = false
            loader.active = true
            tryVerify(function () { return loader.item !== null })
            wait(50)
        }

        function named(item, name) {
            if (!item)
                return null
            if (item.objectName === name)
                return item
            for (var i = 0; i < item.children.length; ++i) {
                var found = named(item.children[i], name)
                if (found)
                    return found
            }
            return null
        }

        function passwordField() {
            return named(loader.item, "passwordField")
        }

        // Qt 6 exposes SignalSpy as a type, not the signalSpy() factory the
        // older examples use, so one is made for the surface under test.
        function spyOn(name) {
            var spy = Qt.createQmlObject('import QtTest; SignalSpy {}', top)
            spy.target = loader.item
            spy.signalName = name
            return spy
        }

        // A missing picture must leave a background, not a bare colour: the
        // shipped still is the last thing the surface is allowed to show.
        function test_missing_wallpaper_falls_back_to_the_shipped_still() {
            var picture = named(loader.item, "wallpaperImage")
            verify(picture !== null)
            compare(loader.item.wallpaper, "")
            verify(picture.source.toString().indexOf("/usr/share/toren/backgrounds/eva-berserk.jpg") >= 0)
        }

        // A chosen picture is used as given, and changing the choice while the
        // surface is up follows it.
        function test_the_chosen_picture_is_drawn() {
            loader.item.wallpaper = "/tmp/toren-lock-test.jpg"
            var picture = named(loader.item, "wallpaperImage")
            tryVerify(function () {
                return picture.source.toString().indexOf("/tmp/toren-lock-test.jpg") >= 0
            })
        }

        // The field asks for an unlock with exactly what was typed, and nothing
        // when the surface is still signing in.
        function test_enter_asks_for_an_unlock() {
            var spy = spyOn("unlockRequested")
            var field = passwordField()
            field.text = "correct horse"
            field.accepted()
            compare(spy.count, 1)
            compare(spy.signalArguments[0][0], "correct horse")

            spy.clear()
            loader.item.busy = true
            field.text = "another"
            field.accepted()
            compare(spy.count, 0)
        }

        // A wrong password clears the field and says so, so the next attempt
        // starts empty.
        function test_a_failure_clears_the_field_and_names_it() {
            var field = passwordField()
            field.text = "wrong"
            loader.item.message = "Incorrect password"
            loader.item.failed = true
            wait(20)
            compare(field.text, "")
            compare(loader.item.message, "Incorrect password")
        }

        function test_busy_disables_the_field() {
            var field = passwordField()
            loader.item.busy = true
            verify(!field.enabled)
            loader.item.busy = false
            verify(field.enabled)
        }

        // The power row is what an unattended lock screen offers; each button
        // names its action exactly once.
        function test_power_buttons_report_their_action() {
            var spy = spyOn("powerRequested")
            var reboot = named(loader.item, "power-reboot")
            verify(reboot !== null)
            mouseClick(reboot)
            compare(spy.count, 1)
            compare(spy.signalArguments[0][0], "reboot")
        }

        // Quickshell reports which power actions this machine can do; the
        // surface must not offer one it cannot.
        function test_unavailable_power_actions_are_hidden() {
            loader.item.canSuspend = false
            loader.item.canPowerOff = false
            wait(20)
            verify(!named(loader.item, "power-suspend").visible)
            verify(!named(loader.item, "power-poweroff").visible)
            verify(named(loader.item, "power-reboot").visible)
        }
    }
}
