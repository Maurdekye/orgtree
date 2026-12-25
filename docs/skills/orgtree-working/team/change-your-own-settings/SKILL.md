---
name: orgtree-change-your-own-settings
description: Change your own account, effort or model as a top-level agent, through a temporary superior that makes the change and steps back.
---
Up: [orgtree-team](../SKILL.md)

# Change your own settings as a top-level agent

Only a superior can change your account, model, effort or charter; on yourself, [orgtree_retool](../tool-retool/SKILL.md) changes only the team charter. A top-level agent has no superior except the user. It can hire one for a moment: the new superior changes you, puts you back on top, and you retire it.

**Use it only for a change the user asked for or allowed, or that standing rules permit.** Never use it to get around something the user decided. If you have a superior, ask it instead.

## Steps

Before you start, tell the user what you are doing: until you are back on top you may not be able to write to them.

1. **Hire a superior above yourself.** It needs no skill, so take the cheapest enabled tier, on an account with room. `index` is your own position among the top-level nodes, from 0. Leave out folders, tools, visibility and permission mode: it inherits yours.

   ```json
   {"name":"account-helper","tier":"haiku","grant":0,"index":0,"hire_type":"superior","account":"primary","charter":"Temporary superior. Do only what your first message says.","kickoff":"1. Call orgtree_retool {\"node\":\"lead\",\"account\":\"claude-2\"}. 2. While the answer has \"queued\": true, @lead's turn is still running: wait a few seconds and make the same call again. 3. Only when an answer comes without it, call orgtree_self_subjugate {\"target\":\"lead\"}. 4. Mail @lead: done, retire me. If a call is refused, mail @lead the exact text and stop."}
   ```

2. **End your turn at once.** An account or model change waits until your turn ends.
3. **It makes the change, checks it and steps back** with [orgtree_self_subjugate](../tool-self-subjugate/SKILL.md). You are top-level again, with your team and credits, and it is your report.
4. **Its mail wakes you.** Check the change, then [retire](../tool-retire/SKILL.md) it: `{"node":"account-helper"}`. Its seat's credits are free again.

> [!WARNING]
> The superior must not step back while the change is still queued. A queued change is made in its name when your turn ends. By then it is no longer your superior, so the change is dropped.

## For another model

The superior calls [orgtree_switch_model](../tool-switch-model/SKILL.md) instead. Two things differ:

- **A dearer model:** the superior pays the difference in seat price, and your own free credits don't count for it. Set `grant` in the hire to at least that difference. Without it the change is refused, sometimes only when it is asked for again after your turn.
- **Another account as well:** leave the account out here and change it afterwards, with `orgtree_retool` as above. A repeated call would refuse the account or lose it. Only when the model is another provider's and that provider's own login can't be used here, name the account in every call. The refusal "to change just the account within a tier" then means that the change has applied.

```json
{"name":"model-helper","tier":"haiku","grant":2,"index":0,"hire_type":"superior","account":"primary","charter":"Temporary superior. Do only what your first message says.","kickoff":"1. Call orgtree_switch_model {\"node\":\"lead\",\"tier\":\"opus\"}. 2. While the answer has \"queued\": true, @lead's turn is still running: wait a few seconds and call orgtree_switch_model {\"node\":\"lead\",\"tier\":\"opus\"} again. 3. When an answer comes without it (\"unchanged\": true is fine), call orgtree_self_subjugate {\"target\":\"lead\"}. 4. Mail @lead: done, retire me. If a call is refused, mail @lead the exact text and stop."}
```

This assumes `opus` costs at most 2 credits more than your model; [list tiers](../tool-list-tiers/SKILL.md) has the prices.

## Credits

Your own free credits pay the superior's seat. If the hire is refused with "insufficient credits", take a cheaper tier, [retire](../tool-retire/SKILL.md) finished reports, or take unused credits back with [reallocate](../tool-reallocate/SKILL.md). You get the credits back when you retire it. See [credits](../credits/SKILL.md).

## What it can and can't change

- **It can change** what a superior can: account and account fallback, effort, fast mode, model version and charter with `orgtree_retool`, and the model with [orgtree_switch_model](../tool-switch-model/SKILL.md). These stay when you are back on top (since 4.18.0; earlier versions gave you the superior's effort, model version and similar settings when it stepped back).
- **It can't give you more rights.** It inherits your folders, tools, visibility and permission mode, and nobody grants more than they hold. It has no credits to add either. Ask the user with [request scope](../../user/tool-request-scope/SKILL.md) or [request credits](../../user/tool-request-credits/SKILL.md).
- **Accounts keep their rules.** The organization must allow the account, and it must be signed in and able to run your model. See [account lanes](../../accounts/account-lanes/SKILL.md).
- **It costs cache.** A new account starts a new prompt cache, so your next turn reads the whole conversation at full price. A model of another provider starts a fresh session: you go on with a summary instead of the whole conversation. See [cache continuity](../../accounts/cache-continuity/SKILL.md).

## While you are below it

- **The user:** you can write to them only if you hold a user audience of your own. Otherwise mail to the user is refused, and your questions go to the superior as mail.
- **The org mailbox:** if you hold it, you keep it. If nobody holds it, you can't write outside, and outside mail that arrives now can make the superior the holder. Once you have retired it, outside mail comes to a top-level agent again; look in the org mailbox for anything that came in between.
- **The superior is in charge.** You can't retire it, move yourself or take your place back.

## If it stops halfway

- **Its account is at a limit:** it goes on when the limit resets, if the organization resumes frozen agents automatically.
- **A call was refused, or it forgot a step:** mail it what to do. It is your superior, so you can always write to it.
- **The change isn't possible:** tell it to call `orgtree_self_subjugate` with your name as `target`. Then retire it.
- **It doesn't start, or can't go on:** only the user can undo it. They move you to the top level first and then retire the superior. The order matters: retiring a superior also retires everyone below it, including you.

## See also

- [orgtree-tool-hire](../tool-hire/SKILL.md)
- [orgtree-team-shape](../team-shape/SKILL.md)
