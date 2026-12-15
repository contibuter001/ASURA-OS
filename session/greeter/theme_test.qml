import QtQuick
import QtTest

// Runs the real login surface against plain properties instead of greetd,
// because the surface cannot have a daemon under qmltestrunner. Run by
// session/greeter_test.sh when qmltestrunner is installed.
Item {
    id: top
    width: 1600
    height: 900

    Loader {
        id: loader
        anchors.fill: parent
        focus: true
        source: Qt.resolvedUrl("Main.qml")
    }

    TestCase {
        name: "greeter"
        when: windowShown

        readonly property var users: [
            { name: "guest", label: "guest", face: "" },
            { name: "mohit", label: "Mohit", face: "" }
        ]
        // As toren greeter sessions prints them: Toren first.
        readonly property var sessions: [
            { name: "Toren", file: "/usr/share/wayland-sessions/toren.desktop", argv: ["/usr/share/toren/session/toren-session"] },
            { name: "Hyprland", file: "/usr/share/wayland-sessions/hyprland.desktop", argv: ["/usr/bin/Hyprland"] }
        ]

        // Each test gets a fresh surface: QML runs test functions
        // alphabetically, and a click in one must not leak into the next.
        function init() {
            loader.active = false
            loader.active = true
            wait(50)
            loader.item.rememberedUser = "mohit"
            loader.item.users = users
            loader.item.sessions = sessions
            loader.item.selectedSession = 0
            wait(50)
        }

        function chip(item, text) {
            if (item.text === text && item.clicked !== undefined)
                return item
            for (var i = 0; i < item.children.length; ++i) {
                var found = chip(item.children[i], text)
                if (found)
                    return found
            }
            return null
        }

        function named(item, objectName) {
            if (item.objectName === objectName)
                return item
            for (var i = 0; i < item.children.length; ++i) {
                var found = named(item.children[i], objectName)
                if (found)
                    return found
            }
            return null
        }

        function type(text) {
            for (var i = 0; i < text.length; ++i)
                keyClick(text[i])
        }

        function test_remembered_user_is_selected_and_toren_is_first() {
            compare(loader.item.sessions[0].name, "Toren")
            compare(loader.item.selectedSession, 0)
            compare(loader.item.userName, "mohit")
            compare(loader.item.userLabel, "Mohit")
        }

        function test_typing_and_enter_ask_for_a_login() {
            var calls = []
            loader.item.loginRequested.connect(function (user, password) {
                calls.push([user, password])
            })
            type("secret")
            keyClick(Qt.Key_Return)
            compare(calls.length, 1)
            compare(calls[0], ["mohit", "secret"])
        }

        // A busy surface must not send the same password twice while greetd is
        // still answering the first attempt.
        function test_a_busy_surface_does_not_send_again() {
            var calls = 0
            loader.item.loginRequested.connect(function () { calls += 1 })
            loader.item.busy = true
            type("secret")
            keyClick(Qt.Key_Return)
            compare(calls, 0)
            loader.item.busy = false
        }

        // Clearing the field after a failure used to wipe the shell's message
        // along with the password. The surface reports the edit and the shell
        // decides what the message becomes; the shell's own clear is silent.
        function test_editing_after_a_failure_reports_the_edit_and_clears_the_field() {
            var edits = 0
            loader.item.passwordEdited.connect(function () { edits += 1 })
            loader.item.failed = true
            loader.item.message = "Incorrect password"
            type("wrong")
            keyClick(Qt.Key_Return)
            verify(edits > 0)
            var before = edits
            loader.item.resetToken += 1
            compare(edits, before)
            compare(named(loader.item, "passwordHint").visible, true)
        }

        function test_choosing_a_session_and_a_user_changes_the_login() {
            var chosen = -1
            loader.item.sessionSelected.connect(function (index) { chosen = index })
            var button = named(loader.item, "settingsButton")
            var menu = named(loader.item, "settingsMenu")
            mouseClick(button)
            verify(menu.visible)
            verify(chip(loader.item, "Toren").active)
            mouseClick(chip(loader.item, "Hyprland"))
            verify(!menu.visible)
            compare(chosen, 1)

            mouseClick(button)
            verify(menu.visible)
            mouseClick(chip(loader.item, "guest"))
            verify(!menu.visible)
            compare(loader.item.userName, "guest")
            compare(loader.item.userLabel, "guest")
        }

        function test_power_follows_what_the_shell_allows() {
            var actions = []
            loader.item.powerRequested.connect(function (action) { actions.push(action) })
            mouseClick(chip(loader.item, "Shut down"))
            compare(actions[0], "poweroff")
            mouseClick(chip(loader.item, "Restart"))
            compare(actions[1], "reboot")
            mouseClick(chip(loader.item, "Sleep"))
            compare(actions[2], "suspend")
            loader.item.canReboot = false
            verify(!chip(loader.item, "Restart").visible)
            loader.item.canReboot = true
        }

        function test_clock_shows_time_and_date() {
            var timeText = named(loader.item, "clockTime")
            var dateText = named(loader.item, "clockDate")
            verify(timeText !== null)
            verify(dateText !== null)
            verify(timeText.text.length >= 4)
            verify(dateText.text.length >= 5)
        }

        function test_empty_face_shows_the_user_initial() {
            var mark = named(loader.item, "avatarMark")
            var fallback = named(loader.item, "avatarFallback")
            var label = named(loader.item, "userLabel")
            verify(mark !== null)
            verify(fallback !== null)
            verify(label !== null)
            verify(fallback.visible)
            compare(label.text, "Mohit")
            compare(mark.text, "M")
            mouseClick(named(loader.item, "settingsButton"))
            verify(named(loader.item, "settingsMenu").visible)
            mouseClick(chip(loader.item, "guest"))
            compare(loader.item.userName, "guest")
            compare(label.text, "guest")
            compare(mark.text, "G")
        }

        function test_password_pill_submits_from_its_button() {
            var calls = []
            loader.item.loginRequested.connect(function (user, password) {
                calls.push([user, password])
            })
            var pill = named(loader.item, "passwordPill")
            var hint = named(loader.item, "passwordHint")
            var submit = named(loader.item, "submitLogin")
            verify(pill !== null)
            verify(hint !== null)
            verify(submit !== null)
            compare(pill.radius, pill.height / 2)
            compare(hint.text, "Password")
            verify(hint.visible)
            type("secret")
            verify(!hint.visible)
            mouseClick(submit)
            compare(calls.length, 1)
            compare(calls[0], ["mohit", "secret"])
        }

        function test_settings_menu_opens_on_the_gear_and_toren_is_active() {
            var button = named(loader.item, "settingsButton")
            var menu = named(loader.item, "settingsMenu")
            verify(button !== null)
            verify(menu !== null)
            verify(!menu.visible)
            var buttonAt = button.mapToItem(loader.item, 0, 0)
            verify(buttonAt.x > loader.item.width * 0.7)
            verify(buttonAt.y > loader.item.height * 0.7)
            mouseClick(button)
            verify(menu.visible)
            verify(chip(loader.item, "Toren").active)
            verify(chip(loader.item, "Mohit").active)
            mouseClick(button)
            verify(!menu.visible)
        }

        function test_escape_and_scrim_close_the_settings_menu() {
            var button = named(loader.item, "settingsButton")
            var menu = named(loader.item, "settingsMenu")
            mouseClick(button)
            verify(menu.visible)
            keyClick(Qt.Key_Escape)
            verify(!menu.visible)
            verify(loader.status === Loader.Ready)
            mouseClick(button)
            verify(menu.visible)
            mouseClick(named(loader.item, "settingsScrim"), 80, 450)
            verify(!menu.visible)
        }

        function test_battery_charge_shows_percent_and_hides_when_unknown() {
            var pill = named(loader.item, "batteryPill")
            var percent = named(loader.item, "batteryPercent")
            var glyph = named(loader.item, "batteryGlyph")
            var shutdown = chip(loader.item, "Shut down")
            verify(pill !== null)
            verify(percent !== null)
            verify(glyph !== null)
            verify(shutdown !== null)
            var powerAt = shutdown.mapToItem(loader.item, 0, 0)
            verify(powerAt.x > loader.item.width * 0.45)
            verify(powerAt.y < loader.item.height * 0.25)
            loader.item.chargePercent = 80
            loader.item.chargeStatus = "Charging"
            verify(pill.visible)
            compare(percent.text, "80%")
            verify(glyph.showBolt)
            loader.item.chargeStatus = "Not charging"
            verify(!glyph.showBolt)
            loader.item.chargePercent = -1
            verify(!pill.visible)
        }

        // The shell owns the messages; the surface says what is missing when
        // the shell has nothing to say.
        function test_missing_accounts_or_sessions_are_named() {
            loader.item.users = []
            compare(loader.item.statusMessage, "No accounts available")
            loader.item.users = users
            loader.item.sessions = []
            compare(loader.item.statusMessage, "No desktop session is installed")
            loader.item.sessions = sessions
            compare(loader.item.statusMessage, "")
            loader.item.message = "Incorrect password"
            compare(loader.item.statusMessage, "Incorrect password")
            loader.item.message = ""
        }
    }
}
