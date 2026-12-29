//! The harnesses: the CLIs that run Orgtree agents, as ONE registry every
//! harness choice and the Harnesses help page read (user 2026-10-13: "only
//! the installed harnesses are available to select from", "in all locations
//! where one selects a harness"). Installed means the existing CLI discovery
//! found it (`providers`), else the same file lookup a launch makes; reading
//! this never spawns a CLI.
//!
//! A new harness (opencode over ACP, agy-astra) is a new `ALL` entry plus
//! its `located` arm: every selector, refusal and the help page follow.

use anyhow::Result;
use serde_json::{json, Value};

use crate::engine::Engine;
use crate::providers::catalog;

pub struct Harness {
    /// the id stored by a choice (`extra.harness`, a server's `harness`)
    pub id: &'static str,
    pub name: &'static str,
    /// what it is, one sentence
    pub what: &'static str,
    /// the providers whose agents it runs (catalog ids)
    pub providers: &'static [&'static str],
    /// whether a person picks it (OpenRouter keys, language model servers, a
    /// hire's pin); the others run their own provider's agents only
    pub selectable: bool,
    pub install_url: &'static str,
    pub install: &'static str,
}

pub const ALL: &[Harness] = &[
    Harness {
        id: "claude-code",
        name: "Claude Code",
        what: "Anthropic's coding agent CLI.",
        providers: &[catalog::CLAUDE, catalog::OPENROUTER, catalog::LANGSERVER],
        selectable: true,
        install_url: "https://code.claude.com/docs/en/setup",
        install: "Install Claude Code from its official setup page and sign in once in a terminal.",
    },
    Harness {
        id: "codex-cli",
        name: "Codex",
        what: "OpenAI's coding agent CLI.",
        providers: &[catalog::OPENAI, catalog::OPENROUTER, catalog::LANGSERVER],
        selectable: true,
        install_url: "https://developers.openai.com/codex/cli",
        install: "Install the Codex CLI from its official page and sign in once in a terminal.",
    },
    Harness {
        id: "opencode",
        name: "OpenCode (ACP)",
        what: "OpenCode 2.x through Agent Client Protocol. On OpenCode 2.0.28, the owned plugin delivers mail between tool calls; otherwise it waits for the next turn. File approvals check folder scope; shell follows the Bash switch, not an OS sandbox. Code Mode is denied in default/acceptEdits and unrestricted in bypassPermissions. Custom-provider cost is unknown; the provider key's usage is authoritative.",
        providers: &[catalog::OPENROUTER, catalog::LANGSERVER],
        selectable: true,
        install_url: "https://opencode.ai/docs/",
        install: "Install OpenCode 2.x with the ACP entrypoint. Orgtree verifies ACP during CLI discovery and uses isolated configuration with the selected provider, not your OpenCode login. Restart discovery after installation. MCP readiness is observed at its bridge with a short catalog settle; an unobserved startup is reported to the agent.",
    },
    Harness {
        id: "antigravity",
        name: "Antigravity",
        what: "Google's agent CLI (agy).",
        providers: &[catalog::GOOGLE],
        selectable: false,
        install_url: "https://antigravity.google/download",
        install: "Install Antigravity from its download page and sign in once.",
    },
    Harness {
        id: "muse",
        name: "Muse Code",
        what: "Meta's Muse coding agent CLI.",
        providers: &[catalog::MUSE],
        selectable: false,
        install_url: "https://dev.meta.ai/docs/muse-code#install",
        install: "Install Muse Code (the `muse` command) and sign in once in a terminal.",
    },
];

/// A harness by id.
#[nolog]
pub fn get(id: &str) -> Option<&'static Harness> {
    ALL.iter().find(|h| h.id == id)
}

/// A harness id as people name it (an unknown id as itself).
#[nolog]
pub fn label(id: &str) -> &str {
    get(id).map(|h| h.name).unwrap_or(id)
}

/// Whether the harness is installed here: the file discovery found is still
/// there, else the file lookup a launch makes (before discovery has run, or
/// after a reinstall elsewhere). Never spawns a CLI.
#[logged]
pub fn installed(engine: &Engine, id: &str) -> bool {
    let p = &engine.providers;
    let found = |path: Option<std::path::PathBuf>| path.is_some_and(|f| f.is_file());
    match id {
        "claude-code" => found(p.claude_path()) || crate::providers::locate_claude().is_some(),
        "codex-cli" => found(p.codex_path()) || crate::providers::locate_codex().is_some(),
        "antigravity" => found(p.agy_path()) || crate::providers::locate_agy().is_some(),
        "muse" => found(p.muse_path()) || crate::providers::locate_muse().is_some(),
        "opencode" => crate::runtime::opencode::located(&p.state.load()).is_some(),
        _ => false,
    }
}

/// The selectable harnesses a provider's agents can run on, installed or
/// not, in registry order.
#[nolog]
pub fn selectable_for(provider: &str) -> Vec<&'static Harness> {
    ALL.iter().filter(|h| h.selectable && h.providers.iter().any(|p| *p == provider)).collect()
}

/// The ids a person may pick for a provider's agents now: the selectable,
/// installed ones.
#[logged]
pub fn choices(engine: &Engine, provider: &str) -> Vec<&'static str> {
    selectable_for(provider).into_iter().filter(|h| installed(engine, h.id)).map(|h| h.id).collect()
}

/// A harness picked for a provider's agents: refused unless it is one of
/// them and installed here.
#[logged]
pub fn require_choice(engine: &Engine, provider: &str, id: &str) -> Result<()> {
    if !selectable_for(provider).iter().any(|h| h.id == id) {
        let known: Vec<&str> = selectable_for(provider).iter().map(|h| h.id).collect();
        crate::refuse!(BadRequest, "the harness is one of {} for {} agents", known.join(", "), catalog::provider_label(provider));
    }
    if !installed(engine, id) {
        crate::refuse!(BadRequest, "{}", unavailable(engine, id));
    }
    Ok(())
}

/// The refusal for a choice whose harness is not installed (never a silent
/// switch to another).
#[nolog]
pub fn not_installed(id: &str) -> String {
    format!("{} is not installed on this computer; install it, or choose an installed harness", label(id))
}

/// A harness that is installed did not answer in time: the agent's mail waits
/// and nothing failed. OpenCode's checks (`runtime::opencode_check`) wake its
/// agents; a Muse agent asks again itself. It holds the harness's short name.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Waiting(pub &'static str);

#[nolog]
impl Waiting {
    pub const OPENCODE: Waiting = Waiting("OpenCode");
    pub const MUSE: Waiting = Waiting("Muse");
}
#[nolog]
impl std::fmt::Display for Waiting {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let name = self.0;
        write!(f, "{name} is installed, but it did not answer in time. Orgtree keeps checking it. \
            The mail waits, and this agent starts by itself as soon as {name} answers")
    }
}
impl std::error::Error for Waiting {}

/// Why a harness that was found cannot be used now: `slow` (it did not answer
/// in time and is checked again) or `broken`, and the sentence that says so.
/// Only OpenCode has to answer before it counts as usable.
#[nolog]
pub fn problem(state: &crate::providers::State, id: &str) -> Option<(&'static str, String)> {
    use crate::runtime::opencode_check::Fault;
    if id != "opencode" {
        return None;
    }
    let (_, fault) = state.opencode_fault.as_ref()?;
    Some(match fault {
        Fault::Slow => ("slow", format!("{} is installed, but it did not answer in time; Orgtree keeps checking it", label(id))),
        Fault::Broken(why) => ("broken", format!("{} was found on this computer, but Orgtree cannot use it: {why}", label(id))),
    })
}

/// The refusal for a harness that cannot run now: found but broken, else not
/// installed.
#[logged]
pub fn unavailable(engine: &Engine, id: &str) -> String {
    match problem(&engine.providers.state.load(), id) {
        Some((_, why)) => format!("{why}; update or repair it, or choose another harness"),
        None => not_installed(id),
    }
}

/// Add `problem` and `problem_text` to a selector's options; a broken harness
/// says so in `why` too, in place of "not installed".
#[nolog]
pub fn with_problems(state: &crate::providers::State, mut options: Vec<Value>) -> Vec<Value> {
    for o in &mut options {
        let Some((kind, text)) = o["id"].as_str().and_then(|id| problem(state, id)) else { continue };
        if o["installed"] == json!(false) {
            o["why"] = json!(text);
        }
        o["problem"] = json!(kind);
        o["problem_text"] = json!(text);
    }
    options
}

/// A seat's own harness, if it has one (user 2026-10-29, the Model tab's
/// Harness row; a hire's explicit `harness` before it): `extra.harness_pin`
/// set, its target `extra.harness_pin_to`, else (a hire-time pin stored
/// before targets existed) the stamp `extra.harness`. The stamp is what the
/// session runs on, so a pin set later moves it at its next turn boundary.
/// None: it follows its OpenRouter key or its language model server.
#[nolog]
pub fn seat_pin(extra: &Value) -> Option<String> {
    pin_target(extra["harness_pin"].as_bool().unwrap_or(false), extra["harness_pin_to"].as_str(), extra["harness"].as_str())
}

/// `seat_pin` from the three stored fields.
#[nolog]
pub fn pin_target(pinned: bool, pin_to: Option<&str>, stamp: Option<&str>) -> Option<String> {
    pinned.then(|| pin_to.or(stamp)).flatten().map(str::to_string)
}

/// The harness an OpenRouter or language model server seat's next turn runs on: its own (`pin`), else its key's or its
/// server's. None for a tier without a harness choice, and for a server this app no longer knows.
#[nolog]
pub fn next_of(engine: &Engine, tier: &str, account: Option<&str>, pin: Option<&str>) -> Option<String> {
    if catalog::is_openrouter(tier) {
        Some(crate::openrouter::seat_harness(engine, account, pin))
    } else if catalog::is_langserver(tier) {
        crate::langserver::route_of(engine, tier).map(|(server, _)| crate::langserver::seat_harness(&server, pin))
    } else {
        None
    }
}

/// The harness of a language model server or an OpenRouter key changed: the seats that follow it are shown with the one
/// their next turn runs on (`next_harness` in the tree), which the feed reads again for each. The change itself is saved
/// already, so a failure here is only logged.
#[logged]
pub async fn followers_changed(engine: &Engine) {
    if let Err(e) = refresh_followers(engine).await {
        tracing::warn!(error = %format!("{e:#}"), "the agents that follow a changed harness could not be refreshed on screen");
    }
}

#[nolog]
async fn refresh_followers(engine: &Engine) -> Result<()> {
    let client = engine.db.get().await?;
    clear_off_elsewhere(engine, &**client, None).await?;
    let rows = client.query("SELECT org_id, id FROM ot.agents WHERE state = 'live' AND provider IN ('openrouter', 'langserver')
        AND NOT coalesce((extra->>'harness_pin')::boolean, false)", &[]).await?;
    drop(client);
    for org in engine.orgs.all() {
        let seats: Vec<_> = rows.iter().filter(|r| r.get::<_, i64>(0) == org.id).map(|r| crate::changes::Change::Agent(r.get(1))).collect();
        if !seats.is_empty() {
            crate::changes::notify(engine, &org, seats);
        }
    }
    Ok(())
}

/// Off is a level of OpenRouter agents only while OpenCode runs them: one whose next turn runs on another harness loses
/// it, and follows the organization's default there. `id`: one seat, else every OpenRouter seat.
#[nolog]
pub async fn clear_off_elsewhere<C: tokio_postgres::GenericClient>(engine: &Engine, client: &C, id: Option<i64>) -> Result<()> {
    let rows = client.query("SELECT id, tier, account, coalesce(extra, '{}'::jsonb) FROM ot.agents
        WHERE provider = 'openrouter' AND state <> 'deleted' AND scope->>'effort' = 'none' AND ($1::bigint IS NULL OR id = $1)", &[&id]).await?;
    for r in rows {
        let next = next_of(engine, &r.get::<_, String>(1), r.get::<_, Option<String>>(2).as_deref(), seat_pin(&r.get(3)).as_deref());
        if next.as_deref() != Some("opencode") {
            client.execute("UPDATE ot.agents SET scope = scope - 'effort', row_version = row_version + 1
                WHERE id = $1 AND scope->>'effort' = 'none'", &[&r.get::<_, i64>(0)]).await?;
        }
    }
    Ok(())
}

/// `next_of` for the stored seat `id`, on `tier`.
#[nolog]
pub async fn next_of_seat<C: tokio_postgres::GenericClient>(engine: &Engine, client: &C, id: i64, tier: &str, account: Option<&str>) -> Result<Option<String>> {
    if !(catalog::is_openrouter(tier) || catalog::is_langserver(tier)) {
        return Ok(None);
    }
    let extra: Value = client.query_one("SELECT coalesce(extra, '{}'::jsonb) FROM ot.agents WHERE id = $1", &[&id]).await?.get(0);
    Ok(next_of(engine, tier, account, seat_pin(&extra).as_deref()))
}

/// Why a seat on `tier` may not run harness `id` as its own, or None when
/// it may: the one rule the Model tab, the hire dialog, the hire tool and
/// orgtree_retool share (user 2026-10-30 07:36Z "fix both yes"). An
/// OpenRouter seat may run any selectable harness installed here; a
/// language model server seat one its server can carry
/// (`langserver::seat_choices`); any other tier runs on its own CLI.
/// `server` is the tier's server, when it has one.
#[nolog]
pub fn seat_refusal_in(
    cat: &catalog::Catalog,
    tier: &str,
    server: Option<&Value>,
    id: &str,
    installed: &dyn Fn(&str) -> bool,
) -> Option<String> {
    let names = |provider: &str| selectable_for(provider).iter().map(|h| h.id).collect::<Vec<_>>().join(", ");
    if catalog::is_openrouter(tier) {
        if !selectable_for(catalog::OPENROUTER).iter().any(|h| h.id == id) {
            return Some(format!("the harness is one of {} for OpenRouter agents", names(catalog::OPENROUTER)));
        }
        return (!installed(id)).then(|| not_installed(id));
    }
    if !catalog::is_langserver(tier) {
        return Some(format!("{tier} runs on {}: a harness is chosen only for OpenRouter and language model server agents",
            catalog::provider_label(cat.provider_of(tier))));
    }
    let Some(server) = server else {
        return Some(format!("{tier} is not a model of any language model server this app knows"));
    };
    match crate::langserver::seat_choices(server, installed).into_iter().find(|o| o["id"] == id) {
        None => Some(format!("the harness is one of {} for language model server agents", names(catalog::LANGSERVER))),
        Some(o) if o["available"] != json!(true) => Some(o["why"].as_str().unwrap_or("that harness cannot drive this server").to_string()),
        Some(_) => None,
    }
}

#[cfg(test)]
#[nolog]
pub fn seat_refusal(tier: &str, server: Option<&Value>, id: &str, installed: &dyn Fn(&str) -> bool) -> Option<String> {
    seat_refusal_in(catalog::shipped(), tier, server, id, installed)
}

/// `seat_refusal` with what is installed here, as a refusal.
#[logged]
pub fn require_seat_choice(engine: &Engine, tier: &str, id: &str) -> Result<()> {
    let server = crate::langserver::route_of(engine, tier).map(|(s, _)| s);
    if let Some(why) = seat_refusal_in(&engine.catalog, tier, server.as_ref(), id, &|h| installed(engine, h)) {
        // the rule knows installed or not; the refusal says which of the two it is
        crate::refuse!(BadRequest, "{}", if why == not_installed(id) { unavailable(engine, id) } else { why });
    }
    Ok(())
}

/// A retool's `harness` (user 2026-10-30 "fix both yes"): absent or null
/// leaves the seat's harness as it is, "follow" clears its own harness so it
/// follows its key or server again (Some(None)), and any other value names
/// the harness to pin (Some(Some(id)), checked by `seat_refusal`).
#[nolog]
pub fn retool_choice(v: Option<&Value>) -> std::result::Result<Option<Option<String>>, String> {
    match v {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(s)) if s == "follow" => Ok(Some(None)),
        Some(Value::String(s)) if !s.trim().is_empty() => Ok(Some(Some(s.trim().to_string()))),
        Some(_) => Err("harness is a harness id (claude-code, codex-cli or opencode), or \"follow\" to follow its key or server again".into()),
    }
}

/// The hire dialog's Harness row (user 2026-10-30 "fix both yes"): the
/// Model tab's row for a seat not hired yet, on `tier` with the OpenRouter
/// key `account` the draft names (None: the first key). It has no pin, no
/// session and no move: it starts on its choice, or on what it follows.
#[logged]
pub fn hire_row(engine: &Engine, tier: &str, account: Option<&str>) -> Value {
    let (lane, follow, options) = lane_row(engine, tier, account);
    json!({ "tier": tier, "lane": lane, "follow": follow, "pin": null, "current": null, "options": options, "moves": false })
}

/// A Harness row's lane, what a seat on `tier` follows (its key, `account`,
/// or its server) and the harnesses it may choose; Null and none for a tier
/// without a harness choice.
#[logged]
fn lane_row(engine: &Engine, tier: &str, account: Option<&str>) -> (Value, Value, Vec<Value>) {
    let follow = |id: &str, source: &str, name: String| json!({ "id": id, "label": label(id), "installed": installed(engine, id), "source": source, "name": name });
    if catalog::is_openrouter(tier) {
        let key = crate::openrouter::seat_key(engine, account);
        let name = engine.accounts.view().get(&key).map(|a| crate::openrouter::display(engine, &a)).unwrap_or_default();
        (json!(catalog::OPENROUTER), follow(&crate::openrouter::key_harness(engine, &key), "key", name), options(engine, catalog::OPENROUTER))
    } else if let Some((server, _)) = catalog::is_langserver(tier).then(|| crate::langserver::route_of(engine, tier)).flatten() {
        let own = crate::langserver::seat_harness(&server, None);
        let name = server["label"].as_str().unwrap_or("").to_string();
        (json!(catalog::LANGSERVER), follow(&own, "server", name), crate::langserver::seat_options(engine, &server))
    } else {
        (Value::Null, Value::Null, Vec::new())
    }
}

/// The agent settings Model tab's Harness row (user 2026-10-29) for the
/// seat `id` on `tier` (the model chosen in the tab; by default the one it
/// runs next): `lane` (openrouter, langserver, or null when that tier has no
/// harness choice), `follow` (the harness its key or server gives it, and
/// whose), `pin` (its own choice), `current` (what its session runs on) and
/// `options` (each harness it may choose, as the key dialog lists them). A
/// tier on another lane is shown as a move into it leaves the seat: no pin,
/// on its key's or server's harness; `moves` says the tab's model change
/// takes it to another lane or server, so its harness is chosen after that
/// change is saved. Reads one row; spawns nothing.
#[logged]
pub async fn seat_row(engine: &Engine, id: i64, tier: Option<&str>) -> Result<Value> {
    let client = engine.db.get().await?;
    let r = client.query_one("SELECT tier, account, coalesce(extra, '{}'::jsonb), pending_switch FROM ot.agents WHERE id = $1", &[&id]).await?;
    drop(client);
    let runs: String = r.get::<_, Option<Value>>(3).and_then(|p| p["tier"].as_str().map(str::to_string)).unwrap_or_else(|| r.get(0));
    let tier = tier.map(str::trim).filter(|t| !t.is_empty()).map(str::to_string).unwrap_or_else(|| runs.clone());
    let extra: Value = r.get(2);
    let stays = engine.catalog.provider_of(&tier) == engine.catalog.provider_of(&runs);
    let server_of = |t: &str| crate::langserver::route_of(engine, t).and_then(|(s, _)| s["id"].as_str().map(str::to_string));
    let moves = tier != runs && (!stays || (catalog::is_langserver(&tier) && server_of(&tier) != server_of(&runs)));
    let pin = if stays { seat_pin(&extra) } else { None };
    let current = if stays { extra["harness"].as_str().map(str::to_string) } else { None };
    let account: Option<String> = if stays { r.get(1) } else { None };
    let (lane, follow, options) = lane_row(engine, &tier, account.as_deref());
    Ok(json!({ "tier": tier, "lane": lane, "follow": follow, "pin": pin, "current": current, "options": options, "moves": moves }))
}

/// Why a seat moves to another harness at its turn boundary, for its
/// handoff and its transcript: its own choice, or what it follows changed.
#[nolog]
pub fn switch_why(provider: &str, pinned: bool, want: &str, was: &str) -> String {
    let (want, was) = (label(want), label(was));
    if pinned {
        format!("its harness was set to {want} in its settings (it ran on {was})")
    } else if provider == catalog::LANGSERVER {
        format!("its language model server now runs on {want} (it ran on {was})")
    } else {
        format!("its OpenRouter key now runs on {want} (it ran on {was})")
    }
}

/// Reuse discovery's version; listing harnesses must never launch a CLI.
#[nolog]
fn discovered_version<'a>(state: &'a crate::providers::State, id: &str) -> Option<&'a str> {
    let cli = match id {
        "claude-code" => &state.claude,
        "codex-cli" => &state.codex,
        "opencode" => &state.opencode,
        "antigravity" => &state.agy,
        "muse" => &state.muse,
        _ => return None,
    };
    cli.version.as_deref().map(str::trim).filter(|s| !s.is_empty())
}

/// One selector's options for a provider's agents: each selectable harness
/// with whether it is installed. A saved choice that is no longer installed
/// stays listed (`installed` false) so it can say so; the others are offered
/// only when installed.
#[logged]
pub fn options(engine: &Engine, provider: &str) -> Vec<Value> {
    let options = selectable_for(provider)
        .into_iter()
        .map(|h| {
            let on = installed(engine, h.id);
            json!({ "id": h.id, "label": h.name, "installed": on, "available": on,
                    "state": if on { "available" } else { "missing" },
                    "why": if on { "installed".to_string() } else { format!("{} is not installed on this computer", h.name) } })
        })
        .collect();
    with_problems(&engine.providers.state.load(), options)
}

/// `GET /api/harnesses`: every harness with what it is, whether it is
/// installed here, the providers that use it and how to install it.
#[logged]
pub fn doc(engine: &Engine) -> Value {
    let state = engine.providers.state.load();
    json!({ "harnesses": ALL.iter().map(|h| json!({
        "id": h.id, "name": h.name, "what": h.what, "installed": installed(engine, h.id), "selectable": h.selectable,
        "version": discovered_version(&state, h.id),
        "problem": problem(&state, h.id).map(|p| p.0), "problem_text": problem(&state, h.id).map(|p| p.1),
        "providers": h.providers.iter().map(|p| json!({ "id": p, "label": catalog::provider_label(p) })).collect::<Vec<_>>(),
        "install_url": if h.install_url.is_empty() { Value::Null } else { json!(h.install_url) }, "install": h.install,
    })).collect::<Vec<_>>() })
}

#[cfg(test)]
#[path = "harness_pin_tests.rs"]
mod harness_pin_tests;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn harness_versions_reuse_discovery() {
        let mut state = crate::providers::State::default();
        state.claude.version = Some(" 2.1.0 ".into());
        state.codex.version = Some("codex-cli 1.2.3".into());
        state.opencode.version = Some("2.0.0".into());
        state.agy.version = Some("agy 3.0".into());
        state.muse.version = Some("1.4.6".into());
        for (id, expected) in [("claude-code", "2.1.0"), ("codex-cli", "codex-cli 1.2.3"),
            ("opencode", "2.0.0"), ("antigravity", "agy 3.0"), ("muse", "1.4.6")] {
            assert_eq!(discovered_version(&state, id), Some(expected));
        }
        assert_eq!(discovered_version(&state, "future"), None);
        state.muse.version = Some("  ".into());
        assert_eq!(discovered_version(&state, "muse"), None);
        state.codex.version = None;
        assert_eq!(discovered_version(&state, "codex-cli"), None);
    }

    #[test]
    fn a_slow_or_broken_opencode_is_never_called_not_installed() {
        use crate::runtime::opencode_check::Fault;
        let exe = std::env::current_exe().unwrap();
        let mut state = crate::providers::State::default();
        assert_eq!(problem(&state, "opencode"), None);
        for (fault, kind) in [(Fault::Slow, "slow"), (Fault::Broken("it is version 1".into()), "broken")] {
            state.opencode_fault = Some((exe.clone(), fault));
            let (got, text) = problem(&state, "opencode").unwrap();
            assert_eq!(got, kind);
            assert!(!text.contains("not installed"), "{text}");
            assert_eq!(problem(&state, "codex-cli"), None);
        }
        let options = with_problems(&state, vec![json!({ "id": "opencode", "installed": false, "why": "x is not installed" }),
            json!({ "id": "codex-cli", "installed": false, "why": "y is not installed" })]);
        assert_eq!(options[0]["problem"], "broken");
        assert!(options[0]["why"].as_str().unwrap().contains("it is version 1"));
        assert_eq!(options[1]["why"], "y is not installed");
        assert!(options[1].get("problem").is_none());
    }

    #[test]
    fn every_selectable_harness_names_its_providers() {
        for h in ALL {
            assert!(!h.providers.is_empty(), "{}", h.id);
        }
        let or: Vec<&str> = selectable_for(catalog::OPENROUTER).iter().map(|h| h.id).collect();
        assert_eq!(or, ["claude-code", "codex-cli", "opencode"]);
        assert!(selectable_for(catalog::GOOGLE).is_empty());
        assert_eq!(label("codex-cli"), "Codex");
        assert_eq!(label("nope"), "nope");
    }
}
