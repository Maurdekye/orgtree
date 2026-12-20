# Orgtree 4.14.3

- **Hub reply routing:** Main-chat replies to outside contacts now prefer the mail hub where the quoted message arrived (when connected and listing the contact), and new hub threads without inbound history can prefer the contact's latest main-chat inbound hub, preventing delayed replies when only a secondary hub is reachable.
- **Descendant queued-mail controls:** Agents can now inspect, read without consuming, and cancel undelivered mail queued for any direct or indirect report via `orgtree_inbox` (`pending_list`, `pending_read`, and `pending_cancel`), with reporting-chain checks, outside-mailbox isolation, and content-free audit logs.
- **Ready-to-paste ticket references:** Docket results, staffing and hire responses, docket notices, and fresh-session handoffs now return the canonical `` `@ticket:<org>/<slug>` `` `ref` alongside the fixed slug so agents can copy exact links for long, colliding, or retitled tickets.
- **Codex resume tools and model switching:** Resuming a compacted or updated Codex thread now refreshes the rollout's effective tool snapshot even when the session header already matches, and `orgtree_switch_model` accepts an optional destination `account` on tier changes (including usage-limit frozen seats and inactive native logins).

This release bundles Mail hub 2.11.0.
