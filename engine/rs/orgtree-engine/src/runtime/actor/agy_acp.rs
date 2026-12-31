//! Actor-side Antigravity ACP driver integration: launch/reuse/in-place switch,
//! session event mapping, native mid-turn steering custody, non-destructive
//! cancel escalation, in-session effort, `/compact`, and inline image blocks.

use super::*;
use crate::runtime::agy_acp::{self, AgyAcpProc, SessionEvent, SpawnError};

/// Image attachments formatted as ACP `{"type":"image","mimeType",...,"data"}`
/// prompt blocks (Handoff §6.2; same formats and 5 MiB cap as `images_for`).
#[nolog]
pub(super) fn acp_images_for(mails: &[Mail]) -> Vec<Value> {
    use base64::Engine as _;
    let mut out = Vec::new();
    for (path, mime) in attached_pictures(mails) {
        if let Ok(bytes) = std::fs::read(path) {
            if bytes.len() < 5 * 1024 * 1024 {
                out.push(json!({
                    "type": "image",
                    "mimeType": mime,
                    "data": base64::engine::general_purpose::STANDARD.encode(bytes)
                }));
            }
        }
    }
    out
}

/// The recordings given as sound (`attached_sound::give` marked them), as prompt blocks.
#[nolog]
pub(super) fn acp_sounds_for(mails: &[Mail]) -> Vec<Value> {
    mails.iter().flat_map(|m| crate::runtime::attached_sound::acp_blocks(&m.attachments)).collect()
}

/// What a running turn's delivery gives as itself, as prompt blocks.
#[nolog]
fn acp_given_media(mails: &[Mail]) -> Vec<Value> {
    let mut media = acp_images_for(&given_pictures(mails));
    media.extend(acp_sounds_for(mails));
    media
}

/// Pure eligibility predicate for idle in-place Antigravity ACP reconfigure
/// (`Actor::try_agy_acp_inplace_reconfigure`). A stale default Antigravity
/// sign-in (`agy_login_stale`) always returns `false` so the old login's warm
/// process is closed and replaced instead of reused.
#[nolog]
pub(super) fn acp_inplace_reconfigure_allowed(
    in_turn: bool,
    stopping: bool,
    agy_login_stale: bool,
    is_agy_acp: bool,
    alive: bool,
    hosted_matches: bool,
    same_but_model: bool,
) -> bool {
    !in_turn
        && !stopping
        && !agy_login_stale
        && is_agy_acp
        && alive
        && hosted_matches
        && same_but_model
}

#[nolog]
impl Actor {
    /// Start, reuse, or in-place switch an `AgyAcpProc` for `ctx`.
    pub(super) async fn ensure_agy_acp(
        &mut self,
        ctx: &Ctx,
        exe: &std::path::Path,
        login: &crate::providers::agy_auth::Login,
        stamp: crate::providers::agy_auth::Stamp,
        want: Option<u32>,
        plan: &mut Plan,
    ) -> std::result::Result<(), SpawnError> {
        let wanted_model = self.engine.catalog.antigravity_model(&ctx.tier, &ctx.model, &ctx.effort);
        let wanted_effort = self.engine.catalog.antigravity_effort(&ctx.tier, &ctx.effort).to_string();

        // 1. Exact warm reuse (same stamp, fingerprint, effort, host, alive).
        let exact_reuse = match self.proc.as_mut() {
            Some(p) => {
                matches!(&*p, Proc::AgyAcp(a) if a.auth_stamp == stamp)
                    && self.proc_print.as_ref() == Some(&plan.print)
                    && self.proc_effort.as_deref() == Some(ctx.effort.as_str())
                    && !self.reconfigured
                    && !self.agy_login_stale
                    && p.alive()
                    && p.hosted_in() == want
            }
            None => false,
        };
        if exact_reuse {
            return Ok(());
        }

        // 2. In-place model/effort switch on an already-warm ACP process (Q5 / Handoff §6.3):
        //    keep the exact same PID and session when only `model` (and/or effort) changed.
        let can_inplace = match self.proc.as_mut() {
            Some(p) => {
                matches!(&*p, Proc::AgyAcp(a) if a.auth_stamp == stamp)
                    && !self.agy_login_stale
                    && p.alive()
                    && p.hosted_in() == want
                    && self.proc_print.as_ref().is_some_and(|prev| prev.same_but_model(&plan.print))
            }
            None => false,
        };
        if can_inplace {
            if let Some(Proc::AgyAcp(p)) = self.proc.as_mut() {
                if p.model != wanted_model || p.effort.as_deref() != Some(wanted_effort.as_str()) {
                    p.select_model_and_effort(&wanted_model, Some(&wanted_effort)).await?;
                }
                agyrt::write_identity_rules_for(&ctx.scratch, &plan.identity, plan.rules_len)
                    .map_err(SpawnError::Fatal)?;
                self.proc_print = Some(plan.print.clone());
                self.proc_notes = Some(plan.notes.clone());
                self.proc_effort = Some(ctx.effort.clone());
                self.reconfigured = false;
                if self.init.is_object() {
                    self.init["model"] = json!(wanted_model);
                }
                self.publish();
                return Ok(());
            }
        }

        // 3. Fresh ACP launch.
        self.close_proc().await;
        self.reconfigured = false;
        self.agy_login_stale = false;
        std::fs::create_dir_all(&ctx.scratch).map_err(|e| SpawnError::Fatal(e.into()))?;
        if agyrt::migrate_generated_identity(&ctx.scratch).map_err(SpawnError::Fatal)? {
            *plan = self.plan(ctx);
        }
        let skill_use = self.skill_use(ctx, plan).await.map_err(SpawnError::Fatal)?;
        let tools = &ctx.effective["tools"];
        let on = |k: &str| tools.get(k).and_then(Value::as_bool).unwrap_or(true);
        let pm = ctx.effective["permission_mode"].as_str().unwrap_or("acceptEdits");
        let servers = plan.mcp["mcpServers"].as_object().cloned().unwrap_or_default();
        let granted: Map<String, Value> = servers.into_iter().filter(|(k, _)| k != "orgtree").collect();
        let conversation = ctx
            .session_id
            .clone()
            .filter(|_| ctx.session_provider.as_deref() == Some(catalog::GOOGLE));
        let carried = match &conversation {
            Some(id) => self.carried_session().await.as_deref() == Some(id.as_str()),
            None => false,
        };
        let spec = AgySpec {
            exe: exe.to_path_buf(),
            cwd: ctx.scratch.clone(),
            model: wanted_model,
            effort: Some(wanted_effort),
            conversation: conversation.clone(),
            identity: plan.identity.clone(),
            notes_from: plan.rules_len,
            servers: granted,
            bash: on("bash"),
            edit: on("edit") && pm != "plan",
            web: on("web"),
            subagents: on("subagents"),
            env: {
                let mut env = self.engine.credential_bridge.environment(&self.engine, self.id, self.org_id, ctx.generation);
                env.extend(vec![
                    ("ORGTREE_AGENT".into(), ctx.name.clone()),
                    ("ORGTREE_NODE".into(), ctx.name.clone()),
                    ("ORGTREE_ORG".into(), ctx.org_slug.clone()),
                ]);
                env
            },
            turn_timeout_s: self.engine.settings.turn_timeout_s(),
            host: want,
            login: login.clone(),
        };
        plan.skills.workspace(&ctx.scratch).map_err(SpawnError::Fatal)?;
        let caller = Caller {
            org_id: self.org_id,
            org_slug: ctx.org_slug.clone(),
            agent_id: self.id,
            name: ctx.name.clone(),
        };
        let mut proc = AgyAcpProc::spawn(
            self.engine.clone(),
            spec,
            caller,
            self.tx.clone(),
            stamp,
        )
        .await?;

        if carried {
            self.settle_carried_session(
                proc.lost_session
                    .then_some("its carried Antigravity conversation could not be resumed here"),
            )
            .await;
        } else if proc.lost_session {
            self.flag_handoff("its previous Antigravity conversation could not be resumed").await;
        }

        if conversation.as_deref() != Some(proc.session_id.as_str()) {
            let recorded: Result<()> = async {
                let client = self.engine.db.get().await?;
                let changed = client
                    .execute(
                        "UPDATE ot.agents SET session_id = $2, provider = $3 WHERE id = $1 AND session_id IS DISTINCT FROM $2",
                        &[&self.id, &proc.session_id, &catalog::GOOGLE],
                    )
                    .await?;
                if changed > 0 {
                    client
                        .execute(
                            "INSERT INTO ot.agent_sessions (agent_id, generation, provider, session_id) VALUES ($1, $2, $3, $4)",
                            &[&self.id, &ctx.generation, &catalog::GOOGLE, &proc.session_id],
                        )
                        .await?;
                }
                Ok(())
            }
            .await;
            if let Err(e) = recorded {
                proc.close().await;
                return Err(SpawnError::Fatal(e));
            }
        }

        self.engine.credential_bridge.bind(self.id, proc.pid);
        crate::providers::skills::retention::remember(&self.engine, self.id, &skill_use, Some(&proc.session_id)).await;
        self.proc_skills = Some(skill_use);
        crate::providers::skills::retention::schedule(&self.engine);
        self.init = json!({
            "model": proc.model,
            "session": proc.session_id,
            "harness": "antigravity",
            "transport": "acp",
            "protocol": "ACP1",
            "version": proc.caps.version,
            "mcp_handshake_observed": proc.mcp_observed,
        });
        self.agy_steer_dir = None;
        self.proc = Some(Proc::AgyAcp(proc));
        self.agy_login_stale = false;
        self.proc_print = Some(plan.print.clone());
        self.proc_notes = Some(plan.notes.clone());
        self.proc_effort = Some(ctx.effort.clone());
        self.provider = ctx.provider.clone();
        self.mcp = McpState {
            state: Some("ready".into()),
            last_turn_count: self.mcp.last_turn_count,
            ..McpState::default()
        };
        self.publish();
        Ok(())
    }

    /// Attempt an idle in-place model/effort switch on a live `Proc::AgyAcp`
    /// without restarting the process. Returns `true` when handled in place.
    pub(super) async fn try_agy_acp_inplace_reconfigure(&mut self) -> bool {
        if self.turn.is_some()
            || self.stopping
            || self.agy_login_stale
            || !matches!(self.proc, Some(Proc::AgyAcp(_)))
        {
            return false;
        }
        let Ok(ctx) = self.load_ctx().await else { return false };
        if ctx.provider != catalog::GOOGLE
            || agy_acp::effective_transport(&self.engine, &ctx.tier, &ctx.agy_extra) != "acp"
        {
            return false;
        }
        let want = self.want_hosted(&ctx);
        let plan = self.plan(&ctx);
        let eligible = match self.proc.as_mut() {
            Some(p) => acp_inplace_reconfigure_allowed(
                self.turn.is_some(),
                self.stopping,
                self.agy_login_stale,
                matches!(p, Proc::AgyAcp(_)),
                p.alive(),
                p.hosted_in() == want,
                self.proc_print.as_ref().is_some_and(|prev| prev.same_but_model(&plan.print)),
            ),
            None => false,
        };
        if !eligible {
            return false;
        }
        let wanted_model = self.engine.catalog.antigravity_model(&ctx.tier, &ctx.model, &ctx.effort);
        let wanted_effort = self.engine.catalog.antigravity_effort(&ctx.tier, &ctx.effort).to_string();
        let applied = match self.proc.as_mut() {
            Some(Proc::AgyAcp(p)) => p.select_model_and_effort(&wanted_model, Some(&wanted_effort)).await,
            _ => return false,
        };
        match applied {
            Ok(()) => {
                if let Err(e) = agyrt::write_identity_rules_for(&ctx.scratch, &plan.identity, plan.rules_len) {
                    tracing::warn!(agent = %self.name, error = %format!("{e:#}"), "failed to refresh identity rules on in-place ACP model switch");
                    return false;
                }
                self.proc_print = Some(plan.print);
                self.proc_notes = Some(plan.notes);
                self.proc_effort = Some(ctx.effort);
                self.reconfigured = false;
                if self.init.is_object() {
                    self.init["model"] = json!(wanted_model);
                }
                tracing::info!(agent = %self.name, model = %wanted_model, "Antigravity ACP model switched in place on warm process");
                true
            }
            Err(SpawnError::Fallback(reason)) => {
                tracing::info!(agent = %self.name, %reason, "in-place ACP model switch requires respawn/fallback");
                false
            }
            Err(SpawnError::Fatal(e)) => {
                tracing::warn!(agent = %self.name, error = %format!("{e:#}"), "in-place ACP model switch refused; marking process for replacement");
                false
            }
        }
    }

    /// Handle a saved effort change on a running or idle `Proc::AgyAcp`.
    /// Returns `Some(reply)` if this actor currently holds a `Proc::AgyAcp`.
    pub(super) async fn agy_acp_effort_saved(&mut self, ctx: &Ctx, level: &str) -> Option<Value> {
        if !matches!(self.proc, Some(Proc::AgyAcp(_))) {
            return None;
        }
        if self.agy_login_stale {
            self.reconfigured = true;
            return Some(json!({
                "delivery": "next_turn",
                "effort": level,
                "reason": "the Antigravity sign-in changed; the process will restart on the next turn"
            }));
        }
        let wanted = self.engine.catalog.antigravity_effort(&ctx.tier, level).to_string();
        let running = self.turn.is_some();
        let (alive, offered) = match self.proc.as_mut() {
            Some(Proc::AgyAcp(p)) => (p.alive(), p.offers_effort(&wanted)),
            _ => return None,
        };
        if !alive {
            self.reconfigured = true;
            return Some(json!({
                "delivery": "next_turn",
                "effort": level,
                "reason": "the Antigravity ACP process has exited"
            }));
        }
        if !offered {
            self.reconfigured = true;
            return Some(json!({
                "delivery": "next_turn",
                "effort": level,
                "reason": format!("Antigravity ACP does not offer effort level '{wanted}' for {}", ctx.model)
            }));
        }
        let res = match self.proc.as_mut() {
            Some(Proc::AgyAcp(p)) => p.select_effort(&wanted).await,
            _ => return None,
        };
        match res {
            Ok(()) => {
                if running {
                    self.pending_effort = Some(level.to_string());
                    if let Some(t) = self.turn.as_mut() {
                        t.agy_acp_applied_effort = Some(level.to_string());
                    }
                    tracing::info!(agent = %self.name, effort = %level, "Antigravity ACP effort sent mid-turn; applies from next turn");
                    Some(json!({
                        "delivery": "next_turn",
                        "effort": level,
                        "reason": "Antigravity ACP accepted the effort change; it applies from the next turn"
                    }))
                } else {
                    self.proc_effort = Some(level.to_string());
                    tracing::info!(agent = %self.name, effort = %level, "Antigravity ACP effort applied in place while idle");
                    Some(json!({ "delivery": "sent", "effort": level }))
                }
            }
            Err(e) => {
                self.reconfigured = true;
                Some(json!({
                    "delivery": "next_turn",
                    "effort": level,
                    "reason": format!("{e:#}")
                }))
            }
        }
    }

    /// Mid-turn native ACP steering: claim one ordered batch (respecting DND,
    /// urgent, passive notices, and 32-carrier cap) and send ONE `session/prompt`
    /// at a time. Waits for `SteerAccepted` before chaining any next batch.
    pub(super) async fn steer_agy_acp(&mut self) -> Result<()> {
        const AGY_ACP_STEER_MAX_MAILS: usize = 32;
        let Some((turn_id, Some(acp_turn))) = self
            .turn
            .as_ref()
            .filter(|t| t.agy_acp && t.agy_acp_steer.is_none() && !t.compact)
            .map(|t| (t.id, t.codex_turn.clone()))
        else {
            return Ok(());
        };
        if !matches!(self.proc, Some(Proc::AgyAcp(_))) {
            return Ok(());
        }
        let Some(MidturnBatch { raw, batch, reaction_ids, reaction_rows }) = self
            .prepare_midturn_batch_capped(turn_id, Some(AGY_ACP_STEER_MAX_MAILS))
            .await?
        else {
            return Ok(());
        };
        let ids: Vec<i64> = raw.iter().filter_map(|m| m["id"].as_i64()).collect();
        if let Some(guard) = crate::runtime::watchdogs::events::alert_turn(&self.engine, self.org_id, self.id, &self.name, &raw) {
            if let Some(t) = self.turn.as_mut() {
                t.alert_turn = Some(guard);
            }
        }
        let tokens = self.sent_tokens(&batch.text, batch.own.clone(), batch.extras.clone()).await;
        let steer_id = steer_handoff_id(turn_id, &ids, &reaction_ids);
        let steered = match self.proc.as_ref() {
            Some(Proc::AgyAcp(p)) => p.steer(&acp_turn, &steer_id, &batch.text, acp_given_media(&batch.mail)).await,
            _ => Err(anyhow!("no Antigravity ACP process")),
        };
        if let Err(e) = steered {
            tracing::info!(agent = %self.name, error = %format!("{e:#}"), "Antigravity ACP turn did not accept steer; returning mail cleanly to pending");
            if !ids.is_empty() {
                let client = self.engine.db.get().await?;
                client
                    .execute(
                        "UPDATE ot.mail SET state = 'pending', turn_id = NULL WHERE id = ANY($1) AND turn_id = $2 AND state = 'delivering'",
                        &[&ids, &turn_id],
                    )
                    .await?;
            }
            if !reaction_ids.is_empty() {
                let _ = crate::domain::reactions::release_claimed_notice_ids(&self.engine, turn_id, &reaction_ids).await;
            }
            return Ok(());
        }
        if let Some(t) = self.turn.as_mut() {
            t.agy_acp_steer = Some(AgySteer { id: steer_id, mail_ids: ids, raw, tokens, reaction_ids, reaction_rows });
        }
        Ok(())
    }

    /// Rule 4 / Q6 settlement at turn end: if an Antigravity ACP steer remained
    /// in flight without a Rule 2 receipt (turn cancelled before takeover, crash,
    /// or EOF), return its mails to `pending` marked `agy_acp_ambiguous = true`
    /// so redelivery carries the `uncertain_mid_turn` banner.
    pub(super) async fn settle_agy_acp_steer(&mut self) -> Result<bool> {
        let Some((turn_id, ids, reaction_ids)) = self
            .turn
            .as_ref()
            .and_then(|t| t.agy_acp_steer.as_ref().map(|s| (t.id, s.mail_ids.clone(), s.reaction_ids.clone())))
        else {
            return Ok(false);
        };
        if !ids.is_empty() {
            let client = self.engine.db.get().await?;
            client
                .execute(
                    "UPDATE ot.mail
                        SET state = 'pending',
                            turn_id = NULL,
                            extra = extra || '{\"agy_acp_ambiguous\":true}'::jsonb
                      WHERE id = ANY($1) AND turn_id = $2 AND state = 'delivering'",
                    &[&ids, &turn_id],
                )
                .await?;
            drop(client);
        }
        if !reaction_ids.is_empty() {
            crate::domain::reactions::release_claimed_notice_ids(&self.engine, turn_id, &reaction_ids).await?;
        }
        if let Some(t) = self.turn.as_mut() {
            t.agy_acp_steer = None;
        }
        Ok(true)
    }

    /// Cancel grace elapsed without `session/prompt` answering `cancelled`:
    /// stop the process through `stop_gracefully` (recording durable `codex_kills`)
    /// and end the interrupted turn cleanly.
    pub(super) async fn agy_acp_cancel_timeout(&mut self) -> Result<()> {
        if let Some(t) = self.turn.as_mut() {
            t.agy_acp_cancel_due = None;
            t.killed = true;
        }
        tracing::warn!(agent = %self.name, "Antigravity ACP did not answer session/cancel within grace; escalating to graceful stop");
        self.close_proc_with_reason("Antigravity ACP cancel grace elapsed").await;
        self.end_turn(None, Value::Null).await
    }

    /// Native `/compact` slash command on an idle Antigravity ACP seat.
    pub(super) async fn agy_acp_command(
        &mut self,
        ctx: &Ctx,
        _text: &str,
        compact: bool,
        admitted_at: DateTime<Utc>,
    ) -> Result<Value> {
        if !compact {
            return Ok(json!({
                "supported": false,
                "started": false,
                "reason": "an Antigravity ACP agent takes /compact only; other slash commands are Claude Code's"
            }));
        }
        if agy_acp::effective_transport(&self.engine, &ctx.tier, &ctx.agy_extra) != "acp" {
            let reason = crate::domain::compaction::normal_compact_capability(&ctx.provider, Some("antigravity"))["reason"].clone();
            return Ok(json!({ "supported": false, "started": false, "reason": reason }));
        }
        if ctx.state != "live" || ctx.halted || ctx.killswitch {
            return Ok(json!({ "started": false, "reason": "this agent is not running (retired, halted or stopped)" }));
        }
        if ctx.session_id.is_none() {
            return Ok(json!({ "started": false, "reason": "this agent has no conversation to compact yet" }));
        }
        self.ensure_proc(ctx).await?;
        let acp_turn = match self.proc.as_ref() {
            Some(Proc::AgyAcp(p)) => match p.start_compact() {
                Ok(id) => id,
                Err(e) => return Ok(json!({ "started": false, "reason": format!("Antigravity ACP refused /compact: {e:#}") })),
            },
            _ => {
                return Ok(json!({
                    "supported": false,
                    "started": false,
                    "reason": "Antigravity fell back to stream-json; normal compaction requires ACP"
                }));
            }
        };
        let client = self.engine.db.get().await?;
        let turn_id: i64 = client
            .query_one(
                "INSERT INTO ot.turns (agent_id, started_at, sent_at, account, model) VALUES ($1, now(), now(), $2, $3) RETURNING id",
                &[&self.id, &ctx.account, &ctx.model],
            )
            .await?
            .get(0);
        drop(client);
        let mut turn = Turn::new(turn_id, true);
        turn.admitted_at = admitted_at;
        turn.serving_account = self.serving_account_of(ctx);
        turn.serving_provider = ctx.provider.clone();
        turn.serving_tier = ctx.tier.clone();
        turn.activity = true;
        turn.agy_acp = true;
        turn.codex_turn = Some(acp_turn);
        self.begin_turn(turn);
        self.compact_start().await?;
        self.note_state(Some(admitted_at)).await;
        self.activity = Some(("compacting".into(), None));
        self.publish();
        self.stream("text", json!({}));
        Ok(json!({ "started": true }))
    }

    /// Handle one typed `SessionEvent` from `AgyAcpProc`.
    pub(super) async fn on_agy_acp(&mut self, event: SessionEvent) -> Result<()> {
        match event {
            SessionEvent::AuthRefused { reason } => {
                self.kill_proc().await;
                if self.turn.is_some() {
                    self.end_turn(Some(reason), json!({ "agy": true })).await?;
                }
            }
            SessionEvent::Ended(_) => {
                // `AgentMsg::ProcExited` follows immediately on the actor channel
                // and runs the full `on_exit` lifecycle (exit status, session-end
                // check, P34 retry, and ambiguous steer settlement).
            }
            SessionEvent::UnsolicitedUpdate { count, kind } => {
                tracing::warn!(agent = %self.name, count, kind = %kind, "Antigravity ACP sent unsolicited updates while no turn was running");
                if let Err(e) = crate::domain::runtime_notices::agy_acp_unsolicited(&self.engine, self.org_id, self.id, &kind).await {
                    tracing::warn!(agent = %self.name, error = %format!("{e:#}"), "could not send unsolicited ACP update notice");
                }
            }
            SessionEvent::PermissionDenied { tool, arg, reason } => {
                self.finish_acp_blocks().await;
                if let Some(t) = self.turn.as_mut() {
                    t.last_event = Instant::now();
                    t.denials.push(json!({ "tool": tool, "arg": convo::tool_arg(&tool, &arg) }));
                }
                let row = json!({
                    "role": "system",
                    "kind": "permission",
                    "text": format!("Permission backstop rejected `{tool}` ({reason}); Antigravity ended the turn."),
                    "ts": now_iso(),
                    "tokens": token_counts::not_counted(token_counts::NOT_SENT),
                });
                let client = self.engine.db.get().await?;
                self.convo.append(&client, row).await?;
                drop(client);
                self.stream("transcript", json!({}));
            }
            SessionEvent::SteerAccepted { turn: ev_turn, steer_id, .. } => {
                let matches_steer = self
                    .turn
                    .as_ref()
                    .is_some_and(|t| {
                        t.codex_turn.as_deref() == Some(ev_turn.as_str())
                            && t.agy_acp_steer.as_ref().map(|s| s.id.as_str()) == Some(steer_id.as_str())
                    });
                if !matches_steer {
                    return Ok(());
                }
                self.finish_acp_blocks().await;
                let taken = self.turn.as_mut().and_then(|t| {
                    if t.agy_acp_steer.as_ref().map(|s| s.id.as_str()) == Some(steer_id.as_str()) {
                        t.last_event = Instant::now();
                        t.activity = true;
                        t.agy_acp_usage.on_steer_accepted();
                        t.agy_on_input_delivered(Utc::now());
                        t.codex_row = None;
                        t.acp_text = None;
                        t.sound = t.agy_acp_steer.as_ref().is_some_and(|s| given_sound(&s.raw));
                        t.agy_acp_steer.take().map(|s| (t.id, s))
                    } else {
                        None
                    }
                });
                let Some((turn_id, steer)) = taken else {
                    return Ok(());
                };
                let client = self.engine.db.get().await?;
                let mut row = mail_row_with_reactions(&steer.raw, &steer.reaction_rows, Some("Delivered into the running turn."));
                row["tokens"] = steer.tokens;
                let seq = self.convo.append(&client, row.clone()).await?;
                if !steer.mail_ids.is_empty() {
                    let delivered = crate::domain::mail::acknowledge(&self.engine, &client, self.id, turn_id, &steer.mail_ids).await?;
                    crate::runtime::watchdogs::events::mail_delivered(&self.engine, self.org_id, self.id, delivered);
                }
                if !steer.reaction_ids.is_empty() {
                    let _ = crate::domain::reactions::acknowledge_notice_ids(&**client, turn_id, &steer.reaction_ids).await;
                }
                drop(client);
                let mut committed = row;
                committed["seq"] = json!(seq);
                committed["row_id"] = json!(format!("r{seq}"));
                committed["event_id"] = json!(format!("e{seq}"));
                self.changed(vec![Change::Mailbox(self.id)]);
                self.stream("steered", json!({ "committed_row": committed }));
                self.steer_since = None;
                self.continue_released_mail().await?;
                // Chain next pending mid-turn batch strictly AFTER this receipt (DND gated).
                let client = self.engine.db.get().await?;
                let dnd_row = client
                    .query_one(
                        "SELECT ot.agent_dnd($1), EXISTS (SELECT 1 FROM ot.mail WHERE recipient_agent_id=$1 AND state='pending' AND urgent)",
                        &[&self.id],
                    )
                    .await?;
                drop(client);
                if crate::domain::dnd::may_steer(dnd_row.get(0), dnd_row.get(1)) {
                    self.steer_agy_acp().await?;
                }
            }
            SessionEvent::SteerRefused { turn: ev_turn, steer_id, reason } => {
                let matches_turn = self
                    .turn
                    .as_ref()
                    .and_then(|t| t.codex_turn.as_deref())
                    == Some(ev_turn.as_str());
                if !matches_turn {
                    return Ok(());
                }
                let taken = self.turn.as_mut().and_then(|t| {
                    if t.agy_acp_steer.as_ref().map(|s| s.id.as_str()) == Some(steer_id.as_str()) {
                        t.agy_acp_steer.take().map(|s| (t.id, s.mail_ids, s.reaction_ids))
                    } else {
                        None
                    }
                });
                if let Some((turn_id, ids, reaction_ids)) = taken {
                    tracing::info!(agent = %self.name, %reason, "Antigravity ACP refused steer; returning mail cleanly to pending");
                    if !ids.is_empty() {
                        let client = self.engine.db.get().await?;
                        client
                            .execute(
                                "UPDATE ot.mail SET state = 'pending', turn_id = NULL WHERE id = ANY($1) AND turn_id = $2 AND state = 'delivering'",
                                &[&ids, &turn_id],
                            )
                            .await?;
                        drop(client);
                    }
                    if !reaction_ids.is_empty() {
                        let _ = crate::domain::reactions::release_claimed_notice_ids(&self.engine, turn_id, &reaction_ids).await;
                    }
                    self.changed(vec![Change::Mailbox(self.id)]);
                }
            }
            SessionEvent::TurnFinished { turn: ev_turn, result, ambiguous_steer: _ } => {
                let matches_turn = self
                    .turn
                    .as_ref()
                    .and_then(|t| t.codex_turn.as_deref())
                    == Some(ev_turn.as_str());
                if !matches_turn {
                    return Ok(());
                }
                let model = match self.proc.as_ref() {
                    Some(Proc::AgyAcp(p)) => p.model.clone(),
                    _ => String::new(),
                };
                if let Some(t) = self.turn.as_mut() {
                    t.last_event = Instant::now();
                    t.agy_acp_cancel_due = None;
                    if let Some(applied) = t.agy_acp_applied_effort.take() {
                        self.proc_effort = Some(applied);
                    }
                }
                let (is_compact, interrupted) = self
                    .turn
                    .as_ref()
                    .map(|t| (t.compact, t.interrupted))
                    .unwrap_or((false, false));
                match result {
                    Ok(outcome) => {
                        if let Some(t) = self.turn.as_mut() {
                            let priced = !self.engine.catalog.antigravity_claude(&t.serving_tier);
                            t.usage = t.agy_acp_usage.finalize_with(&self.engine.catalog, &outcome.prompt_usages, &model, priced);
                        }
                        // the turn's last assistant text, where the CLI leaves
                        // an API error it did not fail the request with
                        let last_text = self.turn.as_ref().and_then(|t| {
                            t.acp_text_body()
                                .filter(|s| !s.trim().is_empty())
                                .map(str::to_string)
                                .or_else(|| {
                                    let mid = t.acp_text.as_deref()?;
                                    t.rows.get(mid)?.1["text"].as_str().map(str::to_string)
                                })
                        });
                        let last_chunk = self.turn.as_ref().and_then(|t| t.acp_last_text_chunk.clone());
                        let error = agyrt::acp_stop_error(&outcome.stop_reason, interrupted, last_text.as_deref(), last_chunk.as_deref());
                        let clean_end = outcome.stop_reason == "end_turn" && error.is_none();
                        if clean_end {
                            self.finish_acp_blocks().await;
                        }
                        let mut calibrate_candidate: Option<(String, u64)> = None;
                        if let Some(t) = self.turn.as_mut() {
                            if clean_end && t.agy_acp_usage.total_thought_tokens == 0 {
                                if let (Some(out), Some(mid)) = (t.usage["output"].as_u64().filter(|&n| n > 0), t.acp_text.as_deref()) {
                                    if let Some((_, row)) = t.rows.get(mid) {
                                        if let Some(txt) = row["text"].as_str().filter(|s| !s.is_empty()) {
                                            calibrate_candidate = Some((txt.to_string(), out));
                                        }
                                    }
                                }
                            }
                        }
                        if let Some((txt, out)) = calibrate_candidate {
                            token_counts::calibrate(Harness::Agy, txt, out).await;
                        }
                        if is_compact {
                            if error.is_none() {
                                self.compact_close("done", Value::Null).await?;
                                crate::domain::runtime_notices::compacted(&self.engine, self.org_id, self.id, false).await?;
                            } else {
                                self.compact_close("failed", Value::Null).await?;
                            }
                        }
                        self.end_turn(error, json!({ "agy": true })).await?;
                    }
                    Err(e) => {
                        if is_compact {
                            let _ = self.compact_close("failed", Value::Null).await;
                        }
                        let msg = format!("{e:#}");
                        if agy_acp::is_auth_error(&msg) {
                            let ctx_login = self.load_ctx().await.ok().map(|c| self.agy_login(&c));
                            if let (Some(login), Some(Proc::AgyAcp(p))) = (ctx_login, self.proc.as_ref()) {
                                if crate::providers::agy_auth::auth_prompt(msg.as_bytes()) {
                                    crate::providers::agy_auth::refuse_prompted_for(
                                        &self.engine,
                                        &login,
                                        p.auth_stamp,
                                    );
                                } else {
                                    crate::providers::agy_auth::refuse_for(
                                        &self.engine,
                                        &login,
                                        p.auth_stamp,
                                        crate::providers::agy_auth::Refusal::Untrusted,
                                    );
                                }
                            }
                            self.kill_proc().await;
                            self.end_turn(Some(agy_acp::AUTH_REFUSED_MSG.to_string()), json!({ "agy": true })).await?;
                        } else {
                            self.end_turn(Some(gist(&msg, 600)), json!({ "agy": true })).await?;
                        }
                    }
                }
            }
            SessionEvent::Update { turn: ev_turn, update } => {
                let matches_turn = self
                    .turn
                    .as_ref()
                    .and_then(|t| t.codex_turn.as_deref())
                    == Some(ev_turn.as_str());
                if !matches_turn {
                    return Ok(());
                }
                if let Some(t) = self.turn.as_mut() {
                    t.last_event = Instant::now();
                }
                self.on_agy_acp_update(&update).await?;
            }
        }
        Ok(())
    }

    /// Close the open thought and text block and save each as one row. A failed save never stops the
    /// caller: the event behind it (a tool call, a mail receipt, the turn's end) is still processed, the
    /// block stays in `Turn::acp_unsaved`, and the next block boundary or the turn's end saves it.
    #[nolog]
    pub(super) async fn finish_acp_blocks(&mut self) {
        let Some(t) = self.turn.as_mut() else { return };
        let closed = t.close_acp_blocks();
        if !t.acp_unsaved.is_empty() {
            self.save_acp_blocks().await;
        } else if closed {
            self.stream("transcript", json!({}));
        }
    }

    /// Save the finished blocks in order. A refused save is tried once more at once, so that a passing
    /// fault leaves the order as it was. True when none is left.
    #[nolog]
    pub(super) async fn save_acp_blocks(&mut self) -> bool {
        let mut refused = false;
        while let Some(row) = self.turn.as_ref().and_then(|t| t.acp_unsaved.first()).map(|b| b.row.clone()) {
            let saved = match self.engine.db.get().await {
                Ok(client) => self.convo.append(&client, row).await.ok(),
                Err(_) => {
                    refused = true;
                    None
                }
            };
            let Some(seq) = saved else {
                // no error text: a database error can quote the row
                tracing::warn!(agent = %self.name, again = !refused, "an ACP text or thought could not be saved; it is kept");
                if std::mem::replace(&mut refused, true) {
                    self.show_unsaved_acp_text();
                    return false;
                }
                continue;
            };
            refused = false;
            if let Some(t) = self.turn.as_mut() {
                // what a failed save left on screen
                if t.acp_open_text.is_none() {
                    t.draft.clear();
                    t.draft_order = None;
                }
                if t.acp_block_saved(seq) {
                    self.text_landed().await;
                } else {
                    self.stream("thought", json!({ "thinking_clear": true }));
                }
            }
        }
        true
    }

    /// The text a save failed for stays visible as live text until its row is there.
    #[nolog]
    fn show_unsaved_acp_text(&mut self) {
        let Some(t) = self.turn.as_mut().filter(|t| t.acp_open_text.is_none()) else { return };
        if let Some(text) = t.acp_unsaved.last().and_then(|b| b.row["text"].as_str()).filter(|s| !s.is_empty()) {
            t.draft = text.to_string();
        }
    }

    /// The turn is over: save what is still open or unsaved. Only the open text is unfinished.
    #[nolog]
    pub(super) async fn retain_acp(&mut self) -> Result<()> {
        let Some(t) = self.turn.as_mut() else { return Ok(()) };
        let partial = t.acp_open_text.is_some().then(|| t.incomplete_response(&now_iso())).flatten();
        let left = t.acp_open_text.take().is_some() || !t.draft.is_empty();
        t.draft.clear();
        t.draft_order = None;
        t.draft_key = None;
        t.close_acp_blocks();
        if let Some(row) = partial {
            let id = row["assistant_id"].as_str().unwrap_or_default().to_string();
            t.acp_unsaved.push(super::AcpBlock { id, row, epoch: t.agy_input_epoch });
        }
        if t.acp_unsaved.is_empty() {
            if left {
                self.stream("transcript", json!({}));
            }
            return Ok(());
        }
        if self.save_acp_blocks().await {
            return Ok(());
        }
        Err(anyhow!("unfinished response save failed"))
    }

    /// One streamed piece of a thought, live until the thought ends.
    #[nolog]
    pub(super) async fn on_acp_thought(&mut self, update: &Value) {
        if update["content"]["text"].as_str().is_none_or(str::is_empty) {
            return;
        }
        // text always ends here; a thought only when another one starts
        if self.turn.as_ref().is_some_and(|t| t.acp_open_text.is_some() || t.acp_thought_ends(update)) {
            self.finish_acp_blocks().await;
        }
        let Some(t) = self.turn.as_mut() else { return };
        t.acp_last_text_chunk = None;
        let (_, frames) = t.observe_acp_thought(update);
        self.set_activity("thinking", None);
        for (kind, extra) in frames {
            self.stream(kind, extra);
        }
    }

    /// One streamed piece of an answer, live until its block ends: saving it here as well would
    /// show it twice.
    #[nolog]
    pub(super) async fn on_acp_text(&mut self, update: &Value) {
        if update["content"]["text"].as_str().is_none_or(str::is_empty) {
            return;
        }
        let raw_id = update["messageId"].as_str();
        if self.turn.as_ref().is_some_and(|t| t.acp_open_text.is_none() || t.acp_text_ends(raw_id)) {
            self.finish_acp_blocks().await;
        }
        // an earlier text still unsaved leaves the live view here: the new one must not join it
        if let Some(t) = self.turn.as_mut().filter(|t| t.acp_open_text.is_none() && !t.draft.is_empty()) {
            t.draft.clear();
            self.stream("transcript", json!({}));
        }
        let Some(chunk) = self.turn.as_mut().and_then(|t| t.observe_acp_text(update)) else { return };
        self.set_activity("writing", None);
        self.stream("delta", json!({ "text": chunk }));
    }

    /// Map one `session/update` payload for an active Antigravity ACP turn.
    #[nolog]
    async fn on_agy_acp_update(&mut self, update: &Value) -> Result<()> {
        match update["sessionUpdate"].as_str().unwrap_or("") {
            "agent_thought_chunk" => self.on_acp_thought(update).await,
            "agent_message_chunk" => self.on_acp_text(update).await,
            "tool_call" | "tool_call_update" => {
                let Some(id) = update["toolCallId"].as_str().filter(|s| !s.is_empty()) else {
                    return Ok(());
                };
                let id = id.to_string();
                self.finish_acp_blocks().await;
                let (raw_name, raw_params, prev_name, status, item_snapshot, live_output) = {
                    let Some(turn) = self.turn.as_mut() else { return Ok(()) };
                    turn.activity = true;
                    turn.acp_last_text_chunk = None;
                    if update["sessionUpdate"] == "tool_call" {
                        turn.acp_text = None;
                    }
                    if turn.acp_items.len() >= 512 && !turn.acp_items.contains_key(&id) {
                        return Err(anyhow!("ACP turn tool count exceeds limit"));
                    }
                    let item = turn.acp_items.entry(id.clone()).or_insert_with(|| json!({}));
                    if let Some(fields) = update.as_object() {
                        for (k, v) in fields {
                            item[k] = v.clone();
                        }
                    }
                    let live_out = update["content"].as_array().map(|a| {
                        a.iter()
                            .filter_map(|v| v.pointer("/content/text").and_then(Value::as_str))
                            .collect::<Vec<_>>()
                            .join("\n")
                    });
                    if update["content"].is_array() {
                        if let Some(content) = item["content"].as_array() {
                            let texts: Vec<_> = content
                                .iter()
                                .filter_map(|v| v.pointer("/content/text").and_then(Value::as_str))
                                .collect();
                            if !texts.is_empty() || content.is_empty() {
                                turn.token_metrics.output(&id, &texts.join("\n"), false, Instant::now());
                            }
                        }
                    }
                    for field in ["rawInput", "rawOutput", "content"] {
                        if item[field].to_string().len() > 64_000 {
                            item[field] = if field == "content" {
                                json!([{ "type": "content", "content": { "type": "text", "text": "[tool output exceeds transcript preview limit]" } }])
                            } else {
                                json!({ "truncated": true, "preview": convo::clip(&item[field].to_string(), 4000).0 })
                            };
                        }
                    }
                    let raw_name = item["name"].as_str().map(str::to_string);
                    let raw_params = item
                        .get("rawInput")
                        .filter(|v| !v.is_null())
                        .or_else(|| item.get("args"))
                        .cloned()
                        .unwrap_or_else(|| json!({}));
                    let status = item["status"].as_str().unwrap_or("in_progress").to_string();
                    let snap = item.clone();
                    let prev_name = turn
                        .agy_active_tools
                        .iter()
                        .find(|a| a.id == id)
                        .map(|a| a.name.clone())
                        .or_else(|| {
                            let key = turn.tools.get(&id)?;
                            let (_, row) = turn.rows.get(key)?;
                            row["tools"]
                                .as_array()?
                                .iter()
                                .find(|c| c["id"].as_str() == Some(id.as_str()))
                                .and_then(|c| c["name"].as_str())
                                .map(str::to_string)
                        });
                    (raw_name, raw_params, prev_name, status, snap, live_out)
                };

                let (name, input) = agyrt::resolve_agy_tool_call(raw_name.as_deref(), &raw_params, prev_name.as_deref());
                if let Some(t) = self.turn.as_mut() {
                    t.agy_on_tool_step(&name);
                }
                let raw_name_for_mail = raw_name.as_deref().unwrap_or(&name);
                let tool_done = matches!(status.as_str(), "completed" | "failed" | "cancelled");
                let tool_failed = matches!(status.as_str(), "failed" | "cancelled");
                let known = self.turn.as_ref().map(|t| t.tools.contains_key(&id)).unwrap_or(false);
                let client = self.engine.db.get().await?;

                if !known {
                    crate::runtime::watchdogs::activity(&self.engine, self.id, &format!("tool_call {name}"));
                    let Some(key) = self.codex_row(&client, &id).await? else { return Ok(()) };
                    let update_row = {
                        let Some(t) = self.turn.as_mut() else { return Ok(()) };
                        let Some((seq, row)) = t.rows.get_mut(&key) else { return Ok(()) };
                        let started_at = Utc::now();
                        if let Some(tools) = row["tools"].as_array_mut() {
                            tools.push(json!({
                                "id": id,
                                "name": name,
                                "arg": convo::tool_arg(&name, &input),
                                "input": input,
                                "started_at": iso(started_at),
                                "refs": convo::tool_refs(&name, &input, None)
                            }));
                        }
                        t.tools.insert(id.clone(), key.clone());
                        if !tool_done {
                            t.agy_active_tools.push(AgyActiveTool {
                                id: id.clone(),
                                name: agyrt::display_tool_name(&name).to_string(),
                                started: Instant::now(),
                                started_at,
                            });
                        }
                        (*seq, row.clone())
                    };
                    self.convo.update(&client, update_row.0, update_row.1).await?;
                    self.set_activity("tool", Some(name.clone()));
                    self.stream("tool", json!({ "id": id }));
                } else if !tool_done {
                    let renamed_chip = {
                        if let Some(t) = self.turn.as_mut() {
                            if let Some(active) = t.agy_active_tools.iter_mut().find(|a| a.id == id) {
                                active.name = agyrt::display_tool_name(&name).to_string();
                            }
                            if name != agyrt::UNNAMED_TOOL {
                                t.tools.get(&id).cloned().and_then(|key| {
                                    let (seq, row) = t.rows.get_mut(&key)?;
                                    let chip = row["tools"].as_array_mut()?.iter_mut().find(|c| c["id"].as_str() == Some(id.as_str()))?;
                                    if chip["name"].as_str() == Some(agyrt::UNNAMED_TOOL) {
                                        chip["name"] = json!(name);
                                        Some((*seq, row.clone()))
                                    } else {
                                        None
                                    }
                                })
                            } else {
                                None
                            }
                        } else {
                            None
                        }
                    };
                    if let Some((seq, row)) = renamed_chip {
                        self.convo.update(&client, seq, row).await?;
                        self.stream("tool", json!({ "id": id }));
                    }
                    self.update_active_input(&client, &id, &name, &input).await?;
                    if let Some(out) = live_output {
                        self.observe_shell_output(&id, &out, false);
                    }
                }

                if tool_done {
                    if let Some(t) = self.turn.as_mut() {
                        t.agy_active_tools.retain(|a| a.id != id);
                    }
                    let result = extract_acp_tool_output(&item_snapshot, &status);
                    let output_tokens = self.output_estimate(&id, Some(&result)).await;
                    let update_row = {
                        let Some(t) = self.turn.as_mut() else { return Ok(()) };
                        if result.starts_with(agyrt::HOOK_DENIED) {
                            t.denials.push(json!({ "tool": name, "arg": convo::tool_arg(&name, &input) }));
                        }
                        let Some(key) = t.tools.get(&id).cloned() else { return Ok(()) };
                        let base_tool = name.rsplit("__").next().unwrap_or(&name);
                        if status == "completed" {
                            crate::runtime::manual_mail::bind_fallback(
                                &t.cards,
                                &mut t.manual_reads,
                                &[&id],
                                raw_name_for_mail,
                                &raw_params,
                                &result,
                            );
                        }
                        let card = convo::take_matching_tool_card(
                            &mut t.cards,
                            &[&id],
                            base_tool,
                            &input,
                            &result,
                            status == "completed",
                        );
                        let Some((seq, row)) = t.rows.get_mut(&key) else { return Ok(()) };
                        let (clipped, truncated) = convo::clip(&result, 4000);
                        if let Some(chips) = row["tools"].as_array_mut() {
                            for chip in chips.iter_mut().filter(|c| c["id"].as_str() == Some(id.as_str())) {
                                if !raw_params.is_null() && !raw_params.as_object().is_some_and(|o| o.is_empty()) {
                                    chip["name"] = json!(name);
                                    chip["arg"] = json!(convo::tool_arg(&name, &input));
                                    chip["input"] = input.clone();
                                } else if chip["name"].as_str() == Some(agyrt::UNNAMED_TOOL) && name != agyrt::UNNAMED_TOOL {
                                    chip["name"] = json!(name);
                                }
                                chip["result"] = json!(clipped);
                                token_counts::apply(chip, output_tokens.as_ref());
                                chip["result_lines"] = json!(result.lines().count());
                                chip["ended_at"] = json!(now_iso());
                                let refs = convo::tool_refs(chip["name"].as_str().unwrap_or(""), &chip["input"], Some(&result));
                                chip["refs"] = refs;
                                if truncated {
                                    chip["truncated"] = json!(true);
                                }
                                if tool_failed {
                                    chip["error"] = json!(gist(&result, 500));
                                }
                                convo::retain_failed_shell_output(chip, &result, tool_failed, false);
                                if let Some(extra) = card.as_ref() {
                                    convo::apply_tool_card(chip, extra);
                                }
                            }
                        }
                        (*seq, row.clone())
                    };
                    self.convo.update(&client, update_row.0, update_row.1).await?;
                    self.settle_manual_mail(&[&id]).await?;
                    self.set_activity("thinking", None);
                    self.stream("tool", json!({}));
                }
                drop(client);
            }
            "usage_update" => {
                let model = match self.proc.as_ref() {
                    Some(Proc::AgyAcp(p)) => p.model.clone(),
                    _ => String::new(),
                };
                if let Some(t) = self.turn.as_mut() {
                    let priced = !self.engine.catalog.antigravity_claude(&t.serving_tier);
                    t.agy_acp_usage.observe_update_with(&self.engine.catalog, update, &model, priced);
                    t.usage = t.agy_acp_usage.current_value();
                }
            }
            "plan" => {
                self.finish_acp_blocks().await;
                if let Some(t) = self.turn.as_mut() {
                    t.acp_last_text_chunk = None;
                }
                let plan: Vec<Value> = update["entries"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .map(|e| json!({ "step": e["content"], "status": e["status"] }))
                    .collect();
                self.on_codex_plan(&json!({ "plan": plan })).await?;
            }
            _ => {}
        }
        Ok(())
    }
}

#[nolog]
fn extract_acp_tool_output(item: &Value, status: &str) -> String {
    if let Some(arr) = item["content"].as_array() {
        let joined: String = arr
            .iter()
            .filter_map(|v| v.pointer("/content/text").and_then(Value::as_str))
            .collect::<Vec<_>>()
            .join("\n");
        if !joined.is_empty() {
            return joined;
        }
    }
    match item.get("rawOutput") {
        Some(Value::String(s)) if !s.is_empty() => s.clone(),
        Some(Value::Object(obj)) => {
            if let Some(s) = obj.get("output").and_then(Value::as_str) {
                s.to_string()
            } else {
                Value::Object(obj.clone()).to_string()
            }
        }
        Some(v) if !v.is_null() => v.to_string(),
        _ => status.to_lowercase(),
    }
}

#[cfg(test)]
mod agy_acp_login_change_tests {
    use super::acp_inplace_reconfigure_allowed;

    #[test]
    fn login_change_disables_acp_inplace_reconfigure_while_keeping_normal_model_switch() {
        assert!(
            acp_inplace_reconfigure_allowed(false, false, false, true, true, true, true),
            "idle ACP model/effort switch with fresh login stays eligible for in-place reconfigure"
        );
        assert!(
            !acp_inplace_reconfigure_allowed(false, false, true, true, true, true, true),
            "Antigravity sign-in change must forbid in-place ACP reconfigure so the old-login process is closed and replaced"
        );
        assert!(!acp_inplace_reconfigure_allowed(true, false, false, true, true, true, true));
        assert!(!acp_inplace_reconfigure_allowed(false, true, false, true, true, true, true));
        assert!(!acp_inplace_reconfigure_allowed(false, false, false, false, true, true, true));
        assert!(!acp_inplace_reconfigure_allowed(false, false, false, true, false, true, true));
        assert!(!acp_inplace_reconfigure_allowed(false, false, false, true, true, false, true));
        assert!(!acp_inplace_reconfigure_allowed(false, false, false, true, true, true, false));
    }

    #[test]
    fn acp_turn_tracks_standalone_error_chunk_only_when_it_is_the_last_update_before_end_turn() {
        let cert_chunk = "\n\u{26a0} Post \"https://daily-cloudcode-pa.googleapis.com/v1internal:streamGenerateContent\": tls: failed to verify certificate: x509: certificate has expired or is not yet valid\n";

        // 1. CLI emits standalone cert error chunk directly before end_turn -> connection error, does NOT set final_text_after_tools.
        let mut t1 = super::Turn::new(1, false);
        t1.observe_acp_text(&serde_json::json!({ "content": { "text": cert_chunk } }));
        assert!(!t1.agy_final_text_after_tools, "standalone CLI error chunk must not count as a completed final answer");
        let err = crate::runtime::agy::acp_stop_error("end_turn", false, t1.acp_text_body(), t1.acp_last_text_chunk.as_deref())
            .expect("standalone cert error chunk directly before end_turn must fail the turn");
        assert!(crate::runtime::agy::looks_like_agy_connection_failure(&err), "{err}");

        // 2. Agent quotes the exact same line inside its own answer (with surrounding text) -> clean finish.
        let mut t2 = super::Turn::new(2, false);
        t2.observe_acp_text(&serde_json::json!({ "content": { "text": "Here is the error the user saw:" } }));
        t2.observe_acp_text(&serde_json::json!({ "content": { "text": cert_chunk } }));
        t2.observe_acp_text(&serde_json::json!({ "content": { "text": "I have diagnosed it." } }));
        assert!(t2.agy_final_text_after_tools);
        assert_eq!(
            crate::runtime::agy::acp_stop_error("end_turn", false, t2.acp_text_body(), t2.acp_last_text_chunk.as_deref()),
            None,
            "quoted error followed by answer prose must end cleanly"
        );

        // 3. Agent quotes the error inside a single multi-line chunk -> clean finish.
        let mut t3 = super::Turn::new(3, false);
        let quoted_single = format!("Quoted error:{cert_chunk}");
        t3.observe_acp_text(&serde_json::json!({ "content": { "text": quoted_single } }));
        assert_eq!(
            crate::runtime::agy::acp_stop_error("end_turn", false, t3.acp_text_body(), t3.acp_last_text_chunk.as_deref()),
            None,
            "single chunk containing prose plus quoted error must end cleanly"
        );
    }
}
