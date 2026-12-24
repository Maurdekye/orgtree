//! The hub thread of the mail a transcript shows, for rows recorded before the row itself named it (docket
//! threads-a-link-to-the-thread-on-threaded-message: "threaded messages appearing in transcripts have a link to the
//! thread"). Mail given since carries `thread` on its row (`feed::compute::mail_entry`) and a sent card on its `mail`
//! (`tools::mailtools`); an older page gets it here from the stored mail, when that still has it. Like
//! `restore_mail_notices`: only this bounded page, only missing values, two reads at most, no transcript rewrite.

use std::collections::{BTreeSet, HashMap};

use anyhow::Result;
use serde_json::{json, Value};
use tokio_postgres::Client;

/// The mail a page shows that could lie in a hub thread and does not say: received rows from a hub contact
/// (`.0`, the recipient's own copies) and sent cards to one (`.1`, org mailbox rows).
#[nolog]
pub(super) fn unnamed(messages: &[Value]) -> (BTreeSet<String>, BTreeSet<String>) {
    let (mut got, mut sent) = (BTreeSet::new(), BTreeSet::new());
    for message in messages {
        for segment in message["segments"].as_array().into_iter().flatten() {
            if segment["kind"] != "mail" { continue; }
            for row in segment["rows"].as_array().into_iter().flatten() {
                if row.get("thread").is_some() || !row["from"].as_str().is_some_and(|f| f.starts_with("@net:")) { continue; }
                if let Some(id) = row["id"].as_str() { got.insert(id.to_owned()); }
            }
        }
        for chip in message["tools"].as_array().into_iter().flatten() {
            let mail = &chip["mail"];
            if mail.get("thread").is_some() || !mail["to"].as_str().is_some_and(|t| t.starts_with("@net:")) { continue; }
            if let Some(id) = mail["id"].as_str() { sent.insert(id.to_owned()); }
        }
    }
    (got, sent)
}

/// Write the threads found onto the rows and cards that lacked one. A value already there is never replaced.
#[nolog]
pub(super) fn apply(messages: &mut [Value], got: &HashMap<String, String>, sent: &HashMap<String, String>) {
    for message in messages {
        for segment in message.get_mut("segments").and_then(Value::as_array_mut).into_iter().flatten() {
            if segment["kind"] != "mail" { continue; }
            for row in segment.get_mut("rows").and_then(Value::as_array_mut).into_iter().flatten() {
                if row.get("thread").is_some() { continue; }
                if let Some(thread) = row["id"].as_str().and_then(|id| got.get(id)) { row["thread"] = json!(thread); }
            }
        }
        for chip in message.get_mut("tools").and_then(Value::as_array_mut).into_iter().flatten() {
            let Some(mail) = chip.get_mut("mail").filter(|m| m.is_object()) else { continue };
            if mail.get("thread").is_some() { continue; }
            if let Some(thread) = mail["id"].as_str().and_then(|id| sent.get(id)) { mail["thread"] = json!(thread); }
        }
    }
}

#[logged]
pub(super) async fn restore(client: &Client, agent_id: i64, messages: &mut [Value]) -> Result<()> {
    let (got, sent) = unnamed(messages);
    if got.is_empty() && sent.is_empty() { return Ok(()); }
    let valid = |t: &String| crate::domain::hub_threads::valid_name(t);
    let (mut got_in, mut sent_in) = (HashMap::new(), HashMap::new());
    let got: Vec<String> = got.into_iter().collect();
    for chunk in got.chunks(1000) {
        let chunk = chunk.to_vec();
        for row in client.query(
            "SELECT uid, COALESCE(extra->>'hub_thread', extra->'org_inbox'->>'hub_thread') FROM ot.mail
              WHERE recipient_agent_id = $1 AND uid = ANY($2::text[])
                AND COALESCE(extra->>'hub_thread', extra->'org_inbox'->>'hub_thread') IS NOT NULL",
            &[&agent_id, &chunk],
        ).await? {
            let thread: String = row.get(1);
            if valid(&thread) { got_in.insert(row.get::<_, String>(0), thread); }
        }
    }
    let sent: Vec<String> = sent.into_iter().collect();
    for chunk in sent.chunks(1000) {
        let chunk = chunk.to_vec();
        for row in client.query(
            "SELECT uid, hub_thread FROM ot.org_inbox
              WHERE org_id = (SELECT org_id FROM ot.agents WHERE id = $1) AND dir = 'out' AND uid = ANY($2::text[]) AND hub_thread IS NOT NULL",
            &[&agent_id, &chunk],
        ).await? {
            let thread: String = row.get(1);
            if valid(&thread) { sent_in.insert(row.get::<_, String>(0), thread); }
        }
    }
    apply(messages, &got_in, &sent_in);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn page() -> Vec<Value> {
        vec![
            json!({ "role": "user", "segments": [{ "kind": "mail", "rows": [
                { "id": "old-threaded", "from": "@net:bob.1", "body": "a" },
                { "id": "old-main", "from": "@net:bob.1", "body": "b" },
                { "id": "new-threaded", "from": "@net:bob.1", "body": "c", "thread": "billing" },
                { "id": "inside", "from": "boss", "body": "d" },
            ] }] }),
            json!({ "role": "assistant", "tools": [
                { "id": "t1", "name": "orgtree_message", "mail": { "id": "out-threaded", "to": "@net:bob.1" } },
                { "id": "t2", "name": "orgtree_message", "mail": { "id": "out-new", "to": "@net:bob.1", "thread": "auth-fix" } },
                { "id": "t3", "name": "orgtree_message", "mail": { "id": "out-inside", "to": "alice" } },
                { "id": "t4", "name": "Bash" },
            ] }),
        ]
    }

    /// Only mail with a hub contact that names no thread yet is asked about: rows and cards recorded since say it
    /// themselves, and mail inside the org lies in none.
    #[test]
    fn only_outside_mail_without_a_thread_is_looked_up() {
        let (got, sent) = unnamed(&page());
        assert_eq!(got.into_iter().collect::<Vec<_>>(), ["old-main", "old-threaded"]);
        assert_eq!(sent.into_iter().collect::<Vec<_>>(), ["out-threaded"]);
    }

    /// An older row and an older sent card get the thread their stored mail has; mail of the main conversation stays
    /// without one, and a thread already named is never replaced.
    #[test]
    fn an_older_row_and_sent_card_get_their_stored_thread() {
        let mut messages = page();
        let got = HashMap::from([("old-threaded".to_string(), "auth-fix".to_string()), ("new-threaded".to_string(), "other".to_string())]);
        let sent = HashMap::from([("out-threaded".to_string(), "auth-fix".to_string()), ("out-new".to_string(), "other".to_string())]);
        apply(&mut messages, &got, &sent);
        let rows = &messages[0]["segments"][0]["rows"];
        assert_eq!(rows[0]["thread"], "auth-fix");
        assert!(rows[1].get("thread").is_none(), "the main conversation names no thread");
        assert_eq!(rows[2]["thread"], "billing");
        assert!(rows[3].get("thread").is_none());
        let tools = &messages[1]["tools"];
        assert_eq!(tools[0]["mail"]["thread"], "auth-fix");
        assert_eq!(tools[1]["mail"]["thread"], "auth-fix");
        assert!(tools[2]["mail"].get("thread").is_none());
        assert!(tools[3].get("mail").is_none(), "a card of another tool gets no mail");
    }
}
