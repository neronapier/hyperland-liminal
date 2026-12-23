import QtQuick
import Quickshell

import qs.modules.common
import qs.services

LazyLoader {
    property bool extraCondition: true
    active: Config.ready && Translation.ready && extraCondition
}
