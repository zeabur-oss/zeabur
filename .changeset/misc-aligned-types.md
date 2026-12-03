---
default: patch
---

# system-upgrade-controller, Falco and notification channels are read through typed kinds

Zeabur now reads system-upgrade-controller plans, Falco's policy reports and VictoriaMetrics `VMAlertmanagerConfig` objects through small types that are checked against the CRDs of the releases the catalogue installs, as it does for Zeabur Builder. A plan that does not read is left out of the upgrade assessment and shown as unreadable, a report that does not read is named in `unread` and the other reports still show, and a notification channel that does not read is named in the new `unread` of the notification channels. Before, a single such object made the whole answer fail or was read with default values. The notification pages list those channels and no longer show a healthy verdict while one cannot be read.
