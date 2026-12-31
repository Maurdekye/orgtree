//! Turn-failure recovery and the alerts that go with it, as in 3.x (parity
//! batch 4a). 3.x source: `supervisor.py` at `4ddbfb1`.
//!
//! - P34: a transient connection failure (or a CLI that died mid-answer) is
//!   retried with a connection freeze, 30 s doubling to 300 s, at most
//!   `NET_RETRY_MAX` times; when the retries are spent the agent and its
//!   superior are told once (`_retry_exhausted`).
//! - A Codex request-rate 429 ("exceeded retry limit, last status: 429 Too Many Requests") is retried
//!   behind a short freeze like P34 (`rate_limit.rs`), not frozen for a usage reset.
//! - P35: a rejected credential (401) parks the agent with no reset time;
//!   OpenRouter balance refusals (402) are probed every 5 minutes and parked
//!   after `NET_RETRY_MAX` in a row. A park is announced to the superior once
//!   per episode (`_parked_announce`).
//! - P33: background task deaths and orphans are mailed to the agent.
//! - P36: the sender of mail that waits unread 10 min is told once (3.x: 45 s;
//!   user ruling 2026-10-10, docket delivery-unread-notices-only-after-10-minutes-un).
//!
//! Run counters live in `ot.agents.extra` (one short statement each) and are
//! cleared by a turn that completes. A deliberate wake clears only `hard_fail_run`.

use std::sync::Arc;

use anyhow::Result;
use chrono::Utc;
use serde_json::{json, Value};

use crate::domain::mail::{self, From, Outgoing};
use crate::engine::Engine;
use crate::util::{gist, iso, now_iso};

/// Attempts before a transient failure falls to manual (3.x `NET_RETRY_MAX`).
pub const NET_RETRY_MAX: i64 = 4;
/// The blind recheck horizon for a balance refusal (3.x `PROBE_FLOOR`).
pub const PROBE_FLOOR_S: i64 = 300;
/// Mail unread this long while its recipient works tells the sender, once
/// (3.x `STEER_LATE_AFTER` was 45 s; user ruling 2026-10-10: only after ~10 min,
/// when the recipient may really be stuck).
pub const STEER_LATE_AFTER_S: u64 = 600;

/// `STEER_LATE_AFTER_S`, or in rig mode `ORGTREE_RIG_STEER_LATE_S` (a proof's
/// shortened threshold). Read on every actor wake, so not logged.
#[nolog]
pub fn steer_late_after() -> std::time::Duration {
    static AFTER: std::sync::OnceLock<u64> = std::sync::OnceLock::new();
    std::time::Duration::from_secs(*AFTER.get_or_init(|| {
        crate::rig::active()
            .then(|| std::env::var("ORGTREE_RIG_STEER_LATE_S").ok()?.trim().parse::<u64>().ok())
            .flatten()
            .unwrap_or(STEER_LATE_AFTER_S)
    }))
}

/// What a failed turn is, for recovery. `None` from `classify` = terminal.
#[derive(Debug, Clone, PartialEq)]
pub enum Class {
    /// transient: retried with backoff; the text names which classifier spoke
    Net(String),
    /// the provider rejected the credential (401)
    Auth,
    /// OpenRouter refused the request against the key's balance (402)
    Balance,
    /// a Codex request-rate 429 that is no usage wall: retried in minutes (`rate_limit.rs`)
    Rate(super::rate_limit::RateLimited),
}

/// 3.x `_looks_like_connection_failure`: narrow and positive, never a
/// catch-all (retrying any failure turns a bad argv into an endless loop).
#[logged]
pub fn looks_like_connection_failure(blob: &str) -> bool {
    let b = blob.to_lowercase();
    [
        "econnrefused", "econnreset", "etimedout", "econnaborted", "enetunreach", "ehostunreach", "enotfound",
        "eai_again", "socket hang up", "fetch failed", "network error", "networkerror", "connection refused",
        "connection reset", "connection error", "getaddrinfo", "dns lookup failed",
    ]
    .iter()
    .any(|p| b.contains(p))
}

/// 3.x `_looks_like_usage_limit`: "limit" beside a wall word, or "exceed"
/// naming the account or its rate limit (a bare "exceed" is a context
/// overflow, which no reset ends).
#[logged]
pub fn worded_limit(blob: &str) -> bool {
    let b = blob.to_lowercase();
    if !b.contains("limit") {
        return false;
    }
    ["usage", "weekly", "reached", "exceeded", "quota", "hit your", "resets", "session"].iter().any(|w| b.contains(w))
        || (b.contains("exceed") && (b.contains("account") || b.contains("rate limit")))
}

/// Seconds until a wall's `Resets in 2h53m47s` (3.x `reset_in_seconds`).
#[logged]
pub fn reset_in_seconds(text: &str) -> Option<i64> {
    let lower = text.to_lowercase();
    let at = regex::Regex::new(r"\bresets?\s+in\s+").ok()?.find(&lower)?;
    let mut rest = &lower[at.end()..];
    let mut total = 0_i64;
    loop {
        let digits = rest.chars().take_while(|c| c.is_ascii_digit()).count();
        if digits == 0 {
            break;
        }
        let n: i64 = rest[..digits].parse().ok()?;
        let after = rest[digits..].trim_start();
        let unit = after.chars().take_while(|c| c.is_ascii_alphabetic()).count();
        let secs = match &after[..unit] {
            "d" | "day" | "days" => 86_400,
            "h" | "hr" | "hrs" | "hour" | "hours" => 3_600,
            "m" | "min" | "mins" | "minute" | "minutes" => 60,
            "s" | "sec" | "secs" | "second" | "seconds" => 1,
            _ => break,
        };
        total = total.checked_add(n.checked_mul(secs)?)?;
        rest = after[unit..].trim_start();
        rest = rest.strip_prefix(',').unwrap_or(rest).trim_start();
        rest = rest.strip_prefix("and ").unwrap_or(rest);
    }
    (total > 0).then_some(total)
}

/// A newly refused request is current reset evidence even when the CLI repeats
/// the duration of an earlier wall. Never replace it with the probe floor.
#[logged]
pub fn countdown_until(secs: i64, prior: &Value, now: chrono::DateTime<Utc>) -> (&'static str, chrono::DateTime<Utc>) {
    let current = chrono::Duration::try_seconds(secs).and_then(|d| now.checked_add_signed(d))
        .unwrap_or(chrono::DateTime::<Utc>::MAX_UTC);
    let previous = (prior["secs"].as_i64() == Some(secs))
        .then(|| prior["until"].as_str().and_then(crate::util::parse_ts)).flatten();
    match previous {
        Some(until) if until > current => ("repeat", until),
        _ => ("fresh", current),
    }
}

/// Decide the class once (3.x "WHICH CLASS, decided ONCE"). On the OpenRouter
/// lane a typed HTTP status chooses exclusively; elsewhere the status is read
/// only for 401, and prose or the turn's shape decides a transient failure.
/// `died_in_flight`: the CLI exited after it had answered but before a result.
#[logged]
pub fn classify(error: &str, res: &Value, gateway: bool, died_in_flight: bool) -> Option<Class> {
    if super::prompt::input_length_refusal(error) { return None; }
    let status = res.get("api_error_status").and_then(Value::as_i64);
    // a gateway (OpenRouter, a language model server) answers with its own status
    if gateway {
        if let Some(s) = status {
            return match s {
                401 => Some(Class::Auth),
                402 => Some(Class::Balance),
                // a chat template that refused the conversation refuses it on
                // every retry: a real error the user reads, never a freeze
                s if s >= 500 && crate::lsproxy::is_template_error(error) => None,
                s if s >= 500 => Some(Class::Net(format!("the provider answered {s}"))),
                _ => None,
            };
        }
    }
    if status == Some(401) {
        return Some(Class::Auth);
    }
    if looks_like_connection_failure(error) {
        return Some(Class::Net("network interruption".into()));
    }
    if died_in_flight {
        return Some(Class::Net("the CLI died mid-response".into()));
    }
    None
}

/// How many times in a row a language model server agent whose context filled is
/// moved to a fresh session before the failure is reported as terminal (a
/// completed turn starts the count again).
pub const CTX_RESET_MAX: i64 = 3;

/// A turn that ended because the conversation outgrew the model's window and
/// the CLI's own compaction did not save it: Claude Code's "Prompt is too
/// long" (with or without "automatic compaction failed"), its stop at the
/// window ("reached its context window limit"), Codex's "ran out of room",
/// its compaction without a summary, an answer the window cut off (on a
/// language model server Codex sets no reply limit), and a server's own overflow
/// words.
#[logged]
pub fn context_full(error: &str) -> bool {
    let e = error.to_lowercase();
    [
        "prompt is too long",
        "automatic compaction failed",
        "summarization produced empty response",
        "reached its context window limit",
        "ran out of room in the model's context window",
        "compaction completed without an assistant summary",
        "incomplete response returned, reason: max_output_tokens",
    ]
    .iter()
    .any(|w| e.contains(w))
        || crate::lsproxy::context_overflow(error).is_some()
}

/// An AGY pre-invocation summary stall, distinct from an ordinary step timeout.
/// USER 2026-11-13 m6af74181ac75; @item:orgtree/carbon-agy-context-summarisation-keeps-timing-ou.
#[nolog]
pub fn agy_summary_stalled(error: &str) -> bool {
    let e=error.to_lowercase();
    e.contains("context summarization")
        && (e.contains("stream idle timeout") || e.contains("context deadline exceeded"))
}

/// `4m47s` / `35s` / `0.4s` (3.x `_dur`).
#[logged]
pub fn dur(secs: f64) -> String {
    if secs < 10.0 {
        format!("{secs:.1}s")
    } else if secs < 60.0 {
        format!("{secs:.0}s")
    } else {
        format!("{}m{:02}s", (secs / 60.0) as i64, (secs % 60.0) as i64)
    }
}

#[cfg(test)]
mod connection_failure_tests {
    use super::*;

    #[test]
    fn shared_connection_matcher_keeps_base_patterns_and_excludes_agy_only_errors() {
        for err in [
            "connection reset",
            "fetch failed: ECONNRESET",
            "getaddrinfo ENOTFOUND api.example.invalid",
        ] {
            assert!(looks_like_connection_failure(err), "must match shared base pattern: {err}");
            assert!(matches!(classify(err, &Value::Null, false, false), Some(Class::Net(_))), "must classify Net: {err}");
        }
        // Antigravity-only Go / Windows / stream strings must NOT match the
        // shared matcher so Claude and Codex stay byte-identical to 4.6.8.
        for agy_only in [
            "The stream was interrupted.",
            "The stream was interrupted. Please continue the task you were working on.",
            r#"Post "https://daily-cloudcode-pa.googleapis.com": dial tcp: lookup daily-cloudcode-pa.googleapis.com: no such host"#,
            "dial tcp: no such host",
            "wsasend: call failed",
            "wsasend: An existing connection was forcibly closed by the remote host.",
            "wsarecv: An existing connection was forcibly closed by the remote host.",
            r#"Post "https://daily-cloudcode-pa.googleapis.com": tls: failed to verify certificate: x509: certificate has expired or is not yet valid"#,
            "tls: failed to verify certificate: x509: certificate signed by unknown authority",
            "connectex: No connection could be made because the target machine actively refused it.",
            "read tcp 10.0.0.2:1234->142.250.72.10:443: i/o timeout",
            "context deadline exceeded",
            "An established connection was aborted by the software in your host machine.",
        ] {
            assert!(!looks_like_connection_failure(agy_only), "shared matcher must reject AGY-only string: {agy_only}");
            assert_eq!(classify(agy_only, &Value::Null, false, false), None, "shared classify must reject AGY-only string: {agy_only}");
        }
    }

    #[test]
    fn non_network_errors_remain_unclassified_or_auth() {
        for err in [
            "API error: INVALID_ARGUMENT (code 400): bad request",
            "Individual quota reached. Resets in 2h53m47s.",
            "unknown flag: --bogus",
            "model pin refused: the session is serving gemini-3.8-flash, not gemini-4-neon",
            "Permission denied",
        ] {
            assert!(!looks_like_connection_failure(err), "must NOT match net: {err}");
            assert_eq!(classify(err, &Value::Null, false, false), None, "must stay terminal: {err}");
        }
        assert!(!looks_like_connection_failure("401 Unauthorized: invalid_api_key"));
        assert_eq!(classify("401 Unauthorized: invalid_api_key", &Value::Null, false, false), None);
        assert_eq!(
            classify("401 Unauthorized: invalid_api_key", &json!({"api_error_status": 401}), false, false),
            Some(Class::Auth)
        );
    }
}

#[cfg(test)]
mod agy_tool_hang_tests {
    use super::*;
    use std::sync::atomic::{AtomicBool, Ordering};

    #[tokio::test]
    async fn first_hang_reserves_and_wakes_and_second_hang_stops_regardless_of_tool() {
        let wake_called = AtomicBool::new(false);
        let first = plan_agy_tool_hang_resume(
            false,
            || async { Ok(AgyToolHangReserve::Reserved) },
            || async {
                wake_called.store(true, Ordering::SeqCst);
                Ok("m-resume-1".into())
            },
            || async { Ok(false) },
        ).await;
        assert_eq!(first, AgyHangResumePlan::Resumed);
        assert!(wake_called.load(Ordering::SeqCst));

        // Second hang on a different tool sees AlreadyUsed -> no wake, no 3rd turn.
        let wake_called_2 = AtomicBool::new(false);
        let second = plan_agy_tool_hang_resume(
            false,
            || async { Ok(AgyToolHangReserve::AlreadyUsed) },
            || async {
                wake_called_2.store(true, Ordering::SeqCst);
                Ok("m-resume-2".into())
            },
            || async { Ok(false) },
        ).await;
        assert_eq!(second, AgyHangResumePlan::AlreadyUsed);
        assert!(!wake_called_2.load(Ordering::SeqCst));
    }

    #[tokio::test]
    async fn injected_write_failures_fail_toward_telling_the_boss() {
        // Retry record write failure: never calls wake, returns Failed (stall NOT suppressed).
        let wake_called = AtomicBool::new(false);
        let rec_fail = plan_agy_tool_hang_resume(
            false,
            || async { Err(anyhow::anyhow!("injected retry record write failure")) },
            || async {
                wake_called.store(true, Ordering::SeqCst);
                Ok("m-unused".into())
            },
            || async { Ok(false) },
        ).await;
        assert!(matches!(rec_fail, AgyHangResumePlan::Failed(ref s) if s.contains("retry record write failed")), "{rec_fail:?}");
        assert!(!wake_called.load(Ordering::SeqCst));

        // Wake write failure with reconcile finding no committed mail -> Failed (stall NOT suppressed).
        let wake_fail = plan_agy_tool_hang_resume(
            false,
            || async { Ok(AgyToolHangReserve::Reserved) },
            || async { Err(anyhow::anyhow!("injected wake write failure")) },
            || async { Ok(false) },
        ).await;
        assert!(matches!(wake_fail, AgyHangResumePlan::Failed(ref s) if s.contains("resume wake failed")), "{wake_fail:?}");

        // Uncertain wake error where reconciliation finds the committed wake -> Resumed.
        let reconciled = plan_agy_tool_hang_resume(
            false,
            || async { Ok(AgyToolHangReserve::Reserved) },
            || async { Err(anyhow::anyhow!("transient error after commit")) },
            || async { Ok(true) },
        ).await;
        assert_eq!(reconciled, AgyHangResumePlan::Resumed);

        // Wake error + reconcile error -> Failed (fail toward telling the boss).
        let both_fail = plan_agy_tool_hang_resume(
            false,
            || async { Ok(AgyToolHangReserve::Reserved) },
            || async { Err(anyhow::anyhow!("wake err")) },
            || async { Err(anyhow::anyhow!("reconcile err")) },
        ).await;
        assert!(matches!(both_fail, AgyHangResumePlan::Failed(ref s) if s.contains("reconciliation failed")), "{both_fail:?}");

        // Stopping seat never reserves or wakes.
        let stopping = plan_agy_tool_hang_resume(
            true,
            || async { panic!("reserve must not run when stopping") },
            || async { panic!("wake must not run when stopping") },
            || async { Ok(false) },
        ).await;
        assert_eq!(stopping, AgyHangResumePlan::Stopping);
    }
}

#[cfg(test)]
mod agy_400_resume_tests {
    use super::*;
    use std::sync::atomic::{AtomicBool, Ordering};

    #[tokio::test]
    async fn first_400_reserves_and_wakes_and_second_400_escalates_terminally() {
        let wake_called = AtomicBool::new(false);
        let first = plan_agy_400_resume(
            false,
            || async { Ok(AgyToolHangReserve::Reserved) },
            || async {
                wake_called.store(true, Ordering::SeqCst);
                Ok("m-400-resume-1".into())
            },
            || async { Ok(false) },
        ).await;
        assert_eq!(first, AgyHangResumePlan::Resumed);
        assert!(wake_called.load(Ordering::SeqCst));

        // Second 400 on the resumed turn sees AlreadyUsed -> no wake, terminal escalation.
        let wake_called_2 = AtomicBool::new(false);
        let second = plan_agy_400_resume(
            false,
            || async { Ok(AgyToolHangReserve::AlreadyUsed) },
            || async {
                wake_called_2.store(true, Ordering::SeqCst);
                Ok("m-400-resume-2".into())
            },
            || async { Ok(false) },
        ).await;
        assert_eq!(second, AgyHangResumePlan::AlreadyUsed);
        assert!(!wake_called_2.load(Ordering::SeqCst));
    }

    #[tokio::test]
    async fn agy_400_resume_fails_toward_telling_the_superior_and_honors_stopping() {
        let wake_called = AtomicBool::new(false);
        let rec_fail = plan_agy_400_resume(
            false,
            || async { Err(anyhow::anyhow!("injected 400 retry record write failure")) },
            || async {
                wake_called.store(true, Ordering::SeqCst);
                Ok("m-unused".into())
            },
            || async { Ok(false) },
        ).await;
        assert!(matches!(rec_fail, AgyHangResumePlan::Failed(ref s) if s.contains("retry record write failed")), "{rec_fail:?}");
        assert!(!wake_called.load(Ordering::SeqCst));

        let wake_fail = plan_agy_400_resume(
            false,
            || async { Ok(AgyToolHangReserve::Reserved) },
            || async { Err(anyhow::anyhow!("injected 400 wake write failure")) },
            || async { Ok(false) },
        ).await;
        assert!(matches!(wake_fail, AgyHangResumePlan::Failed(ref s) if s.contains("resume wake failed")), "{wake_fail:?}");

        let reconciled = plan_agy_400_resume(
            false,
            || async { Ok(AgyToolHangReserve::Reserved) },
            || async { Err(anyhow::anyhow!("transient error after commit")) },
            || async { Ok(true) },
        ).await;
        assert_eq!(reconciled, AgyHangResumePlan::Resumed);

        let both_fail = plan_agy_400_resume(
            false,
            || async { Ok(AgyToolHangReserve::Reserved) },
            || async { Err(anyhow::anyhow!("wake err")) },
            || async { Err(anyhow::anyhow!("reconcile err")) },
        ).await;
        assert!(matches!(both_fail, AgyHangResumePlan::Failed(ref s) if s.contains("reconciliation failed")), "{both_fail:?}");

        let stopping = plan_agy_400_resume(
            true,
            || async { panic!("reserve must not run when stopping") },
            || async { panic!("wake must not run when stopping") },
            || async { Ok(false) },
        ).await;
        assert_eq!(stopping, AgyHangResumePlan::Stopping);
    }
}

#[cfg(test)]
mod agy_summary_tests {
    use super::*;

    #[test]
    fn agy_summary_idle_timeout_and_deadline_are_recognised() {
        for error in [
            "agent executor error: pre-invocation hook: context summarization: request failed: stream idle timeout (5m0s): context deadline exceeded",
            "pre-invocation hook: context summarization: request failed: context deadline exceeded",
            "CONTEXT SUMMARIZATION: STREAM IDLE TIMEOUT",
        ] {
            assert!(agy_summary_stalled(error), "{error}");
        }
    }

    #[test]
    fn agy_summary_classification_preserves_other_errors_and_context_full() {
        for error in [
            "API error (attempt 1): request failed: stream idle timeout (5m0s): context deadline exceeded",
            "Prompt is too long", "", "context summarization: another failure", "context deadline exceeded",
        ] {
            assert!(!agy_summary_stalled(error), "{error}");
        }
        assert!(!context_full("agent executor error: pre-invocation hook: context summarization: request failed: stream idle timeout (5m0s): context deadline exceeded"));
    }
}

/// Add one to a run counter in `ot.agents.extra` and return its new value.
#[logged]
pub async fn bump(engine: &Engine, agent_id: i64, key: &str) -> Result<i64> {
    let client = engine.db.get().await?;
    let row = client
        .query_one(
            "UPDATE ot.agents SET extra = jsonb_set(extra, ARRAY[$2::text],
                    to_jsonb(coalesce((extra->>$2)::bigint, 0) + 1))
              WHERE id = $1 RETURNING (extra->>$2)::bigint",
            &[&agent_id, &key],
        )
        .await?;
    Ok(row.get::<_, Option<i64>>(0).unwrap_or(1))
}

/// A deliberate wake permits a fresh stalled report without clearing retry/backoff state.
#[logged]
pub async fn forget_hard_fail(engine: &Engine, agent_id: i64) -> Result<()> {
    let client = engine.db.get().await?;
    client.execute(
        "UPDATE ot.agents SET extra = extra - 'hard_fail_run' WHERE id = $1 AND extra ? 'hard_fail_run'",
        &[&agent_id],
    ).await?;
    Ok(())
}

/// Outcome of atomically reserving the single automatic resume for an
/// Antigravity in-flight tool-hang episode (at most one resume per original
/// turn, regardless of which tool hangs next).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AgyToolHangReserve {
    Reserved,
    AlreadyUsed,
}

/// Atomically reserve the single automatic resume for an Antigravity original
/// turn (`origin_turn_id`). Keyed by `origin_turn_id`, NOT by the agent: a
/// recovery turn resumes with the same `origin_turn_id` and sees `AlreadyUsed`,
/// while any fresh user assignment or non-recovery turn gets its own `origin_turn_id`
/// and starts with a fresh allowance. Fails closed (`Err`) on DB error.
#[logged]
pub async fn agy_tool_hang_reserve(
    engine: &Engine,
    agent_id: i64,
    origin_turn_id: i64,
    tool: &str,
) -> Result<AgyToolHangReserve> {
    let client = engine.db.get().await?;
    let origin_key = origin_turn_id.to_string();
    let rec = json!({
        "tool": tool,
        "count": 1,
        "turn_id": origin_turn_id,
        "origin_turn_id": origin_turn_id,
        "at": now_iso(),
    });
    let updated = client
        .execute(
            "UPDATE ot.agents
                SET extra = jsonb_set(extra, '{agy_tool_hang_retry}', $3)
              WHERE id = $1
                AND COALESCE(extra->'agy_tool_hang_retry'->>'origin_turn_id',
                             extra->'agy_tool_hang_retry'->>'turn_id',
                             '') <> $2",
            &[&agent_id, &origin_key, &rec],
        )
        .await?;
    if updated > 0 {
        Ok(AgyToolHangReserve::Reserved)
    } else {
        Ok(AgyToolHangReserve::AlreadyUsed)
    }
}

/// Outcome of deciding and durably staging an Antigravity hung-tool auto-resume.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AgyHangResumePlan {
    /// Retry allowance durably reserved AND wake mail durably committed (or reconciled).
    Resumed,
    /// Episode already used its single automatic resume (same or different tool).
    AlreadyUsed,
    /// Seat is stopping; do not queue a resume.
    Stopping,
    /// Reserving the retry record or queueing the wake failed: MUST NOT suppress
    /// the stall notice (fail toward telling the superior).
    Failed(String),
}

/// Durably reserve the one automatic resume per episode and queue its wake,
/// reconciling uncertain wake failures against `ot.mail`. Only `Resumed` may
/// suppress the supervisor stall notice.
#[nolog]
pub async fn plan_agy_tool_hang_resume<R, RFut, W, WFut, C, CFut>(
    stopping: bool,
    reserve: R,
    wake: W,
    reconcile: C,
) -> AgyHangResumePlan
where
    R: FnOnce() -> RFut,
    RFut: std::future::Future<Output = Result<AgyToolHangReserve>>,
    W: FnOnce() -> WFut,
    WFut: std::future::Future<Output = Result<String>>,
    C: FnOnce() -> CFut,
    CFut: std::future::Future<Output = Result<bool>>,
{
    if stopping {
        return AgyHangResumePlan::Stopping;
    }
    match reserve().await {
        Ok(AgyToolHangReserve::AlreadyUsed) => return AgyHangResumePlan::AlreadyUsed,
        Ok(AgyToolHangReserve::Reserved) => {}
        Err(e) => return AgyHangResumePlan::Failed(format!("retry record write failed: {e:#}")),
    }
    match wake().await {
        Ok(_) => AgyHangResumePlan::Resumed,
        Err(wake_err) => match reconcile().await {
            Ok(true) => AgyHangResumePlan::Resumed,
            Ok(false) => AgyHangResumePlan::Failed(format!("resume wake failed: {wake_err:#}")),
            Err(rec_err) => AgyHangResumePlan::Failed(format!(
                "resume wake failed ({wake_err:#}) and reconciliation failed ({rec_err:#})"
            )),
        },
    }
}

/// Atomically reserve the single automatic resume for an Antigravity mid-turn
/// `INVALID_ARGUMENT (code 400)` episode (`origin_turn_id`). Keyed by
/// `origin_turn_id`, NOT by the agent: a resumed turn carries the same
/// `origin_turn_id` and sees `AlreadyUsed` on a second 400, while a fresh user
/// assignment gets its own `origin_turn_id` and starts with a fresh allowance.
/// Fails closed (`Err`) on DB error.
#[logged]
pub async fn agy_400_reserve(
    engine: &Engine,
    agent_id: i64,
    origin_turn_id: i64,
    error: &str,
) -> Result<AgyToolHangReserve> {
    let client = engine.db.get().await?;
    let origin_key = origin_turn_id.to_string();
    let rec = json!({
        "count": 1,
        "turn_id": origin_turn_id,
        "origin_turn_id": origin_turn_id,
        "error": gist(error, 300),
        "at": now_iso(),
    });
    let updated = client
        .execute(
            "UPDATE ot.agents
                SET extra = jsonb_set(extra, '{agy_400_retry}', $3)
              WHERE id = $1
                AND COALESCE(extra->'agy_400_retry'->>'origin_turn_id',
                             extra->'agy_400_retry'->>'turn_id',
                             '') <> $2",
            &[&agent_id, &origin_key, &rec],
        )
        .await?;
    if updated > 0 {
        Ok(AgyToolHangReserve::Reserved)
    } else {
        Ok(AgyToolHangReserve::AlreadyUsed)
    }
}

/// Durably reserve the one automatic resume for a mid-turn Antigravity
/// `INVALID_ARGUMENT (code 400)` and queue its wake, mirroring
/// `plan_agy_tool_hang_resume`. Only `Resumed` may suppress the superior stall
/// notice and hold project queue items/slots across the resume.
#[nolog]
pub async fn plan_agy_400_resume<R, RFut, W, WFut, C, CFut>(
    stopping: bool,
    reserve: R,
    wake: W,
    reconcile: C,
) -> AgyHangResumePlan
where
    R: FnOnce() -> RFut,
    RFut: std::future::Future<Output = Result<AgyToolHangReserve>>,
    W: FnOnce() -> WFut,
    WFut: std::future::Future<Output = Result<String>>,
    C: FnOnce() -> CFut,
    CFut: std::future::Future<Output = Result<bool>>,
{
    plan_agy_tool_hang_resume(stopping, reserve, wake, reconcile).await
}

/// A turn completed: every failure run of this agent is over, and so is its
/// last usage-limit wall (3.x `_forget_wall`).
#[logged]
pub async fn clear_runs(engine: &Engine, agent_id: i64) -> Result<()> {
    let client = engine.db.get().await?;
    client
        .execute(
            "UPDATE ot.agents SET extra = extra - 'net_fail_run' - 'balance_probe_run' - 'parked_run' - 'hard_fail_run' - 'last_wall'
                    - 'ctx_reset_run' - 'native_ctx_retry_run' - 'rate_limit_run' - 'agy_tool_hang_retry' - 'agy_400_retry'
              WHERE id = $1 AND (extra ? 'net_fail_run' OR extra ? 'balance_probe_run' OR extra ? 'parked_run'
                                 OR extra ? 'hard_fail_run' OR extra ? 'last_wall' OR extra ? 'ctx_reset_run' OR extra ? 'native_ctx_retry_run'
                                 OR extra ? 'rate_limit_run' OR extra ? 'agy_tool_hang_retry' OR extra ? 'agy_400_retry')",
            &[&agent_id],
        )
        .await?;
    Ok(())
}

/// Clear `parked_run` for one live, unfrozen Google agent once its Google login
/// passes admission, so a later hold after recovery announces once again
/// without affecting any other provider or frozen seat.
#[logged]
pub async fn clear_google_parked_agent(engine: &Engine, agent_id: i64) -> Result<()> {
    let client = engine.db.get().await?;
    client
        .execute(
            "UPDATE ot.agents SET extra = extra - 'parked_run'
              WHERE id = $1 AND provider = 'google' AND frozen IS NULL AND extra ? 'parked_run'",
            &[&agent_id],
        )
        .await?;
    Ok(())
}

/// Clear `parked_run` for live, unfrozen Google agents on `login` once that
/// Google login recovers, so a future hold announces again even if no turn
/// completed in between. Never touches other providers or frozen seats.
#[nolog]
pub async fn clear_google_parked_login(engine: &Engine, login: &crate::providers::agy_auth::Login) {
    let Ok(client) = engine.db.get().await else { return };
    let res = match login {
        crate::providers::agy_auth::Login::Profile { id, .. } => {
            client
                .execute(
                    "UPDATE ot.agents SET extra = extra - 'parked_run'
                      WHERE state = 'live' AND provider = 'google' AND frozen IS NULL
                        AND account = $1 AND extra ? 'parked_run'",
                    &[id],
                )
                .await
        }
        crate::providers::agy_auth::Login::Primary => {
            let others: Vec<String> = engine
                .accounts
                .view()
                .all()
                .into_iter()
                .filter(|a| a.provider == crate::providers::catalog::GOOGLE && !crate::accounts::is_ambient(a))
                .map(|a| a.id.clone())
                .collect();
            client
                .execute(
                    "UPDATE ot.agents SET extra = extra - 'parked_run'
                      WHERE state = 'live' AND provider = 'google' AND frozen IS NULL
                        AND (account IS NULL OR NOT (account = ANY($1)))
                        AND extra ? 'parked_run'",
                    &[&others],
                )
                .await
        }
    };
    if let Err(e) = res {
        tracing::warn!(error = %format!("{e:#}"), "could not clear Google parked run on recovery");
    }
}

/// The connection-freeze record for retry `run` (3.x writes it while
/// `run <= NET_RETRY_MAX`). The engine's freeze timer wakes a pure connection
/// freeze with no grace and regardless of auto-resume, with `wake_text`.
#[logged]
pub fn connection_freeze(run: i64, kind: &str, error: &str, account: Option<&str>) -> Value {
    let delay = (30_i64 << (run - 1).clamp(0, 10)).min(300);
    let until = Utc::now() + chrono::Duration::seconds(delay);
    json!({
        "at": now_iso(), "until": iso(until), "error": gist(error, 300), "connection": true, "limit": false,
        "provenance": "observed", "account": account, "attempt": run,
        "label": format!("{kind} — attempt {run}/{NET_RETRY_MAX}"),
        "wake_text": retry_banner(kind, run),
    })
}

/// What the retried turn is told (3.x: name the retry, never a bare replay).
#[logged]
fn retry_banner(kind: &str, run: i64) -> String {
    format!(
        "Your previous turn died part-way through ({kind}) and is being retried — attempt {run} of {NET_RETRY_MAX}. \
         Whatever that turn had ALREADY done was not undone: check your real state (files on disk, `git status`, \
         mail you may have already sent, processes you may have already started) before redoing any of it.\n\n\
         ⚠ DO NOT TRUST YOUR OWN LAST MESSAGE as a record of what happened. The turn died mid-response, so \
         anything you had ANNOUNCED may have been said without the tool call behind it ever running. Trust the \
         DISK, not the transcript. Continue where you left off."
    )
}

/// A balance refusal: probe again in 5 minutes, or park after `NET_RETRY_MAX`
/// in a row (3.x `balance_probe_run`). Returns (record, parked).
#[logged]
pub fn balance_freeze(run: i64, error: &str, account: Option<&str>) -> (Value, bool) {
    if run >= NET_RETRY_MAX {
        // a park has no reset time, so `until` carries the remedy (3.x shape):
        // the desk badge and the org banner show it
        let remedy = format!("balance refused {run} turns running — check balance or in-flight requests, then resume manually");
        let rec = json!({
            "at": now_iso(), "until": remedy, "error": gist(error, 300), "limit": false, "cause": "balance",
            "provenance": "observed", "account": account, "parked": true, "label": remedy,
        });
        return (rec, true);
    }
    let until = Utc::now() + chrono::Duration::seconds(PROBE_FLOOR_S);
    let rec = json!({
        "at": now_iso(), "until": iso(until), "error": gist(error, 300), "limit": true, "balance": true,
        "provenance": "observed", "account": account, "attempt": run,
        "label": format!("balance refused — check balance or in-flight requests, then resume; probing again in ~5 min ({run}/{NET_RETRY_MAX})"),
        "wake_text": "Retrying after the provider refused the request against the key's balance. Continue where you left off.",
    });
    (rec, false)
}

/// A rejected credential: parked with no reset time (no timer can fix it).
/// `until` carries the remedy (3.x shape): the desk badge and the org banner
/// show it. An OpenRouter key is replaced in the app, not with a CLI login.
#[logged]
pub fn auth_freeze(error: &str, account: Option<&str>, provider: &str) -> Value {
    let remedy = match provider {
        crate::providers::catalog::OPENROUTER => "credential rejected — replace the OpenRouter key in App settings → Providers, then resume",
        crate::providers::catalog::LANGSERVER => {
            "the language model server refused its key — check it in App settings → Providers → Language model servers, then resume"
        }
        crate::providers::catalog::MUSE => "Muse Code needs its sign-in again (App settings → Providers → Muse), then resume",
        _ => "credential rejected — replace it, then resume",
    };
    json!({
        "at": now_iso(), "until": remedy, "error": gist(error, 300), "limit": false, "cause": "auth",
        "provenance": "observed", "account": account, "parked": true, "label": remedy,
    })
}

/// The agent, its live superior (if any) and the org, for a card.
struct Who {
    name: String,
    generation: i64,
    parent: Option<String>,
    account: Option<String>,
    session: Option<String>,
    org: String,
}

#[logged]
async fn who(engine: &Engine, org_id: i64, agent_id: i64) -> Result<Option<Who>> {
    let client = engine.db.get().await?;
    let row = client
        .query_opt(
            "SELECT a.name, a.generation, p.name, a.account, a.session_id, o.slug
               FROM ot.agents a JOIN ot.orgs o ON o.id = a.org_id
               LEFT JOIN ot.agents p ON p.id = ot.live_superior_of(a.id)
              WHERE a.id = $1 AND a.org_id = $2 AND a.state = 'live'",
            &[&agent_id, &org_id],
        )
        .await?;
    Ok(row.map(|r| Who {
        name: r.get(0),
        generation: r.get::<_, i32>(1) as i64,
        parent: r.get(2),
        account: r.get(3),
        session: r.get(4),
        org: r.get(5),
    }))
}

/// Engine mail that wakes its recipient (`to` = an agent name or `user`).
#[logged]
async fn card(engine: &Arc<Engine>, org_id: i64, to: &str, body: &str, ev: Value, notice: bool) -> Result<()> {
    let mut out = Outgoing::new(From::System, to, body);
    out.kind = if notice { "notice".into() } else { "message".into() };
    out.notice = notice;
    out.ev = Some(ev);
    mail::send(engine, org_id, out).await?;
    Ok(())
}

/// The transient retries are spent: tell the agent (it holds the work) and
/// its superior, or the user for a top-level agent (3.x `_retry_exhausted`).
/// Never fails the turn it reports on.
#[logged]
pub async fn retry_exhausted(engine: &Arc<Engine>, org_id: i64, agent_id: i64, run: i64, err: &str, kind: &str) {
    if let Err(e) = async {
        let Some(w) = who(engine, org_id, agent_id).await? else { return Ok(()) };
        let err = gist(err, 300);
        let session = w.session.clone().unwrap_or_default();
        let body = format!(
            "Your turn failed {run} times in a row ({kind}) and orgtree has stopped retrying it. Whatever those turns \
             had already done was not undone: check your real state (files, git, sent mail, started processes) and \
             continue or report. Last error: {err}"
        );
        let ev = crate::events::turn_failed_repeated(&w.org, &w.name, &session, run, kind, &err);
        card(engine, org_id, &w.name, &body, ev, false).await?;
        let (to, audience) = match &w.parent { Some(p) => (p.as_str(), "superior"), None => ("user", "user") };
        let body = format!("{}'s turn failed {run} times in a row ({kind}); its retries are spent. Last error: {err}", w.name);
        let ev = crate::events::report_stalled_repeated(&w.org, &w.name, w.generation, audience, run, kind, &err);
        card(engine, org_id, to, &body, ev, false).await
    }.await {
        tracing::warn!(agent = agent_id, error = %format!("{e:#}"), "could not report exhausted retries");
    }
}

/// An agent was frozen with no reset time: tell its superior (or the user)
/// once per stuck episode (3.x `_parked_announce`, `parked_run`).
#[logged]
pub async fn parked(engine: &Arc<Engine>, org_id: i64, agent_id: i64, kind: &str, err: &str) {
    if let Err(e) = async {
        if bump(engine, agent_id, "parked_run").await? != 1 {
            return Ok(());
        }
        let Some(w) = who(engine, org_id, agent_id).await? else { return Ok(()) };
        let lane = w.account.clone().unwrap_or_else(|| {
            if kind == "google_auth" { "google/primary".into() } else { "primary".into() }
        });
        let (headline, detail) = match kind {
            "auth" => (
                "had its credential REJECTED",
                "Its provider answered the turn with a 401: the credential it ran on was rejected. This is not a \
                 usage limit: there is no reset time, so nothing will wake it. The remedy is the operator's: replace \
                 the credential, then resume it. Resuming it first only spends another turn on the same refusal. If \
                 you are not the one who holds that credential, pass this up.".to_string(),
            ),
            "google_auth" => (
                "is waiting on a held Google account",
                if w.parent.is_some() {
                    format!(
                        "Its Google account ({lane}) is held (signed out or stopped on a sign-in prompt), so its \
                         waiting work cannot start. Click Refresh in App settings > Providers or, if it is really \
                         signed out, sign in again. If you do not hold that account, pass this up."
                    )
                } else {
                    format!(
                        "Its Google account ({lane}) is held (signed out or stopped on a sign-in prompt), so its \
                         waiting work cannot start. Click Refresh in App settings > Providers or, if it is really \
                         signed out, sign in again."
                    )
                },
            ),
            _ => (
                "is parked after repeated BALANCE refusals",
                format!(
                    "Its provider (the OpenRouter gateway) answered {NET_RETRY_MAX} turns in a row with a 402: the \
                     request was refused against the key's credit balance. This is not proof the balance is exhausted, \
                     and it is not a usage limit. There is no reset time and nothing will wake it. The remedy is the \
                     operator's: check the OpenRouter balance or wait for in-flight requests to settle, then resume it."
                ),
            ),
        };
        let err = gist(err, 300);
        let (to, audience) = match &w.parent { Some(p) => (p.as_str(), "superior"), None => ("user", "user") };
        let body = format!("{} {headline}. {detail}\nLast error: {err}", w.name);
        let ev = crate::events::report_parked(&w.org, &w.name, w.generation, audience, headline, &detail, &lane, Some(&err));
        card(engine, org_id, to, &body, ev, false).await
    }.await {
        tracing::warn!(agent = agent_id, error = %format!("{e:#}"), "could not announce a parked agent");
    }
}

/// The CLI died holding live background subagents: tell the agent so it
/// stops waiting for a notification that died with the process (3.x
/// `_bg_orphaned`). `rows` are the card's orphan rows.
#[logged]
pub async fn subagent_died(engine: &Arc<Engine>, org_id: i64, agent_id: i64, rows: Vec<Value>, reason: &str) {
    if let Err(e) = async {
        let Some(w) = who(engine, org_id, agent_id).await? else { return Ok(()) };
        let session = w.session.clone().unwrap_or_default();
        let list = rows.iter().take(20).map(|r| {
            let out = r["output_file"].as_str().map(|f| format!(" (partial output: {f})")).unwrap_or_default();
            format!("- {} {}{out}", r["id"].as_str().unwrap_or(""), r["description"].as_str().unwrap_or(""))
        }).collect::<Vec<_>>().join("\n");
        let body = format!(
            "{} background subagent(s) you were waiting on died before finishing ({reason}). Their completion \
             notices died with the process, so nothing else will arrive:\n{list}",
            rows.len()
        );
        let Some(ev) = crate::events::subagent_died(&w.org, &w.name, &session, rows, reason) else { return Ok(()) };
        card(engine, org_id, &w.name, &body, ev, false).await
    }.await {
        tracing::warn!(agent = agent_id, error = %format!("{e:#}"), "could not report orphaned background subagents");
    }
}

/// A background task stopped without finishing while the CLI lives (3.x
/// `_bg_task_stopped`): a waking message, not a notice.
#[logged]
pub async fn task_stopped(engine: &Arc<Engine>, org_id: i64, agent_id: i64, stopped: crate::runtime::tasks::Stopped) {
    if let Err(e) = async {
        let Some(w) = who(engine, org_id, agent_id).await? else { return Ok(()) };
        let out = stopped.output_file.as_deref().map(|f| format!(" Output: {f}")).unwrap_or_default();
        let body = format!(
            "A background task you were waiting on stopped without finishing: {} ({}). {}{out}",
            stopped.description, stopped.task_id, stopped.summary
        );
        let summary = Some(stopped.summary.as_str()).filter(|s| !s.is_empty());
        let ev = crate::events::background_task_stopped(&w.org, &w.name, &stopped.task_id, &stopped.description,
                                                        summary, stopped.output_file.as_deref());
        card(engine, org_id, &w.name, &body, ev, false).await
    }.await {
        tracing::warn!(agent = agent_id, error = %format!("{e:#}"), "could not report a stopped background task");
    }
}

/// Mail an agent sent is still unread by a working recipient: one passive
/// notice to the sender (3.x `_steer_late_sweep`, D-236).
#[logged]
pub async fn delivery_unread(engine: &Arc<Engine>, org_id: i64, org: &str, sender: &str, recipient: &str,
                             mail_uid: &str, at: &str, waited_s: f64) {
    // the real wait in whole minutes ("10 min"); seconds only under a rig's short threshold
    let waited = if waited_s >= 60.0 { format!("{:.0} min", waited_s / 60.0) } else { dur(waited_s) };
    let body = format!(
        "Your mail to {recipient} is still unread after {waited}: it reads new mail at its next tool boundary or \
         when its turn ends, so a step this long may mean it is stuck. Nothing is lost. You can look at its \
         transcript (orgtree_read_transcript) or, if it is yours to manage, interrupt it (orgtree_interrupt)."
    );
    let ev = crate::events::delivery_unread(org, recipient, mail_uid, sender, at, &waited);
    if let Err(e) = card(engine, org_id, sender, &body, ev, true).await {
        tracing::warn!(sender, recipient, error = %format!("{e:#}"), "could not report unread mail to its sender");
    }
}
