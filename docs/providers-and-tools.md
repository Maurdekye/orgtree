# Providers, models and tools

[Documentation](../README.md#documentation) · [Previous: Settings and usage](settings-and-usage.md) · [Next: Collaborating and Hubchat](collaborating.md)

Start here when one working provider is no longer enough, or when you want to choose accounts, connect your own inference server, or give agents more tools.

## Connect another provider

Open **App settings > Providers** to discover installed providers and use their setup or sign-in controls. You only need the providers you intend to use.

| Provider | Account / setup |
| --- | --- |
| Claude Code | Install and sign into [Claude Code](https://code.claude.com/docs/en/setup). |
| Codex | Install and sign into the [Codex CLI](https://developers.openai.com/codex/cli). |
| Antigravity | Install and sign into [Antigravity](https://antigravity.google/download). |
| Muse Code | Install and sign into [Muse Code](https://dev.meta.ai/docs/muse-code#install). |
| OpenRouter | Configure your OpenRouter API key and choose the models you want offered. |
| Language model servers | Connect a model server on your machine or network, using an installed Claude Code, Codex or OpenCode harness. See [setup below](#language-servers). |

For providers with secondary-account support, use the add-account button in that provider's header. Create a managed profile, or import an existing profile where that provider supports it, then use the account row to manage it or sign in again. Muse supports managed profiles and API keys, but not profile-folder import. Account usage belongs in the dedicated **Usage** window, opened from the **Orgtree** menu.

Orgtree does not include model access. Your provider's subscription, API charges and usage limits still apply. Availability depends on the provider, installed tools and signed-in account.

**Installed**, **signed in**, **active**, **allowed by this org** and **able to run this model now** are separate checks. The provider Enabled switch is app-wide; an account's Active switch is another gate; Organization settings > Accounts is a third. Turning one on does not bypass the others. A provider shows a **preview** tag in the account list while none of its accounts is signed in and able to hire; a signed-in added (registered) account is enough, for that tag, for hiring and for Quick chat's model choices. Hiring refuses for lack of an account only when no compatible account is signed in: if a signed-in account is currently at its usage limit, hiring stays enabled with a warning naming the account, window, percentage and local reset time, lets the new seat try its first turn, and freezes/resumes per the existing limit rules (also thawing automatically when a fresh usage read proves room, including OpenAI extra credits; a fresh, signed-in OpenAI account at 100% with positive or unlimited extra credits remains usable and shows its `credits` balance and `ok (extra credits)` state to agents). Quick chat follows the same rule: when no model is remembered it prefers offered models with room first (an unavailable remembered model falls back across the full offered list), and if every non-key login for a model is at its limit it still offers that model with a warning on its model control—picking the soonest-resetting limited non-key login, or an eligible configured organization default (including a configured metered key) when the at-limit subscription path has no choice; models that only an unconfigured metered non-OpenRouter API key can run stay omitted because Quick chat has no account chooser. Existing agents can remain visible on a model that is no longer offered for a new hire.

For older catalog choices, **App settings > Runtime > Show legacy models** controls visibility in hire/model menus: with it on, Gemini Pro appears there marked legacy. The Providers model list and the docket **Staff…** menu never list it. It starts off and is saved in the local desktop/browser profile. It does not change existing agents or create access to a model your account cannot use.

Gemini 4 Argon, Gemini 4 Carbon and, from 4.15.0, Gemini 4 Hydrogen are permanently legacy models, including on accounts that still offer them. They appear marked legacy only with **Show legacy models** enabled and are never a Quick chat default. Hire options hide a legacy model when its provider is signed out or disabled, even with **Show legacy models** enabled. A current model is shown greyed instead in that case. A model whose signed-in accounts are only at their usage limit stays offered (legacy models too, with **Show legacy models** on), with a warning naming the account and its reset. Gemini Flash and Gemini Pro are legacy too. If a Google account lists none of the current Gemini models, none are offered for hiring until **Show legacy models** is turned on.

**Gemini models through Antigravity.** Orgtree offers a conditional Gemini model (such as Neon, Titanium or Helium) when your default Antigravity login or an enabled registered profile includes it in its own model list, so a model prepared ahead of release (such as Gemini 4 Neon) appears by itself once Google makes it available to a signed-in login. Hiring, rehiring onto a different model, or switching models requires the chosen login itself to offer that model (a plain rehire without changing models still restores the seat on its saved login). Seat costs: Hydrogen 1 credit (a legacy model from 4.15.0, with Helium in its place; it shows an estimated spend marked "est.", and a turn the account cannot run fails with a plain reason), Krypton 2 (it replaced Gemini Barium; a seat saved under the old Barium name is no longer a known model, so switch it to Krypton), Neon 3, Carbon 4, Titanium 4 (an estimate: Gemini Titanium, from 4.13.0, is a restricted-access model; Orgtree offers it once an Antigravity login's list names any Gemini Titanium model, with exactly the effort levels that list shows, and its spend is marked "est."), Helium 1 (from 4.14.0: a light model like Hydrogen at Hydrogen's price, offered once an Antigravity login's list includes it). Effort: Helium, Neon and Hydrogen offer low, medium, high and xhigh (every Gemini model added from now on gets the same four), Krypton and Pro low and high, Carbon and Argon low, medium and high. The hire preview shows the current cost of any seat. When Antigravity's own context summary stalls, Orgtree retries the turn once in a fresh session, and an Antigravity context is reset at about 230,000 tokens, so a very long Antigravity turn may restart in a fresh session with a handoff.

Claude Mythos appears as a Claude model only while one of your signed-in Claude accounts provides it (from 4.6.5). Orgtree reads this from the model list that account's own Claude Code reports when an agent starts on it; an account without Mythos never shows it, and it is hidden again when the account signs out. It costs 8 credits, like Fable. After Orgtree restarts, Mythos shows once an agent has started on an account that has it. If your account gained Mythos after you signed in, sign in again (or run Claude Code on that account once) so its model list is current.

Terra is a current Codex choice again, beside Astra, Sol and Luna. New Terra agents run GPT-6.1 Terra, which needs Codex CLI 0.159.0 or later and an OpenAI account that offers the model; an agent pinned to Terra 5.6 keeps that version. Terra agents hired before 4.4.6 move to GPT-6.1 Terra on their next turn; where their login lacks the model, or Codex CLI is older than 0.159.0, pin them to 5.6 in the agent's **Model** settings tab (**Model version**). New Terra seats cost 1 credit; Terra agents hired before 4.4.6 keep their 2-credit seat until rehired.

Claude Opus and Sonnet offer 5.6 (`claude-opus-5-6`, `claude-sonnet-5-6`), their latest version from 4.14.4: new Opus and Sonnet agents, and every one without a pin, run 5.6 from their next start. Version 5.5 stays in each tier's version list for pinning.

Sol and Astra offer GPT-6.2 (`gpt-6.2-sol`, `gpt-6.2-astra`; Codex CLI 0.166.0 lists both). Every agent's model version is **latest** or **pinned** (from 4.6.3). A hire that doesn't pick a version, and every agent without a pin, runs its tier's newest version and moves to a newer one when a release adds it. An agent pinned to a version keeps it. Change it under **Model version** in the agent's **Model** settings tab; agents can use `model_version` with `orgtree_switch_model`, `orgtree_retool` or `orgtree_rehire`. 4.6.3 moves Sol, Astra and Fable agents that had no pin to 6.2 (Fable 5.2) once, and turns the 6.2 / 5.2 versions that 4.6.2 and earlier wrote automatically for new hires back into latest. Astra seats cost 8 credits for new hires (OpenAI's $8 per million input tokens); Astra agents hired before 4.6.2 keep their 10-credit seat until rehired. Sol stays at 2.

Astra 6.3 (`gpt-6.3-astra`) is Astra's latest version from 4.11.0, so new Astra agents and every Astra agent without a pin run it. It needs Codex CLI 0.177.1 or later: older Codex doesn't list it, and a turn on it is refused ("not supported when using Codex with a ChatGPT account"). Until you update Codex, pin those agents to 6.2 under **Model version**. Astra 6.3 costs the same as 6.2, and a seat stays 8 credits.

**Persistent** is Astra 6.3's long-running effort, the last stop on the effort bar after max: use it for long, uninterrupted deep work, where Codex can keep working on one task for up to 24 hours (weighing that long-turn cost against routine bounded steps). You set it with the effort picker in the agent's settings or the hire dialog, and from 4.11.1 agents can choose it with their hiring and settings tools too; it isn't offered as the organization's default effort. It shows only for a model that offers it. An agent set to Persistent runs at max on a model without it (for example one pinned to 6.2), and also whenever Orgtree hasn't been able to read that model's list from Codex (for example while the account is signed out). A Persistent turn has a 24-hour limit in place of the usual turn time limit, and long silences while it thinks don't stop it.

Effort pickers follow the selected Codex model version. Codex capability discovery probes your primary Codex login when signed in, and when that primary login is signed out or its probe fails it falls back to the first enabled, signed-in registered OpenAI account so effort levels and fast-mode support still populate. If your Codex CLI does not list a tier's latest version yet (for example an older Codex CLI that lists Astra 6.2 but not Astra 6.3), Orgtree falls back to the newest listed older version's effort levels without **Persistent**. If Orgtree has no Codex effort data yet (for example before discovery completes or while signed out), it treats an empty Codex list as unknown rather than "no effort setting" and shows the five standard levels (`low`, `medium`, `high`, `xhigh`, `max`, never **Persistent**) across effort pickers—including Quick chat and the docket **Staff…** menu—until Codex reports its levels. This fallback only restores the effort picker; it does not let an older Codex CLI run Astra 6.3. Running Astra 6.3 requires Codex CLI 0.177.1 or later. With an older CLI, pin the seat to Astra 6.2 under **Model version**.

The default Codex row offers **Sign in / Sign in again**, opening Codex's browser authorization with its default profile. A managed account's Sign in targets that row's profile. Complete the authorization yourself; browser-only clients have no native login bridge. Some other harnesses open a terminal and ask you to finish login there: “terminal opened” is not verified sign-in. An unavailable authentication check is different from a confirmed signed-out result. Do not paste keys or verification codes into an agent conversation.

**Providers > Refresh** immediately requests ordinary discovery/sign-in checking instead of only reading the periodic snapshot. One check runs at a time; overlapping requests and results completed within the last two seconds are shared. After a sign-in, verification checks that provider without probing unrelated providers. Discovery is separate from **Usage** account refresh and does not perform model inference, switch accounts or authorize the browser for you. An authorized agent can request the same discovery through its tier-list refresh, while browser sign-in remains a human action.

## Customize model tiers and versions (`model-catalog.json`)

When a provider introduces a new model ID, adds a new version inside an existing tier, or changes effort levels or legacy status after app updates stop, you can extend Orgtree's built-in catalog without rebuilding the app by placing a local JSON overlay at `<data_root>/model-catalog.json` (in Orgtree's data directory, alongside `settings.json`).

- **Shipped defaults on first run.** When `model-catalog.json` does not exist, Orgtree uses its embedded 24-tier defaults (`claude`, `openai`, `google`, `muse`). OpenRouter (`or-*`) and Language model servers (`ls-*`) keep their own separate dynamic registries in **App settings > Providers**.
- **Additive overlay, loaded at engine startup.** Entries match by stable `tier` ID. You can add new model versions to an existing tier, adjust mutable metadata (default `model`, `seat`, `letter`, `display_family`, `label`, `color`, `effort`, `availability`, `legacy`, `pricing`, `context`), or add new custom tiers for existing providers (`claude`, `openai`, `google`, `muse`). Restart Orgtree after editing `model-catalog.json` to load changes.
- **Compatibility and safety guardrails.**
  - Built-in tier IDs always remain representable; retired tiers can be marked `"legacy": "opt_in"` or `"legacy": "hard"` while existing seats keep their identity.
  - Existing pinned version keys keep their exact wire model IDs; conflicting remappings for an existing version key, provider changes on an existing tier, or switching a Google tier between the `claude` and `gemini` adapter groups are rejected.
  - If a pinned version is removed from `model-catalog.json`, agents pinned to it run the tier's latest version. The agent's tooltip and settings say so, and the saved pin applies again when the version is back.
  - If a tier you added is removed, its agents can't start until you put it back or move them to another model. **App settings > Providers** names them. Shipped tiers can't be removed.
  - Authentication, launch transport/process boundaries (including keeping Antigravity Claude tiers on `stream-json`), and account/quota enforcement stay code-owned; the JSON catalog only supplies validated model metadata mapped to existing supported adapters and trusted runtime facts.
- **A mistake in the file never stops Orgtree or its agents.** Orgtree checks the whole file when it starts. If anything is wrong, none of it is applied: Orgtree keeps using the last version that worked (its own copy, `model-catalog.last-good.json`), or the shipped models if there is none. **App settings > Providers** shows what is wrong and where. Fix the file and restart Orgtree.

### Editable `model-catalog.json` example

```json
{
  "schema_version": 1,
  "mode": "overlay",
  "tiers": [
    {
      "tier": "opus",
      "model": "claude-opus-5-7",
      "versions": [
        { "key": "5.7", "model": "claude-opus-5-7", "fast_mode": true }
      ]
    },
    {
      "tier": "xenon",
      "provider": "google",
      "seat": 5.0,
      "letter": "X",
      "display_family": "Gemini Xenon",
      "group": "gemini",
      "model": "gemini-5-xenon",
      "versions": [
        { "key": "5", "model": "gemini-5-xenon" }
      ],
      "color": {
        "hex": "#f4f9ff",
        "light_backing": "#313131",
        "light_backing_scope": "token_and_hire"
      },
      "context": 1000000,
      "availability": { "mode": "provider_listed", "match": "exact" },
      "effort": {
        "source": "static",
        "levels": ["low", "medium", "high", "xhigh"]
      },
      "pricing": {
        "input": 2.0,
        "cached_input": 0.2,
        "output": 12.0,
        "long_context": {
          "above_tokens": 200000,
          "input": 4.0,
          "cached_input": 0.4,
          "output": 18.0
        },
        "estimated": false
      }
    },
    {
      "tier": "neon",
      "legacy": {
        "mode": "conditional",
        "then": "opt_in",
        "when": {
          "any_tier_offered": ["xenon"]
        }
      }
    }
  ]
}
```

Supported `legacy` values: `"none"`, `"opt_in"` (shown only with **Show legacy models** enabled), `"hard"` (always hidden from choosers while keeping saved seats readable), or a conditional object `{ "mode": "conditional", "then": "opt_in" | "hard", "when": { ... } }` matching trusted runtime facts (`any_tier_offered`, `all_tiers_offered`, `provider_lists_model`, `provider_lists_name_part`, `setting_equals` as `{ "key": "antigravity_claude_enabled", "value": true | false }`, and `any_of`). Supported `availability` modes: `"always"`, `"provider_listed"` (with `"match": "exact"` by default, or `"match": "agy_name_part"` with `"name_part"` on Google, such as `"titanium"`), and `"setting"` (`"setting": "antigravity_claude_enabled"` for Google Claude tiers). Supported `effort` levels follow `none`, `minimal`, `low`, `medium`, `high`, `xhigh`, `max`, `persistent`, with `source`: `"static"`, `"provider_catalog"`, `"claude_initialize"`, or `"agy_suffixes"`, optional `live: true` on Claude, and optional `clamp_overrides`.

## Choose a harness and a model

A **harness** runs tools and manages the agent session. A **model provider or server** supplies inference. Claude Code, Codex, Antigravity, Muse Code and OpenCode are harnesses; OpenRouter and Language model servers are routes through installed harnesses. Gemini models use Antigravity in Orgtree.

| Harness | Useful distinctions in this integration |
| --- | --- |
| Claude Code | Hook-boundary mail delivery; native normal compaction; supported native models can accept live effort controls and fast mode. |
| Codex | Exact-turn steering and interrupt, native command-output streaming and a human MCP permission bridge. Orgtree does not offer its normal compaction action. |
| Antigravity | Invocation-hook mail, process-tree interrupt, recovered native thought/tool history where available, 300 s bounds for hung file/`orgtree_*` calls (at most one automatic resume per turn; MCP timeout detaches the running handler; `run_command` keeps the turn silence limit) and soft end-of-turn handling for trailing transport/400 errors after a completed latest input. Isolated secondary profiles require Antigravity CLI 1.5.30 or later; older Windows CLIs share one Credential Manager sign-in. |
| Muse Code | Exact-turn steering, managed account profiles, native normal compaction and turn-observed allowance. No independent fresh usage query. A seat with shell and edits turned off still uses its Orgtree tools; shell, file writes and other MCP servers stay refused. |
| OpenCode | Chat Completions routes, ACP tool/stream output and supported tool-boundary mail delivery; unavailable hooks leave mail for the next turn. On non-Windows systems, when OpenCode is installed from its Linux desktop package (`.deb`), Orgtree automatically uses `<prefix>/share/opencode/opencode-cli` instead of launching `<prefix>/bin/opencode` (an earlier CLI on `PATH` still wins). |

All routes share Orgtree's persistent identity, mail, docket and fresh-session handoff facilities. They differ in timing, image delivery, native approval mechanisms and observable output. Antigravity/OpenCode image attachments use a text/path envelope in this adapter; Claude, Codex and Muse have native image-input paths. Missing thought text or live output is not evidence that a tool did nothing.

Codex reasoning steps that supply no readable summary keep a sealed thought
placeholder in saved Chat history. It records the step without exposing
encrypted reasoning; supplied readable summaries remain available. Existing
omitted sealed steps are not backfilled. Agents reading transcripts can receive
supplied thinking and sealed markers from every harness; those reads cap each
row's thinking at 1,200 Unicode characters and report when it was shortened.

Folder and approval enforcement also varies. Read the permission choices in [Managing agents](managing-agents.md#give-the-agent-the-right-access), and use a task with a narrow known scope when trying a new route. No comparison of features guarantees equal model quality, speed, tool obedience or operating-system isolation. The app's **Harnesses** tab lists detected versions and official installation links; installation/version updates are separate from adding a model.

**Muse normal-write seats in Windows Session 0 disable Muse's operating-system sandbox.** Some native shell/file operations can then exceed folder grants without asking Orgtree for approval. A normal-write Muse CLI running in the signed-in session keeps its sandbox; the engine's session alone does not establish the CLI's actual placement. Read-only and Unrestricted use their own policies. See the [Muse permission reference](skills/orgtree-app/harnesses/harness-muse/SKILL.md#tools-permissions-and-sandbox) before relying on folder confinement.

**Antigravity rights enforcement uses a workspace `PreToolUse` hook rather than an OS filesystem sandbox.** On Antigravity CLI 1.5.30, Orgtree's hook denies disabled edit, terminal, web and subagent tools (across current 1.5.30 and legacy tool names); read-only and plan-mode seats also close the terminal and default-deny any tool outside a verified read-only built-in allowlist and explicitly granted MCP servers, with Orgtree's hook and wrapper failing closed on internal errors. Two upstream limits remain outside Orgtree's hook: folder scope is not enforced on Antigravity, and since Antigravity CLI 1.5.25 workspace-level `PreToolUse` hooks fail open at the CLI layer on outer execution faults (such as exceeding the 20 s hook timeout or a missing/corrupt hook configuration; fail-closed hooks in 1.5.30 require enterprise/admin policy). See the [Antigravity permission reference](skills/orgtree-app/harnesses/harness-antigravity/SKILL.md#tools-permissions-and-sandbox) before relying on tool or folder restrictions.

## Manage multiple accounts

Use a provider's add-account dialog to create a managed profile, import a supported existing profile, or enter an API key. These are distinct authentication/billing paths. Claude and Codex support appropriate profile imports; Muse uses isolated managed config/data roots and refuses profile-folder import. Antigravity's **Import a profile folder** has a **Copy credentials into Orgtree's profiles folder** checkbox, on by default: it copies the folder's sign-in into Orgtree's own profiles folder instead of using the folder in place. Native/default rows cannot be removed like registered accounts.

On Antigravity CLI 1.5.30 or later, Google's add-account dialog supports isolated file-based secondary subscription profiles alongside API keys, keeping the default Credential Manager or unified Windows sign-in separate. On older or unknown CLIs, Windows uses one Google sign-in in the user's Credential Manager even with different profile folders, so the dialog keeps the single-sign-in notice and API keys only. Existing registered subscription identities must pass distinct-identity checks rather than silently use the ambient login. After you sign in to a different default Google account (verified on Windows via `agy login --status` when using CLI 1.6.1's unified credential), Orgtree reads that login's model list within seconds. A token refresh on the same account leaves the list as it was. A running Antigravity process keeps the login it started with, so Orgtree restarts the ones still on the old login, idle ones at once and busy ones after their current turn, and their next turn runs on the new login. After a restart of the PC, Google agents wait until you have signed in to Windows, then start by themselves. Argon also has its own weekly usage window; when it is full only Argon is held back, not the Claude and GPT models on Antigravity.

Account rows show identity, Active state, bound-agent count and relevant management actions. A missing or stale identity is not invented. Use **Organization settings > Accounts** to reserve account lanes for particular organizations; newly registered accounts start allowed unless you restrict them. Select an agent's binding in its Model settings when you intend a specific login.

For models whose availability depends on the individual login—such as Muse models and pinned versions (for example, **Wonder Full**), conditional Claude tiers (**Mythos**) or conditional Antigravity tiers (**Gemini 4 Neon**, **Gemini Helium**, **Gemini Titanium**)—hiring without naming an explicit account checks each login's own catalog for the exact model and version. If your primary sign-in or organization default cannot run that model, or is currently at its usage limit while another signed-in subscription offers it with room, Orgtree automatically routes the hire to that compatible login (or to a compatible at-limit login with a warning if every compatible login is at its limit). A compatible metered non-OpenRouter API key configured as the organization's default account can still be used without naming an account in the request, while unconfigured metered non-OpenRouter keys are never auto-picked. Naming an account explicitly validates that login as named rather than rerouting.

Removing a registered account is consequential: bindings/defaults can move to an eligible replacement or agents can remain frozen. The toast reports the result. Removing and recreating an account is not a way to refresh a stale usage display: failed usage refreshes already keep the last-good bars and their original observation age visible until the next successful read. For a capacity mark, **clear…** asks for a reason and checks that exact mark; clearing adds no allowance and resumes no agent.

### Automatic fallback and metered keys

**Organization settings > Autonomy > automatically switch accounts after a usage limit** is off by default. An agent can inherit or override it. Eligible same-provider subscription profiles need verified capacity; Muse also needs entitlement to the exact model. A successful fallback retains the new binding. It does not rebalance a running agent continuously or switch to a different provider.

Fallback tries registered subscriptions first, then the user's native Claude or Codex sign-in, then any permitted paid keys. Native sign-ins do not need an extra account-registry entry. They must be active, signed in, allowed in the org and free of applicable limits or sign-in failures, with fresh positive room. Claude needs session and weekly readings (plus Fable's scoped weekly for Fable); Codex checks the ordinary plan windows it reports, so a valid weekly-only report can qualify. Unknown, stale or timed-out readings do not prove room. If no destination qualifies, the agent stays frozen for reset or manual recovery.

**Fall back to API-key accounts** is a separate app-wide provider opt-in, also off by default. It permits paid failover only with the other fallback and eligibility checks satisfied. Adding an active key alone does not turn it on. Native subscription Active and each registered account's Active are separate controls.

Account changes alter the account/cache namespace. Codex and Muse start new sessions on fallback; an interrupted task continues through the recorded replay/handoff. Neither a saved binding nor clearing a freeze proves the provider now has room. [Operating and troubleshooting](operating-orgtree.md) covers reset-time resume and manual recovery.

## Offer OpenRouter models

Open **Providers > OpenRouter**, add a key and choose an installed compatible harness. Set an optional name; keys are peer entries, not one special primary key. Keep the key Active, enable the provider and allow it in the org. Store the secret in the key field. On Edit, a blank key retains the stored secret; it is not displayed again.

Use the model browser to select the models offered in hire/model menus. Search by name, vendor or exact ID, inspect context/tool/image capabilities and price where known, and choose models appropriate to the task. Unknown capability or price is not zero. Model toggles persist as you choose them; leaving the browser is not a rollback of all selections.

The key card's spend cap and balance come from OpenRouter; they are not editable Orgtree budget fields. Keys on one account can share its balance. A successful catalog query does not prove a selected key has capacity for an agent task.

Changing a key's harness reaches unpinned agents at their next turn with a fresh-session handoff. An agent with a harness of its own, chosen at hire or in its **Settings > Model** tab's **Harness** row, keeps it; the dialog reports such agents. A missing harness is refused rather than silently substituted. Removing a key can reassign its agents or leave them waiting. Check those consequences before changing a shared key.

<a id="language-servers"></a>

## Language model servers

The **Language model servers** provider runs agents on models you serve yourself with Ollama, LM Studio, llama.cpp, vLLM or a compatible server. Claude Code, Codex or OpenCode supplies the agent harness; the configured server supplies inference. Install the harness on the Orgtree machine, and start the model server separately. Choose a model that supports tool calls and has enough memory and context for coding tasks.

The setup section is available in **App settings > Providers** before you add a server. Servers are registered through **Add server**; Orgtree does not scan your network for them. Configured, enabled servers contribute the models you offer to the hiring menus. The harness dropdown detects installed CLIs and explains unavailable choices.

1. **Start your model server.** Download or load the model using that server's own controls, and enable its HTTP API. Use the address reachable from the machine running Orgtree.
2. **Open App settings > Providers > Language model servers > Add server.** Choose a server preset, enter its **Address**, and select an available **Harness**. Presets supply the API path; enter the server's base address, such as `http://127.0.0.1:11434`.
3. **Find and offer models.** Click **Find models**, select the models to offer, and set each model's context window to match the server. One discovered model is selected automatically; several open the model browser. You can also add the server first and offer models later.
4. **Set capacity and save.** **Agents at once** limits concurrent turns on this server; excess turns wait. It defaults to **1** and accepts **1–64**. You can change it at any time: a higher number starts waiting turns at once, a lower one lets running turns finish. **Seat price** is the Orgtree capacity credit cost per agent, default **1**, independently of hosting costs. Give the server an optional **Name**, then click **Add server**.
5. **Allow it in your organization.** Keep the provider and individual server enabled in App settings, and check that server under the org's **Settings > Accounts**. Choose one of its offered models when hiring an agent.

| Preset | Initial address in Orgtree | Setup notes |
| --- | --- | --- |
| [Ollama](https://docs.ollama.com/integrations/claude-code) | `http://127.0.0.1:11434` | Use 0.14 or later. Configure the model's actual context window before offering it. |
| [LM Studio](https://lmstudio.ai/docs/developer/core/server) | `http://127.0.0.1:1234` | Use 0.4.1 or later; start the API server in its Developer tab. Set context when loading the model. |
| [llama.cpp](https://github.com/ggml-org/llama.cpp/blob/master/tools/server/README.md) | `http://127.0.0.1:9931` | Use the port your `llama-server` actually listens on; older builds use 8080. Orgtree's Codex integration was tested with b11540; older Responses implementations may be incompatible. |
| [vLLM](https://docs.vllm.ai/en/latest/serving/integrations/claude_code/) | `http://127.0.0.1:8000` | Enable tool calling for your model. With Claude Code, use a served model name without `/`. Some reasoning models are incompatible with Codex's returned reasoning items. |
| OpenCode Go | `https://opencode.ai/inference/go` | An OpenCode Go subscription. Only the **OpenCode** harness can carry it; the preset fills the base path `openai/v1` and the Chat Completions style. Enter your OpenCode Go key, then **Find models**: it takes each model's window from the server. A **MissingSessionID** error means a harness other than OpenCode was chosen (possible only on a **Custom…** entry). Evidence is one user report; see [Language model servers](skills/orgtree-app/providers/language-servers/SKILL.md#registering-an-opencode-go-subscription-current-method) for usage windows and troubleshooting. |
| Custom… | Your HTTP or HTTPS address | Select Anthropic-compatible **Messages** for Claude Code, OpenAI-compatible **Responses** for Codex, or **Chat Completions** for OpenCode. The server must implement the protocol for the harness you select. |

For **Custom…**, set **Base path** if needed: it is appended to Address. For a typical Codex endpoint, use Address `https://models.example.net` and Base path `v1`; Codex appends `/responses`. Claude Code appends `/v1/messages` to its configured base; OpenCode uses `/chat/completions` below its configured API base. Enter an **API key** only if your server requires one. If discovery is unavailable, enter exact **Model ids**, separated by spaces or commas, and their **Context size**. You can change a saved server's **Harness** in its edit dialog, which moves every agent that follows the server at its next turn boundary on a fresh session while pinned agents keep theirs; on a **Custom…** server, switching between API families also requires a new **Base path** for that family. One agent can also run another harness the server carries, from its **Settings > Model** tab's **Harness** row. A custom server's base path fits one API family, so there an agent can choose only among the harnesses of its server's family (Claude Code, or Codex and OpenCode).

**Match the real context window.** Orgtree flags windows below **65,536 tokens**: its agent instructions and tool definitions need substantial space. Changing the number in Orgtree does not enlarge the server's window. Ollama can otherwise run a model with only 4K context and truncate longer prompts. Set its `num_ctx` or `OLLAMA_CONTEXT_LENGTH` to at least `65536`, or use **Create a 64K version of this model** when offered. That action adds a model entry with the same weights and its own context setting; it does not download new weights. Check the displayed window mismatch before hiring.

To change a saved server's address, harness, key, capacity or other settings, use its **edit** button, then **Save**; **Cancel** discards the draft. Model chips offer or withdraw models immediately, and **more** opens the larger browser. Withdrawing a model stops new hires on it while existing agents keep running. Turning a server off makes its agents wait; removing it leaves those agents needing a switch to another tier. Org account switches restrict only that org, and cannot turn on a server disabled app-wide. Language model server agents keep their server rather than automatically moving to another one.

Changing **Seat price** also attempts to reprice existing agents using that server, across organizations. Each organization's update can succeed or fail separately under its credit constraints. Inspect any reported failures and the current grants before retrying; the saved server price does not prove every existing seat was repriced.

**Thinking level.** With OpenCode, an agent on your server can be set to off, minimal, low, medium, high, xhigh or max with the ordinary **Thinking effort** control. Until you pick a level, nothing is sent and the server decides; the organization's default never applies. Each model knows only some of these levels, and the server may refuse or ignore the others: a refused level is named in the agent's chat, and you can go back to **Nothing sent** by pressing the chosen level again. With Claude Code and Codex, no level is sent to your server.

Output settings depend on the harness. Orgtree configures an 8,192-token generation ceiling for local Claude Code and OpenCode launches. Its Codex route supplies context/compaction settings without that same configured generation-output ceiling; the server and native CLI may impose their own limits. This does not imply unlimited output.

If setup fails, use the server card's **refresh** button to check its answer and reported windows. Check the address, actual listening port and API style; **401/403** indicates an API-key problem. An unavailable harness needs its CLI installed on the Orgtree machine. If a model is absent from hiring, check that it is offered, that both app switches are on, and that the org allows the server. A successful model-list query establishes discovery; try one small agent task to check the model's tool-call behavior. For slow Ollama model loading, its preset notes describe `OLLAMA_LOAD_TIMEOUT=30m` and checking the GPU backend in Ollama's own log.

Model lists refresh once in the background, about 30 seconds after engine startup, for each enabled saved server. The last successful list stays in memory for the settings card; opening the card and clicking its refresh arrow still ask the server. Offline servers keep their last successful list without a background popup. New models still need to be offered by you, and missing models are not automatically removed or withdrawn.

Removing a server or changing its address, base path or key clears its cached list. An empty response keeps an existing non-empty cached list; the manual check still shows the server's response.

Initial context sizes use the server's configured window, then loaded window, then trained maximum, without a 65,536 cap. Valid reports are integer token counts from 1 to 10,000,000; with no valid report, Orgtree assumes **1,000,000 tokens**, including for Ollama. Successful saved-server probes upgrade an old saved size of exactly 65,536 to that reported size or default. Other saved sizes are kept, and an Ollama 64K variant that reports its configured 65,536 stays at 65,536. This changes what agents are told; it does not enlarge the server's actual window. A newer edit or server removal takes precedence over the background upgrade.

## Add MCP tools

Configure an external MCP server in an installed harness's own user configuration, then use the shared **Refresh** in Orgtree. Orgtree discovers portable definitions from Claude, Codex, Antigravity, Muse and OpenCode, plus applicable recorded installed Claude plugins. It reads configuration; discovery does not execute a server, sign in or edit the original files.

The inventory shows names, sources and transport. Equal definitions merge their source labels; different definitions with the same name receive aliases. Select the alias shown instead of guessing a suffix. Native OAuth/private settings are not automatically portable, so a remote server may need authentication in the destination harness.

Grant discovered names through **Agent settings > Tools > MCP servers**, or use org hire defaults for future agents. A superior must hold the server or a wildcard. **All registered servers** in hire defaults includes future registrations; an explicit checked list does not. Refresh alone changes neither grants nor every running agent's server connections. Changed startup configuration applies at the permitted process boundary.

The shared Refresh independently updates MCP definitions, skills and global instructions. A partial success retains successful sources and names failures. A metadata count is not proof that a model loaded or used a tool. If a tool is absent, check discovery, alias, effective grant and destination authentication separately. Use a human MCP question card only for the specific request it describes.

Claude can load less common Orgtree tool cards on demand. The agent's instructions explain exact-name ToolSearch discovery; a missing eager card is not proof the tool or its permission was removed. This does not change which tools you granted. Native question/plan replacements have a separate per-agent [Disabled by Orgtree opt-in](managing-agents.md#opt-into-native-replacement-tools).

## Share skills and instructions

Skills are on-demand bundles of guidance and resources. Orgtree supplies its built-in **glossary / Orgtree Encyclopaedia**, with app, working and workflow entry points. It also discovers user skills from installed harnesses' global roots and applicable installed plugins. Agent-local discovery checks supported skill folders inside its scratch and explicitly granted folders; those bundles do not become app-wide exports to other agents.

Imported bundles keep their resources. Identical content can combine source labels; different versions receive aliases. The launch selects the appropriate harness variant when alternatives exist. Your original files are not rewritten. Malformed, linked, generated or oversized bundles are skipped under bounded discovery rules. The shared snapshot is not an installation of every skill's dependencies.

Put a skill in the appropriate native skill folder, refresh and inspect the available inventory. Then ask an agent to use it for a task it is authorized to do. Discovery and delivery do not prove that the model followed the instructions, and a skill cannot grant missing tools or folders. Avoid placing secrets in a portable bundle.

Personal global instruction files can be shared across harnesses through read-only snapshots, avoiding copies already loaded natively by that account. Organization, team and personal scratch notes have their own inheritance rules, covered in [Collaboration](collaborating.md#keep-standing-instructions-in-the-right-place). Native file/token limits still apply. An active turn is not rewritten mid-turn by Refresh; changed selected content applies at a permitted launch boundary and can affect cached input reuse.

To see exactly what an agent starts with, ask it, or its manager, to use `orgtree_context_inspect`. It lists the agent's system prompt, tool descriptions, inherited charters and notes, and first-turn envelope piece by piece. Each piece says who supplies it: the harness, Orgtree or your organization's own notes. It also names the exact source, says whether the text was cut to fit, and flags lines repeated across sources. An agent can inspect itself and the agents below it. The harness's own built-in prompt isn't visible to Orgtree at launch; for Claude Code agents, `view=last_sent` shows the copy the running session holds. See [orgtree-tool-context-inspect](skills/orgtree-working/inspection/tool-context-inspect/SKILL.md).

## Diagnose a route without changing everything

Check one layer at a time: installed harness → usable sign-in/key → enabled provider/account → org allowlist → model offered/entitled → effective tool/folder scope → actual task result. A model-list query proves discovery, a ready marker proves only the readiness it describes, and an accepted send proves input admission rather than obedience. Keep unknown capacity, pricing and cache expiry unknown.

For team contact and durable shared instructions, continue with [Collaborating and Hubchat](collaborating.md).
