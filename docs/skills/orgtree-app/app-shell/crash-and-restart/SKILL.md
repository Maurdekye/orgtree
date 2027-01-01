---
name: orgtree-crash-and-restart
description: Recognize renderer crashes, backend restart notices, and the browser freeze log.
---

Up: [orgtree-app-shell](../SKILL.md)

# Crashes and restarts

A renderer exception can replace the app with Orgtree hit a problem and had to stop, its error message, and Reload. Native window controls remain available. The crash reporter attempts to retain the report locally and submit it to the local engine; the screen's appearance alone does not prove successful delivery. Reload retries the renderer and can discard unsaved form state.

After a backend restart, a notice offers Reload now and, when deferral is available, Keep working. Editable popouts or an existing deferred notice hold automatic reload so unsaved work can be considered. Other windows can reload automatically. Keeping work open does not prove that an interrupted operation completed; inspect its current state before repeating a write.

The `/debug/freezes` page is a separate diagnostic view of locally recorded browser observations. It shows frame gaps, long tasks, visibility/lifecycle events, tab identities, and optional heap readings, newest first. It reads the current browser profile's stored log; it does not run its own sampling loop. Refresh rereads, Copy JSON exports, and Clear removes those local records. Retention is bounded to 200 entries per tab, ten tabs, and seven days. A frame-gap record begins at 250ms.

These UI stalls differ from an agent frozen by provider usage limits. For agent lifecycle handling see `orgtree-halts-and-restarts` (orgtree-working › runtime). The [tray and windows](../tray-and-windows/SKILL.md) page locates the explicit engine restart action and local crash reports.

## Failed start after an update and missing-copy notice

When the desktop cannot start its engine (`Orgtree could not start its engine.`), it checks `<data>/pg/before-update` for a pre-update database copy recorded for the currently running version. When one exists, the startup error dialog shows the copy's date and adds **Go back to Orgtree \<version\>…** beside **OK**. Choosing it runs `orgtree-engine backup go-back --prepare` on the stopped database (changing nothing in use yet) and asks for confirmation (**Go back and quit** / **Cancel**), warning if the built-in mail hub will stay off in that earlier version (versions older than 4.20.0). Confirming puts the earlier database back (keeping only the newest replaced database in `pg/replaced` for 30 days), opens that release's download page so the user can reinstall it before opening Orgtree again, and quits. If going back fails here, an error dialog reports "The database was not changed." with the reason; if it fails during a quit triggered from **App settings > Backups > Go back…**, the error dialog reports "Orgtree did not go back. The database was not changed." and warns not to install the earlier version yet. Either way, do not install the earlier version until going back succeeds.

If an update with database migrations could not save a pre-update copy (for example, insufficient free disk space), the update still proceeds and local desktop windows display a one-time notice banner explaining why, stating that going back to the earlier version is unavailable, and offering **Open Backups** (opens **App settings > Backups**) and **Dismiss**. Either button marks the notice seen (the warning remains visible under **App settings > Backups > Before an update**). Remote-organization windows do not show this banner. See [orgtree-app-backups](../../app-settings/app-backups/SKILL.md).

## See also

- [orgtree-app-developer](../../app-settings/app-developer/SKILL.md)
- [orgtree-app-backups](../../app-settings/app-backups/SKILL.md)
