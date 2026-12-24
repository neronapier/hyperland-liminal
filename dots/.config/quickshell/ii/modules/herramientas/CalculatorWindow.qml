pragma ComponentBehavior: Bound
import QtQuick
import QtQuick.Controls
import QtQuick.Layouts
import Quickshell
import qs.modules.common
import qs.modules.common.widgets
import qs.modules.settings.system
import qs.services

/** The sum is written above, with the keys or the keyboard, and its result is seen while writing. */
ToolWindow {
    id: root
    title: Translation.tr("Calculator")
    width: 360
    height: 580
    minimumWidth: 300
    minimumHeight: 440

    readonly property bool wide: root.width > 620
    property bool functions: false
    property bool degrees: true
    readonly property string mark: Qt.locale().decimalPoint
    property string result
    property string problem
    /** What is on the screen is the result of the last sum: a number starts another one. */
    property bool solved: false
    property var past: []

    // ---- the sum

    function local(number: string): string {
        return number.replace(".", root.mark).replace("-", "−").replace("E−", "E-");
    }
    /** With the thousands apart, only to read it. */
    function spaced(number: string): string {
        const m = root.local(number).match(/^(−?)(\d+)(.*)$/);
        return m ? m[1] + (m[2].length > 4 ? m[2].replace(/\B(?=(\d{3})+$)/g, "\u202f") : m[2]) + m[3] : number;
    }
    SystemCommand {
        id: live
        onDone: text => {
            root.result = `${text}`;
            root.problem = "";
        }
        // While writing, an unfinished sum is not a mistake
        onFailed: root.result = ""
    }
    SystemCommand {
        id: final
        onDone: text => {
            const said = `${text}`;
            root.past = [{ sum: input.text, result: said }, ...root.past.filter(p => p.sum !== input.text)].slice(0, 100);
            input.text = root.local(said);
            input.cursorPosition = input.text.length;
            root.solved = true;
            root.result = "";
        }
        onFailed: error => root.problem = root.sentence(error)
    }
    function args(): var {
        return ["liminal", "calc", "--strict", ...(root.degrees ? ["--degrees"] : []), "--", input.text];
    }
    Timer {
        id: typing
        interval: 90
        onTriggered: if (/[^\d.,\s]/.test(input.text)) live.ask(root.args());
    }
    onDegreesChanged: typing.restart()

    function changed() {
        root.solved = false;
        root.problem = "";
        if (!/[^\d.,\s]/.test(input.text)) root.result = "";
        typing.restart();
    }
    function solve() {
        typing.stop();
        if (input.text.trim() !== "" && !root.solved && !final.busy) final.ask(root.args());
    }
    function clear() {
        input.text = "";
        root.changed();
    }
    function write(text: string) {
        if (root.solved && /^[\d(√πa-z]/.test(text)) input.text = "";
        input.insert(input.cursorPosition, text);
        root.changed();
        input.forceActiveFocus();
    }
    function press(key: string) {
        switch (key) {
        case "=": return root.solve();
        case "AC": return root.clear();
        case "⌫":
            if (input.selectedText !== "") input.remove(input.selectionStart, input.selectionEnd);
            else input.remove(input.cursorPosition - 1, input.cursorPosition);
            return root.changed();
        case "( )": {
            const before = input.text.slice(0, input.cursorPosition);
            const open = (before.match(/\(/g) ?? []).length - (before.match(/\)/g) ?? []).length;
            return root.write(open > 0 && /[\d)π!%²]$/.test(before) ? ")" : "(");
        }
        case "sin": case "cos": case "tan": case "ln": return root.write(`${key}(`);
        case "log": return root.write("log10(");
        case "√": return root.write("√(");
        case "x²": return root.write("²");
        case "xʸ": return root.write("^");
        case "n!": return root.write("!");
        case "|x|": return root.write("abs(");
        case "1/x":
            input.text = `1÷(${input.text})`;
            return root.changed();
        }
        root.write(key);
    }

    actions: [
        SettingButton {
            symbol: "function"
            tip: root.functions ? Translation.tr("Fewer keys") : Translation.tr("More keys")
            colBackground: root.functions ? Appearance.colors.colSecondaryContainer : "transparent"
            onClicked: root.functions = !root.functions
        },
        SettingButton {
            visible: !root.wide
            symbol: "history"
            enabled: root.past.length > 0
            tip: Translation.tr("Previous sums")
            onClicked: root.pastShown = !root.pastShown
        }
    ]
    property bool pastShown: false

    component Key: RippleButton {
        id: key
        property string kind: /^[\d.,]$/.test(key.buttonText) ? "number" : key.buttonText === "=" ? "main" : "sign"
        Layout.fillWidth: true
        Layout.fillHeight: true
        Layout.preferredWidth: 1
        Layout.preferredHeight: 1
        focusPolicy: Qt.NoFocus
        buttonRadius: Math.min(height / 2, key.down ? 14 : 22)
        colBackground: key.kind === "main" ? Appearance.colors.colPrimary : key.kind === "number" ? Appearance.m3colors.m3surfaceContainerHigh : key.kind === "small" ? "transparent" : Appearance.colors.colSecondaryContainer
        colBackgroundHover: key.kind === "main" ? Appearance.colors.colPrimaryHover : key.kind === "number" || key.kind === "small" ? Appearance.m3colors.m3surfaceContainerHighest : Appearance.colors.colSecondaryContainerHover
        colRipple: key.kind === "main" ? Appearance.colors.colPrimaryActive : key.kind === "number" ? Appearance.colors.colLayer3Active : Appearance.colors.colSecondaryContainerActive
        onClicked: root.press(key.buttonText)
        contentItem: Item {
            StyledText {
                anchors.centerIn: parent
                visible: key.buttonText !== "⌫"
                text: key.buttonText
                font.pixelSize: key.kind === "small" ? Appearance.font.pixelSize.normal : Appearance.font.pixelSize.huge
                color: key.kind === "main" ? Appearance.colors.colOnPrimary : key.kind === "sign" ? Appearance.colors.colOnSecondaryContainer : Appearance.colors.colOnSurface
            }
            MaterialSymbol {
                anchors.centerIn: parent
                visible: key.buttonText === "⌫"
                text: "backspace"
                iconSize: Appearance.font.pixelSize.huge
                color: Appearance.colors.colOnSecondaryContainer
            }
        }
        Accessible.name: ({ "⌫": Translation.tr("Delete"), "AC": Translation.tr("Clear") })[key.buttonText] ?? key.buttonText
    }

    RowLayout {
        // Sums and their keys go from left to right in every language
        LayoutMirroring.enabled: false
        LayoutMirroring.childrenInherit: true
        anchors { fill: parent; margins: 14; topMargin: 0 }
        spacing: 14

        ColumnLayout {
            Layout.fillWidth: true
            Layout.fillHeight: true
            spacing: 8

            ColumnLayout {
                Layout.fillWidth: true
                Layout.leftMargin: 6
                Layout.rightMargin: 6
                spacing: 0
                TextField {
                    id: input
                    Layout.fillWidth: true
                    Layout.preferredHeight: 62
                    focus: true
                    implicitWidth: 0 // The letter depends on the width
                    background: null
                    horizontalAlignment: TextInput.AlignRight
                    verticalAlignment: TextInput.AlignVCenter
                    padding: 0
                    placeholderText: "0"
                    placeholderTextColor: Appearance.colors.colOnSurfaceVariant
                    color: Appearance.colors.colOnSurface
                    selectionColor: Appearance.colors.colPrimary
                    selectedTextColor: Appearance.colors.colOnPrimary
                    font {
                        family: Appearance.font.family.main
                        variableAxes: Appearance.font.variableAxes.main
                        // The whole sum is seen while it is possible
                        pixelSize: Math.round(Math.max(22, Math.min(44, input.width / Math.max(1, input.text.length) * 1.75)))
                    }
                    Accessible.name: Translation.tr("Sum")
                    onTextEdited: {
                        const at = cursorPosition;
                        // A number after a result starts another sum
                        const last = text.charAt(at - 1);
                        if (root.solved && at === text.length && /[\d(]/.test(last) && text.length > 1) text = last;
                        else text = text.replace(/\*/g, "×").replace(/\//g, "÷").replace(/-/g, "−").replace(/E−/g, "E-");
                        cursorPosition = Math.min(at, text.length);
                        root.changed();
                    }
                    onAccepted: root.solve()
                    Keys.onPressed: event => {
                        if (event.key === Qt.Key_Equal) root.solve();
                        else if (event.key === Qt.Key_Escape) text === "" ? root.close() : root.clear();
                        // The key of the number pad writes the mark of the language
                        else if ((event.key === Qt.Key_Period || event.key === Qt.Key_Comma) && event.modifiers & Qt.KeypadModifier) root.write(root.mark);
                        else return;
                        event.accepted = true;
                    }
                }
                StyledText {
                    Layout.fillWidth: true
                    Layout.preferredHeight: 30
                    horizontalAlignment: Text.AlignRight
                    text: root.problem !== "" ? root.problem : root.solved ? (root.past[0]?.sum ?? "") + " =" : root.result !== "" ? `= ${root.spaced(root.result)}` : ""
                    textFormat: Text.PlainText
                    elide: Text.ElideLeft
                    font.pixelSize: Appearance.font.pixelSize.larger
                    color: root.problem !== "" ? Appearance.colors.colError : Appearance.colors.colOnSurfaceVariant
                    Accessible.role: Accessible.StaticText
                    Accessible.name: text
                }
            }

            GridLayout {
                visible: root.functions
                Layout.fillWidth: true
                Layout.preferredHeight: 108
                Layout.maximumHeight: 108
                columns: 6
                rowSpacing: 4
                columnSpacing: 4
                Repeater {
                    model: ["sin", "cos", "tan", "√", "x²", "xʸ", "ln", "log", "π", "n!", "|x|", "1/x"]
                    Key {
                        required property string modelData
                        buttonText: modelData
                        kind: "small"
                    }
                }
                Key {
                    Layout.columnSpan: 6
                    kind: "small"
                    buttonText: root.degrees ? Translation.tr("Angles in degrees") : Translation.tr("Angles in radians")
                    onClicked: root.degrees = !root.degrees
                }
            }
            GridLayout {
                Layout.fillWidth: true
                Layout.fillHeight: true
                visible: !root.pastShown || root.wide
                columns: 4
                rowSpacing: 7
                columnSpacing: 7
                Repeater {
                    model: ["AC", "( )", "%", "÷", "7", "8", "9", "×", "4", "5", "6", "−", "1", "2", "3", "+", "0", root.mark, "⌫", "="]
                    Key {
                        required property string modelData
                        buttonText: modelData
                    }
                }
            }
            Loader {
                Layout.fillWidth: true
                Layout.fillHeight: true
                active: root.pastShown && !root.wide
                visible: active
                sourceComponent: pastList
            }
        }
        Loader {
            Layout.preferredWidth: 240
            Layout.fillHeight: true
            active: root.wide
            visible: active
            sourceComponent: pastList
        }
    }

    Component {
        id: pastList
        Rectangle {
            radius: Appearance.rounding.normal
            color: Appearance.m3colors.m3surfaceContainerLow
            StyledText {
                anchors.centerIn: parent
                width: parent.width - 40
                visible: root.past.length === 0
                horizontalAlignment: Text.AlignHCenter
                wrapMode: Text.Wrap
                text: Translation.tr("The sums you solve will stay here until you close the window")
                color: Appearance.colors.colOnSurfaceVariant
            }
            StyledListView {
                anchors { fill: parent; margins: 6 }
                clip: true
                popin: false
                model: ScriptModel { values: root.past }
                delegate: RippleButton {
                    id: line
                    required property var modelData
                    width: ListView.view.width
                    implicitHeight: 58
                    buttonRadius: Appearance.rounding.small
                    colBackground: "transparent"
                    colBackgroundHover: Appearance.colors.colLayer3Hover
                    Accessible.name: `${modelData.sum} = ${root.spaced(modelData.result)}`
                    onClicked: {
                        root.pastShown = false;
                        root.solved = false;
                        root.write(root.local(line.modelData.result));
                    }
                    contentItem: Item {
                        ColumnLayout {
                            anchors { fill: parent; leftMargin: 10; rightMargin: 10; topMargin: 6; bottomMargin: 6 }
                            spacing: 0
                            StyledText {
                                Layout.fillWidth: true
                                horizontalAlignment: Text.AlignRight
                                elide: Text.ElideLeft
                                text: line.modelData.sum
                                textFormat: Text.PlainText
                                font.pixelSize: Appearance.font.pixelSize.smallie
                                color: Appearance.colors.colOnSurfaceVariant
                            }
                            StyledText {
                                Layout.fillWidth: true
                                horizontalAlignment: Text.AlignRight
                                elide: Text.ElideLeft
                                text: root.spaced(line.modelData.result)
                                font.pixelSize: Appearance.font.pixelSize.larger
                                color: Appearance.colors.colOnSurface
                            }
                        }
                    }
                }
            }
        }
    }
}
