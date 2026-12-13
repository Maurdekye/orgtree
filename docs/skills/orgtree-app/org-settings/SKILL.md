---
name: orgtree-org-settings
description: Find the controls and effects of one organization's settings.
---

Up: [orgtree-app](../SKILL.md)

# Organization settings

Open **Org settings** from the organization's header. These controls apply to
one organization. Agents explain the controls and suggest changes; the user
changes settings. For machine-wide defaults, use
[orgtree-app-default-org-settings](../app-settings/app-default-org-settings/SKILL.md).

The search box at the top searches every tab of Org settings, as in [App settings](../app-settings/SKILL.md#search). The first search loads the tabs not opened yet (their reads only); History holds no settings and stays unloaded until opened.

The tabs are General (called Basic before 4.5.11; settings search still finds it by that name), Hire defaults, Policies, Connections, Autonomy, Accounts and History. The former `orgtype` tab is
not rendered. Connections is documented in
[orgtree-org-connections](../mailhub/org-connections/SKILL.md).

## Settings

- [orgtree-org-basic](org-basic/SKILL.md): General: org logo, credit caps and grants, compaction threshold, default effort; automatic saving and the charter exception.
- [orgtree-org-charter-md](org-charter-md/SKILL.md): General > org.md: the org charter every agent receives; saving restarts agents.
- [orgtree-org-templates](org-templates/SKILL.md): General > Save as template: what a template includes.
- [orgtree-org-hire-defaults-folders](org-hire-defaults-folders/SKILL.md): Hire defaults > Org folders, and retire all agents.
- [orgtree-org-hire-defaults-scope](org-hire-defaults-scope/SKILL.md): Hire defaults > visibility, file and command access, provider and account.
- [orgtree-org-hire-defaults-tools](org-hire-defaults-tools/SKILL.md): Hire defaults > native tools, Orgtree tool groups and MCP servers.
- [orgtree-org-policies-compaction](org-policies-compaction/SKILL.md): Policies > reset a session before a known-cold turn.
- [orgtree-org-policies-mailbox](org-policies-mailbox/SKILL.md): Connections > Normal, Do not disturb, Closed off mailbox and multiple holders.
- [orgtree-org-autonomy](org-autonomy/SKILL.md): Autonomy: headless mode, automatic account switching and auto-resume of frozen agents.
- [orgtree-org-accounts](org-accounts/SKILL.md): Accounts: which accounts this org may use.
- [orgtree-org-history](org-history/SKILL.md): History: the org's history browser (read-only; not undo).
- [orgtree-org-advanced](org-advanced/SKILL.md): The advanced org modal (legacy new-org form): General and Mail hub tabs.

## See also

- [orgtree-org-basic](org-basic/SKILL.md) for automatic saving and the charter exception.
- [orgtree-app-default-org-settings](../app-settings/app-default-org-settings/SKILL.md) for application defaults.
- [orgtree-org-connections](../mailhub/org-connections/SKILL.md) for identity and hub controls.
