pragma ComponentBehavior: Bound

import QtQuick

// The login surface, drawn by Quickshell for greetd.
//
// This file is plain QtQuick and knows nothing about greetd or a socket. The
// shell entry point (shell.qml) owns the greetd conversation, the account and
// session lists, and the power actions; it feeds this surface through the
// properties below and listens for the three signals. That keeps the surface
// runnable under qmltestrunner with no daemon, no compositor and no display.
Rectangle {
    id: root

    color: "#07080c"

    readonly property real u: Math.max(1, height / 900)
    readonly property real fieldWidth: Math.min(width - 80 * u, 400 * u)

    // A file:// URL. shell.qml turns the administrator's choice in /etc into
    // this; the default is the picture the package ships. The property, not a
    // hard-coded path, is what `toren greeter wallpaper` changes.
    property string wallpaper: "file:///usr/share/toren/backgrounds/eva-berserk.jpg"
    property var users: []                  // [{ name, label, face }]
    property var sessions: []               // [{ name, file, argv }], Toren first
    property int selectedSession: 0
    property string rememberedUser: ""
    property bool busy: false
    property bool testMode: false
    property string message: ""
    property bool failed: false
    property int resetToken: 0
    property int chargePercent: -1
    property string chargeStatus: ""
    property bool canSuspend: true
    property bool canReboot: true
    property bool canPowerOff: true

    readonly property bool chargeCharging: chargeStatus.toLowerCase() === "charging"
    // Everything the user needs to know before a login can be attempted. The
    // shell's message wins; when there is none, say what is missing instead of
    // leaving a dead arrow button.
    readonly property string statusMessage: {
        if (message !== "")
            return message
        if (users.length === 0)
            return qsTr("No accounts available")
        if (sessions.length === 0)
            return qsTr("No desktop session is installed")
        return ""
    }

    property string userName: ""
    property string userLabel: ""
    property string userFace: ""
    property bool settingsOpen: false
    // Set while the shell clears the field after a failure, so the clear does
    // not look like the user typing again and erase the error it came with.
    property bool clearingPassword: false

    signal loginRequested(string user, string password)
    signal sessionSelected(int index)
    signal powerRequested(string action)
    signal passwordEdited()

    function login() {
        if (busy || userName === "" || sessions.length === 0)
            return
        root.loginRequested(userName, password.text)
    }

    function selectUser(name, label, face) {
        userName = name
        userLabel = label || name
        userFace = face || ""
    }

    function chooseUser(index) {
        if (index < 0 || index >= users.length)
            return
        var u = users[index]
        selectUser(u.name, u.label, u.face || "")
    }

    function pickRemembered() {
        if (users.length === 0) {
            userName = ""
            userLabel = ""
            userFace = ""
            return
        }
        var pick = 0
        for (var i = 0; i < users.length; ++i)
            if (users[i].name === rememberedUser) {
                pick = i
                break
            }
        chooseUser(pick)
    }

    onUsersChanged: pickRemembered()
    // The shell learns the account and the list from the same helper; either
    // may arrive first.
    onRememberedUserChanged: pickRemembered()

    // The shell bumps this after a failed password; a cleared field is what
    // lets the next attempt start from a known state.
    onResetTokenChanged: {
        clearingPassword = true
        password.text = ""
        clearingPassword = false
        password.forceActiveFocus()
    }

    // The password is the only field, so it is ready as soon as the screen is.
    Component.onCompleted: password.forceActiveFocus()

    function closeSettings() {
        settingsOpen = false
        password.forceActiveFocus()
    }

    Keys.onEscapePressed: function(event) {
        if (settingsOpen) {
            closeSettings()
            event.accepted = true
        } else if (testMode) {
            Qt.quit()
        }
    }

    QtObject {
        id: clock
        property date now: new Date()
    }

    Timer {
        interval: 1000
        running: true
        repeat: true
        triggeredOnStart: true
        onTriggered: clock.now = new Date()
    }

    Image {
        id: wallpaperImage
        anchors.fill: parent
        // The binding follows the chosen picture; a bad file falls back to the
        // shipped one instead of painting the bare window colour.
        property string fallback: "file:///usr/share/toren/backgrounds/eva-berserk.jpg"
        property string shown: root.wallpaper
        source: shown
        fillMode: Image.PreserveAspectCrop
        asynchronous: true
        smooth: true
        onStatusChanged: {
            if (status === Image.Error && shown !== fallback)
                shown = fallback
        }
        Connections {
            target: root
            function onWallpaperChanged() {
                wallpaperImage.shown = root.wallpaper
            }
        }
    }

    Rectangle {
        anchors.fill: parent
        gradient: Gradient {
            GradientStop { position: 0.0; color: "#c20c0e14" }
            GradientStop { position: 0.34; color: "#4a101218" }
            GradientStop { position: 0.58; color: "#5c12141c" }
            GradientStop { position: 1.0; color: "#e006070c" }
        }
    }

    Rectangle {
        anchors.fill: parent
        gradient: Gradient {
            orientation: Gradient.Horizontal
            GradientStop { position: 0.0; color: "#59000000" }
            GradientStop { position: 0.18; color: "#00000000" }
            GradientStop { position: 0.82; color: "#00000000" }
            GradientStop { position: 1.0; color: "#59000000" }
        }
    }

    Item {
        id: clockBlock
        anchors.top: parent.top
        anchors.topMargin: 40 * root.u
        anchors.horizontalCenter: parent.horizontalCenter
        width: Math.max(clockTime.implicitWidth, clockDate.implicitWidth)
        height: clockTime.implicitHeight + clockDate.implicitHeight

        Text {
            id: clockTime
            objectName: "clockTime"
            anchors.horizontalCenter: parent.horizontalCenter
            anchors.top: parent.top
            text: Qt.formatTime(clock.now, "HH:mm")
            color: "#ffffff"
            font.pixelSize: 76 * root.u
            font.weight: Font.Bold
            font.letterSpacing: -1.2 * root.u
        }
        Text {
            id: clockDate
            objectName: "clockDate"
            anchors.horizontalCenter: parent.horizontalCenter
            anchors.top: clockTime.bottom
            text: Qt.formatDate(clock.now, "dddd, MMMM d")
            color: "#d4d4dc"
            font.pixelSize: 18 * root.u
            font.weight: Font.Normal
            font.letterSpacing: 0.4 * root.u
        }
    }

    Column {
        id: identity
        anchors.centerIn: parent
        width: root.fieldWidth
        spacing: 14 * root.u

        Item {
            width: parent.width
            height: avatar.height

            Avatar {
                id: avatar
                anchors.horizontalCenter: parent.horizontalCenter
                unit: root.u
                label: root.userLabel
                face: root.userFace
            }
        }

        Text {
            objectName: "userLabel"
            width: parent.width
            horizontalAlignment: Text.AlignHCenter
            text: root.userLabel
            color: "#ffffff"
            font.pixelSize: 22 * root.u
            font.weight: Font.Medium
        }

        Rectangle {
            id: passwordPill
            objectName: "passwordPill"
            width: parent.width
            height: 54 * root.u
            radius: height / 2
            color: password.activeFocus ? "#34ffffff" : (pillHover.hovered ? "#2affffff" : "#1cffffff")
            border.width: password.activeFocus || submit.activeFocus ? 1.5 : 1
            border.color: (password.activeFocus || submit.activeFocus) ? "#f7f7f8" : (pillHover.hovered ? "#8cffffff" : "#52ffffff")

            Behavior on color {
                ColorAnimation { duration: 180 }
            }
            Behavior on border.color {
                ColorAnimation { duration: 180 }
            }

            HoverHandler {
                id: pillHover
            }

            TextInput {
                id: password
                anchors.left: parent.left
                anchors.right: submit.left
                anchors.top: parent.top
                anchors.bottom: parent.bottom
                anchors.leftMargin: 22 * root.u
                anchors.rightMargin: 8 * root.u
                verticalAlignment: TextInput.AlignVCenter
                echoMode: TextInput.Password
                inputMethodHints: Qt.ImhSensitiveData
                color: "#ffffff"
                font.pixelSize: 17 * root.u
                selectionColor: "#88ffffff"
                selectedTextColor: "#141418"
                focus: true
                clip: true
                selectByMouse: true
                enabled: !root.busy
                onAccepted: root.login()
                // Typing again clears the last error, which the shell owns.
                onTextChanged: if (root.failed && !root.clearingPassword) root.passwordEdited()
            }
            Text {
                objectName: "passwordHint"
                z: -1
                anchors.fill: password
                verticalAlignment: Text.AlignVCenter
                visible: password.text === ""
                text: qsTr("Password")
                color: "#9b9ba6"
                font.pixelSize: 17 * root.u
            }

            Rectangle {
                id: submit
                anchors.right: parent.right
                anchors.rightMargin: 6 * root.u
                anchors.verticalCenter: parent.verticalCenter
                width: 42 * root.u
                height: width
                radius: width / 2
                color: submitArea.pressed ? "#d5d5db" : (submitArea.containsMouse ? "#ffffff" : "#f2f2f4")
                border.width: activeFocus ? 2 : 0
                border.color: "#1c1c22"
                activeFocusOnTab: true

                Behavior on color {
                    ColorAnimation { duration: 140 }
                }

                Accessible.role: Accessible.Button
                Accessible.name: qsTr("Log in")

                Canvas {
                    anchors.centerIn: parent
                    width: 16 * root.u
                    height: width
                    antialiasing: true
                    onPaint: {
                        var ctx = getContext("2d")
                        if (!ctx)
                            return
                        ctx.clearRect(0, 0, width, height)
                        ctx.save()
                        ctx.scale(width / 16, height / 16)
                        ctx.strokeStyle = "#1c1c22"
                        ctx.lineWidth = 1.7
                        ctx.lineCap = "round"
                        ctx.lineJoin = "round"
                        ctx.beginPath()
                        ctx.moveTo(3, 8)
                        ctx.lineTo(12.2, 8)
                        ctx.moveTo(8.2, 3.6)
                        ctx.lineTo(12.6, 8)
                        ctx.lineTo(8.2, 12.4)
                        ctx.stroke()
                        ctx.restore()
                    }
                    Component.onCompleted: requestPaint()
                }

                MouseArea {
                    id: submitArea
                    objectName: "submitLogin"
                    anchors.fill: parent
                    hoverEnabled: true
                    cursorShape: Qt.PointingHandCursor
                    onClicked: root.login()
                }

                Keys.onReturnPressed: root.login()
                Keys.onEnterPressed: root.login()
                Keys.onSpacePressed: root.login()
            }
        }

        Item {
            width: parent.width
            height: Math.max(statusText.implicitHeight, 22 * root.u)

            Text {
                id: statusText
                width: parent.width
                horizontalAlignment: Text.AlignHCenter
                wrapMode: Text.WordWrap
                text: root.statusMessage
                color: root.failed ? "#ff8f86" : "#dedee6"
                font.pixelSize: 14 * root.u
            }
        }
    }

    Rectangle {
        id: utility
        anchors.top: parent.top
        anchors.right: parent.right
        anchors.topMargin: 22 * root.u
        anchors.rightMargin: 24 * root.u
        height: 34 * root.u
        width: utilityRow.implicitWidth + 16 * root.u
        radius: height / 2
        color: "#3812141c"
        border.width: 1
        border.color: "#26ffffff"

        Row {
            id: utilityRow
            anchors.centerIn: parent
            spacing: 0

            Item {
                width: batteryPill.visible ? 10 * root.u : 4 * root.u
                height: 1
            }

            Item {
                id: batteryPill
                objectName: "batteryPill"
                visible: root.chargePercent >= 0
                width: batteryGlyph.width + 6 * root.u + batteryPercent.implicitWidth
                height: 26 * root.u

                Canvas {
                    id: batteryGlyph
                    objectName: "batteryGlyph"
                    property int level: Math.max(0, root.chargePercent)
                    property bool showBolt: root.chargeCharging
                    width: 20 * root.u
                    height: 10.5 * root.u
                    anchors.left: parent.left
                    anchors.verticalCenter: parent.verticalCenter
                    antialiasing: true
                    renderTarget: Canvas.Image
                    canvasSize: Qt.size(Math.max(2, Math.round(width * 2)), Math.max(2, Math.round(height * 2)))
                    onLevelChanged: requestPaint()
                    onShowBoltChanged: requestPaint()
                    onWidthChanged: requestPaint()
                    onHeightChanged: requestPaint()
                    onCanvasSizeChanged: requestPaint()
                    onVisibleChanged: requestPaint()
                    onPaint: {
                        var ctx = getContext("2d")
                        if (!ctx || width < 1)
                            return
                        ctx.setTransform(1, 0, 0, 1, 0, 0)
                        ctx.clearRect(0, 0, Math.max(width, canvasSize.width), Math.max(height, canvasSize.height))
                        ctx.save()
                        var stroke = 1.2
                        var nubW = 1.7
                        var nubH = 3.15
                        var x = 0.95
                        var y = 0.95
                        var bw = width - nubW - 1.2 - x
                        var bh = height - y * 2
                        var radius = Math.min(2.35, bh / 2 - 0.4)

                        function traceRound(rx, ry, rw, rh, rr) {
                            var cap = Math.min(rr, rw / 2, rh / 2)
                            ctx.beginPath()
                            ctx.moveTo(rx + cap, ry)
                            ctx.arcTo(rx + rw, ry, rx + rw, ry + rh, cap)
                            ctx.arcTo(rx + rw, ry + rh, rx, ry + rh, cap)
                            ctx.arcTo(rx, ry + rh, rx, ry, cap)
                            ctx.arcTo(rx, ry, rx + rw, ry, cap)
                            ctx.closePath()
                        }

                        ctx.lineWidth = stroke
                        ctx.lineJoin = "round"
                        ctx.lineCap = "round"
                        ctx.strokeStyle = "#e6e6ee"
                        ctx.fillStyle = "#e6e6ee"
                        traceRound(x, y, bw, bh, radius)
                        ctx.stroke()

                        var nx = x + bw - 0.25
                        var ny = y + (bh - nubH) / 2
                        traceRound(nx, ny, nubW, nubH, nubH / 2)
                        ctx.fill()

                        var pct = Math.max(0, Math.min(100, batteryGlyph.level))
                        var pad = 1.45
                        var ix = x + pad
                        var iy = y + pad
                        var ih = bh - pad * 2
                        var iw = (bw - pad * 2) * (pct / 100)
                        if (iw > 0.7) {
                            ctx.fillStyle = pct < 10 ? "#ff5c4d" : (pct < 20 ? "#e8a23a" : "#e8e8ee")
                            traceRound(ix, iy, iw, ih, Math.min(1.15, ih / 2, iw / 2))
                            ctx.fill()
                        }

                        if (batteryGlyph.showBolt) {
                            var cx = x + bw * 0.48
                            var cy = height * 0.5
                            var s = height / 10.5
                            ctx.fillStyle = pct > 42 ? "#16181e" : "#ffe56a"
                            ctx.beginPath()
                            ctx.moveTo(cx + 1.05 * s, cy - 3.05 * s)
                            ctx.lineTo(cx - 1.45 * s, cy + 0.12 * s)
                            ctx.lineTo(cx - 0.12 * s, cy + 0.12 * s)
                            ctx.lineTo(cx - 0.72 * s, cy + 3.05 * s)
                            ctx.lineTo(cx + 1.55 * s, cy - 0.22 * s)
                            ctx.lineTo(cx + 0.18 * s, cy - 0.22 * s)
                            ctx.closePath()
                            ctx.fill()
                        }
                        ctx.restore()
                    }
                    Component.onCompleted: requestPaint()
                }

                Text {
                    id: batteryPercent
                    objectName: "batteryPercent"
                    anchors.left: batteryGlyph.right
                    anchors.leftMargin: 6 * root.u
                    anchors.verticalCenter: parent.verticalCenter
                    text: Math.max(0, root.chargePercent) + "%"
                    color: "#ececf2"
                    font.pixelSize: 12.5 * root.u
                    font.weight: Font.Medium
                }
            }

            Item {
                visible: batteryPill.visible
                width: 9 * root.u
                height: 1
            }

            Item {
                visible: batteryPill.visible
                width: 1
                height: 26 * root.u
                Rectangle {
                    anchors.centerIn: parent
                    width: 1
                    height: 14 * root.u
                    color: "#2effffff"
                }
            }

            Item {
                visible: batteryPill.visible
                width: 6 * root.u
                height: 1
            }

            Row {
                spacing: 2 * root.u

                Chip {
                    visible: root.canSuspend
                    text: qsTr("Sleep")
                    mark: "sleep"
                    quiet: true
                    onClicked: root.powerRequested("suspend")
                }
                Chip {
                    visible: root.canReboot
                    text: qsTr("Restart")
                    mark: "restart"
                    quiet: true
                    onClicked: root.powerRequested("reboot")
                }
                Chip {
                    visible: root.canPowerOff
                    text: qsTr("Shut down")
                    mark: "power"
                    quiet: true
                    onClicked: root.powerRequested("poweroff")
                }
            }

            Item {
                width: 4 * root.u
                height: 1
            }
        }
    }

    MouseArea {
        id: settingsScrim
        objectName: "settingsScrim"
        anchors.fill: parent
        z: 20
        enabled: root.settingsOpen
        visible: root.settingsOpen
        onClicked: root.closeSettings()
    }

    Rectangle {
        id: settingsMenu
        objectName: "settingsMenu"
        z: 30
        visible: root.settingsOpen
        anchors.right: settingsButton.right
        anchors.bottom: settingsButton.top
        anchors.bottomMargin: 12 * root.u
        width: 296 * root.u
        height: menuBody.implicitHeight + 28 * root.u
        radius: 20 * root.u
        color: "#d014161e"
        border.width: 1
        border.color: "#73ffffff"

        Column {
            id: menuBody
            anchors.left: parent.left
            anchors.right: parent.right
            anchors.top: parent.top
            anchors.margins: 14 * root.u
            spacing: 8 * root.u

            Text {
                visible: root.users.length > 0
                text: qsTr("Profiles")
                color: "#a4a4ae"
                font.pixelSize: 11 * root.u
                font.weight: Font.Medium
                font.capitalization: Font.AllUppercase
                font.letterSpacing: 1.1 * root.u
            }

            Column {
                visible: root.users.length > 0
                width: parent.width
                spacing: 6 * root.u

                Repeater {
                    model: root.users
                    delegate: Chip {
                        required property int index
                        required property var modelData
                        width: 268 * root.u
                        height: 36 * root.u
                        text: modelData.label || modelData.name
                        face: modelData.face || ""
                        active: modelData.name === root.userName
                        onClicked: {
                            root.chooseUser(index)
                            root.closeSettings()
                        }
                    }
                }
            }

            Rectangle {
                visible: root.users.length > 0 && root.sessions.length > 0
                width: parent.width
                height: 1
                color: "#33ffffff"
            }

            Text {
                visible: root.sessions.length > 0
                text: qsTr("Desktop")
                color: "#a4a4ae"
                font.pixelSize: 11 * root.u
                font.weight: Font.Medium
                font.capitalization: Font.AllUppercase
                font.letterSpacing: 1.1 * root.u
            }

            Column {
                visible: root.sessions.length > 0
                width: parent.width
                spacing: 6 * root.u

                Repeater {
                    model: root.sessions
                    delegate: Chip {
                        required property int index
                        required property var modelData
                        width: 268 * root.u
                        height: 36 * root.u
                        text: modelData.name
                        active: index === root.selectedSession
                        onClicked: {
                            root.sessionSelected(index)
                            root.closeSettings()
                        }
                    }
                }
            }
        }
    }

    Rectangle {
        id: settingsButton
        objectName: "settingsButton"
        z: 40
        anchors.right: parent.right
        anchors.bottom: parent.bottom
        anchors.margins: 28 * root.u
        width: 48 * root.u
        height: width
        radius: width / 2
        color: root.settingsOpen || gearHover.hovered ? "#3dffffff" : "#1cffffff"
        border.width: root.settingsOpen || activeFocus ? 1.5 : 1
        border.color: root.settingsOpen || activeFocus ? "#f4f4f6" : "#52ffffff"
        activeFocusOnTab: true

        Behavior on color {
            ColorAnimation { duration: 140 }
        }

        Accessible.role: Accessible.Button
        Accessible.name: qsTr("Settings")

        HoverHandler {
            id: gearHover
        }

        Canvas {
            anchors.centerIn: parent
            width: 18 * root.u
            height: width
            antialiasing: true
            onWidthChanged: requestPaint()
            onHeightChanged: requestPaint()
            onPaint: {
                var ctx = getContext("2d")
                if (!ctx)
                    return
                ctx.clearRect(0, 0, width, height)
                ctx.save()
                ctx.scale(width / 16, height / 16)
                ctx.fillStyle = "#f4f4f6"
                ctx.strokeStyle = "#f4f4f6"
                ctx.lineWidth = 1.35
                for (var i = 0; i < 8; ++i) {
                    var a = i * Math.PI / 4
                    ctx.beginPath()
                    ctx.save()
                    ctx.translate(8, 8)
                    ctx.rotate(a)
                    ctx.rect(-1.05, -7.05, 2.1, 2.35)
                    ctx.fill()
                    ctx.restore()
                }
                ctx.beginPath()
                ctx.arc(8, 8, 4.15, 0, Math.PI * 2)
                ctx.stroke()
                ctx.beginPath()
                ctx.arc(8, 8, 1.55, 0, Math.PI * 2)
                ctx.stroke()
                ctx.restore()
            }
            Component.onCompleted: requestPaint()
        }

        MouseArea {
            anchors.fill: parent
            hoverEnabled: true
            cursorShape: Qt.PointingHandCursor
            onClicked: root.settingsOpen = !root.settingsOpen
        }

        Keys.onReturnPressed: root.settingsOpen = !root.settingsOpen
        Keys.onEnterPressed: root.settingsOpen = !root.settingsOpen
        Keys.onSpacePressed: root.settingsOpen = !root.settingsOpen
    }

    component Avatar: Item {
        id: portrait

        property string label: ""
        property string face: ""
        property real unit: 1

        readonly property string initial: {
            var trimmed = label.trim()
            return trimmed.length === 0 ? "?" : trimmed.charAt(0).toUpperCase()
        }

        width: 96 * unit
        height: width

        Image {
            id: faceImage
            anchors.fill: parent
            visible: false
            asynchronous: true
            smooth: true
            fillMode: Image.PreserveAspectCrop
            source: portrait.face
            onStatusChanged: faceCanvas.requestPaint()
        }

        Canvas {
            id: faceCanvas
            anchors.fill: parent
            visible: faceImage.status === Image.Ready
            antialiasing: true
            onWidthChanged: requestPaint()
            onHeightChanged: requestPaint()
            onPaint: {
                if (faceImage.status !== Image.Ready)
                    return
                var ctx = getContext("2d")
                if (!ctx)
                    return
                var iw = faceImage.implicitWidth
                var ih = faceImage.implicitHeight
                if (iw < 1 || ih < 1)
                    return
                ctx.clearRect(0, 0, width, height)
                ctx.save()
                ctx.beginPath()
                ctx.arc(width / 2, height / 2, width / 2, 0, Math.PI * 2)
                ctx.clip()
                var scale = Math.max(width / iw, height / ih)
                var sw = width / scale
                var sh = height / scale
                ctx.drawImage(faceImage, (iw - sw) / 2, (ih - sh) / 2, sw, sh, 0, 0, width, height)
                ctx.restore()
            }
        }

        Rectangle {
            objectName: "avatarFallback"
            anchors.fill: parent
            radius: width / 2
            visible: faceImage.status !== Image.Ready
            color: "#59424e63"

            Text {
                objectName: "avatarMark"
                anchors.centerIn: parent
                text: portrait.initial
                color: "#ffffff"
                font.pixelSize: Math.round(portrait.height * 0.38)
                font.weight: Font.Medium
            }
        }

        Rectangle {
            anchors.fill: parent
            radius: width / 2
            color: "transparent"
            border.width: 1
            border.color: "#80ffffff"
        }
    }
}
