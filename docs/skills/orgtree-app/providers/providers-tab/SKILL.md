---
name: orgtree-providers-tab
description: Explain provider installation, sign-in status, enablement and the legacy-model display setting.
---
Up: [orgtree-providers](../SKILL.md)

# Providers tab

App settings → Providers groups Claude/Claude Code, ChatGPT/Codex, Gemini/Antigravity, Muse/Muse Code, plus OpenRouter and Language model server. Each native row shows installation/connection status and any reported version, identity, sign-in kind/source, path, reason and tier seats. “Installed” is executable discovery, not sign-in or model entitlement.

## Enabled

The app-wide provider Enabled control uses the provider-enabled endpoint and defaults on when no value is saved. It controls whether the lane is offered for hiring; runtime eligibility also checks it. Turning it off can prevent future turns on that lane. This is separate from individual account Active and org account allowlists.

There is no UAC/app restart built into this provider toggle. It can change which tasks/accounts are eligible; suggest it only when the user intends to enable/disable that provider. Agents explain these controls and do not operate them themselves.

## Sign-in and Refresh

Refresh immediately requests a new engine discovery/sign-in check instead of just reading the five-minute periodic snapshot. It uses the same checks as periodic discovery, with one check in flight; overlapping calls and repeated clicks within two seconds of completion reuse that result. The previous result stays visible while loading; a status error is not proof credentials disappeared. A missing executable offers its official download guidance.

Available native sign-in controls use the desktop bridge: Claude can request a pasted verification code; Codex uses its browser flow. Antigravity/Muse open a terminal, then tell the user to sign in there and refresh. “Terminal opened” does not verify success. A browser-only client has no native sign-in bridge. Registered-account sign-in targets that row's profile; see [accounts registry](../accounts-registry/SKILL.md).

The default Codex account also offers **Sign in** (or **Sign in again** when connected), using Codex's existing browser flow and default profile. Post-login verification refreshes that provider's status without probing unrelated providers. The button does not sign in by itself: the user completes the provider's browser authorization.

For agent tool parity, `orgtree_list_tiers` with `refresh: true` requests the same bounded provider discovery; it needs inspection and runtime permission and still returns tier/seat information. This differs from `orgtree_usage` account usage refresh. Sign-in reuses the existing desktop/CLI login action rather than granting an agent new authentication authority; an agent should ask the user to complete the browser flow.

Do not paste secrets into chat or treat provider Refresh as a model inference test. Consult the actual discovery result when a tier is unavailable.

An unavailable authentication probe is distinct from a confirmed signed-out
reply. On Antigravity, network, DNS, certificate and upstream verification
errors count as temporarily unreachable rather than signed out and do not hold
the account; if an unexpected non-prompt reply previously held the account,
clicking **Refresh** (on the Google account row or Providers Refresh) runs one
read-only `agy login --status` check, while an actual sign-in prompt stays held
until a new sign-in changes the stored credential. Keep its actual reason;
repeated Refresh is not evidence that an account lost credentials. Known
signed-out model choices can remain visible in a draft preview so the user can
choose before signing in, but creating/running a seat still passes engine
eligibility checks. Hire, desk and settings model menus share org account
restrictions and installed-harness eligibility; an eligible profile can differ
from the ambient account. Verified at `2ec8c0e`: `providers/mod.rs`,
`providers/agy_auth.rs`, `canvas/staffingoptions.ts`, `canvas/shared.ts` and
`canvas/modals.tsx`.

## Legacy models

**App settings > Runtime > Show legacy models** is a renderer localStorage preference `orgtree-show-legacy-models`, default off. The control is in Runtime, not Providers. It covers Gemini Pro, Gemini 3.8 Flash and, since Gemini Helium took its place in 4.15.0, Gemini Hydrogen; what follows about Gemini Pro holds for those too (`flash · legacy`). Off, Gemini Pro is left out of every hire and model chooser. On, it comes back marked legacy: as `pro · legacy` in the canvas agent and project menus' hire submenus, as a dashed hire token whose tooltip ends in `· legacy`, and in the tooltip of its agent Model tab option. The Providers model-tier list and the docket **Staff…** menu never list Gemini Pro: the engine leaves legacy tiers out of both. Existing agents on Gemini Pro retain their model and remain visible either way. It does not buy entitlement, change runtime credentials, restart the app or alter a model's price.

Gemini 4 Argon and Gemini 4 Carbon are legacy models: they show only with this setting on, marked legacy. The toggle label reflects the active opt-in legacy models (shipped defaults: **Show legacy models (Gemini Pro, Gemini Flash, Gemini Argon, Gemini Carbon, Gemini Hydrogen)**). A legacy model whose provider is not signed in or not enabled is hidden from the hire tokens, not greyed, even with this setting on. If a Google account lists none of the current Gemini models, none are offered for hiring until **Show legacy models** is turned on.

## Local model catalog (`model-catalog.json`)

Operators can extend Orgtree's built-in 24-tier catalog with new tiers, new model versions, or updated metadata/colors/effort/legacy rules by placing an additive JSON overlay at `<data_root>/model-catalog.json` and restarting Orgtree. OpenRouter (`or-*`) and Language model server (`ls-*`) models stay in their own separate registries. If `model-catalog.json` fails atomic validation at startup, Orgtree keeps the shipped defaults active and shows the exact field errors in an alert banner at the top of **App settings → Providers**. Existing seats whose custom tier or pinned version disappeared refuse to start with an unavailable error rather than silently launching another model.

Suggest enabling it only to expose a deliberately requested legacy choice. The account and catalog must still offer that choice.

Terra left this setting in 4.4.6 (user 2026-10-26): it is a current Codex tier again, offered without the toggle and never marked legacy. New Terra seats run GPT-6.1 Terra (`gpt-6.1-terra`, Codex CLI 0.159.0 or later); `5.6` remains a pinnable older version. Terra agents hired before 4.4.6 move to GPT-6.1 Terra on their next turn; where their login lacks the model, or Codex CLI is older than 0.159.0, pin them to 5.6 in the agent's Model settings tab (**Model version**). New Terra seats cost 1 credit, by the input-price seat rule; Terra agents hired before 4.4.6 keep their 2-credit seat until rehired. Agents hire it with tier `terra` and an optional `model_version` of `6.1` or `5.6` (`orgtree_hire`, `orgtree_staff`); `orgtree_list_tiers` lists it. The signed-in account must still offer the model.

## See also

- [orgtree-accounts-registry](../accounts-registry/SKILL.md)

Gemini Titanium (T, seat 4 as an estimate) appears while the default or an enabled registered Antigravity account's model list names a Gemini Titanium model, with the effort levels that list shows; the chosen login itself must list it when placing or switching (4.13.0).

Gemini Helium (E, seat 1, right after Hydrogen) appears while the default or an enabled registered Antigravity account's model list reports `gemini-helium`, with low, medium, high and xhigh like Hydrogen; the chosen login itself must list it when placing or switching (4.14.0). From 4.15.0 it takes the place of Hydrogen, now legacy.

Gemini Neon is prepared speculatively ahead of provider availability. Like Krypton,
it appears after the default or an enabled registered Antigravity account's model list reports `gemini-4-neon`, and the chosen login itself must list it when placing or switching. Its N
tier costs 3 credits (the user's ruling, 2026-11-25) and offers low, medium, high and xhigh like
Hydrogen. See the Runtime legacy-model rules above.

Claude Mythos is listed under Claude only while a signed-in Claude account provides it
(from 4.6.5). Orgtree takes that from the model list the account's own Claude Code
reports when an agent starts on it. Without that, Mythos is hidden everywhere. See
[Claude Code](../../harnesses/harness-claude-code/SKILL.md).
