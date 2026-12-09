---
name: orgtree-quick-chat
description: Hire and start a new agent through Quick chat and its model, effort, superior, and attachment controls.
---

Up: [orgtree-app-shell](../SKILL.md)

# Quick chat

New agents follow App settings > Display > Desk > **New hires go**: End
(default), Start or Centre among their superior's live direct children. Centre
goes just after the middle, counting agents and projects. This app-wide choice
is separate from the remembered model, effort and superior below.

Quick chat creates a new agent from the message and focuses its desk unless
App settings > Display > Desk > **Open desk after manual hire** is Off (On by
default). Off keeps the current view while still hiring, sending the kickoff
and clearing the successful message. It does not send to an existing agent.
The name preview comes from the message's words; this hire supplies no charter.
Enter submits the single-line field, excluding IME composition. Shift+Enter
does not submit or insert a newline.

Use the model control to choose an offered model, the effort control to choose an explicit effort or the organization default, and the superior picker to choose top level or a live agent/project. The files control lists attachments and allows removal; drag/drop and pasted files also add attachments. With no offered model, sending reports that problem.

Each choice uses this organization's last manual selection first, then its template defaults. Model and effort can additionally fall back to the last choice elsewhere. A superior cannot carry across organizations. Room-first default selection applies only when no tier is remembered: Quick chat then prefers offered models with room (including OpenAI/Codex extra credits) in the order Opus, Sol, Wonder, then the first offered model with room, falling back to the full offered list (including at-limit models) only when every offered model is at its limit. When a tier is remembered, Quick chat keeps it if it is offered (even at its limit); if a remembered tier is unavailable or hidden as legacy, Quick chat falls back across the full offered list in the order Opus, Sol, Wonder, then the first offered model (not room-first), while retaining the unavailable remembered tier in memory until a manual choice or non-hidden hire replaces it. Eligibility uses the hire picker's configured providers and compatible signed-in accounts, and checks the selected superior's credits, normal hire cascade and top-level grant cap. Accounts at 100% no longer hide or disable a model: for each offered model, Quick chat uses an eligible configured organization default with room first, else an eligible non-key login (native/subscription or OpenRouter key) with room; when none has room, it still offers the model and picks the soonest-resetting limited non-key login, or—when that at-limit subscription/native path has no choice—an eligible configured organization default (including a configured metered API key) at its limit. In every at-limit case, Quick chat flags the model button and picker chip with a limit warning naming the account ID, window, percentage and local reset time (hiring still proceeds and the new seat waits if refused). An unconfigured metered non-OpenRouter API key is never auto-picked, so a model backed only by one is omitted because Quick chat has no account form. The chosen compatible account is carried into the hire. Without an explicit effort choice, the model follows default effort; remembered/manual effort remains independent of model fallback, and unsupported levels inherit at hire. An unavailable remembered superior falls back to top level.

The selected top-level superior and its option row share the switchboard eye to the left of “top level”, with the same size, colour and spacing. Agent superiors keep their model cards.

Project superiors use their folder identity. Quick chat makes the new agent able to answer the user: when its placement is not already top level through project containers, the hire grants a user audience before its first turn.

Without attachments, the kickoff accompanies the hire. With attachments, the agent is hired first, files upload, and the kickoff is then sent with successfully uploaded paths. A later upload or message failure can leave the agent hired; inspect the reported partial outcome before trying again.

When the bar becomes narrow, model, superior, effort and attachment controls move into one hire-options dropdown, preserving a usable text field. Its pickers open alongside it and return to it when closed; choosing files does not dismiss the options. Widening restores the inline controls.

App Display settings choose whether this control appears at the top or bottom. In Attention view it is presented as New chat; the same new-agent behavior applies.

## See also

Canvas ticket and presentation menus offer Mention/Reply while Quick chat is
live, unless a nearer desk or mail reply box owns the link. Mention inserts
the reference; Reply shows a removable target above the box. Sending a staged
reply hires the new agent first, then sends the message with that object's
identity as its first mail. Choosing Mention/Reply does not hire or send.
Escape cancels the target. Standalone galleries/dockets do not use this footer.

- [orgtree-app-display-input-and-startup](../../app-settings/app-display-input-and-startup/SKILL.md)
