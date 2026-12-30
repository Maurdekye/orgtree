//! The hub thread of the mail a transcript shows, for rows recorded before the row itself named it (docket
//! threads-a-link-to-the-thread-on-threaded-message: "threaded messages appearing in transcripts have a link to the
//! thread"). Mail given since carries `thread` on its row (`feed::compute::mail_entry`; a passive copy also
//! `thread_peer`, the thread's contact) and a sent card on each of its mails (`tools::mailtools`); an older page gets
//! them here from the stored mail, when that still has it. Like `restore_mail_notices`: only this bounded page, only
//! missing values, two reads at most, no transcript rewrite.

use std::collections::{BTreeSet, HashMap};

use anyhow::Result;
use serde_json::{json, Value};
use tokio_postgres::Client;

/// A stored mail's thread: its name, and for a passive copy the thread's contact (`extra.thread_copy.peer`).
pub(super) type Found = (String, Option<String>);

/// The mails a sent card names: `mail` (the first, or the only one) and `mails` (a message to several recipients,
/// one mail each).
#[nolog]
fn card_mails(chip: &Value) -> impl Iterator<Item = &Value> {
    std::iter::once(&chip["mail"]).chain(chip["mails"].as_array().into_iter().flatten())
}

/// The mail a page shows that could lie in a hub thread and does not say: received rows from a hub contact or from
/// `@system` (a binder's passive copy of what another agent wrote into a thread; `.0`, the recipient's own copies)
/// and the mails of sent cards to a hub contact (`.1`, org mailbox rows).
#[nolog]
pub(super) fn unnamed(messages: &[Value]) -> (BTreeSet<String>, BTreeSet<String>) {
    let (mut got, mut sent) = (BTreeSet::new(), BTreeSet::new());
    for message in messages {
        for segment in message["segments"].as_array().into_iter().flatten() {
            if segment["kind"] != "mail" { continue; }
            for row in segment["rows"].as_array().into_iter().flatten() {
                if row.get("thread").is_some() || !row["from"].as_str().is_some_and(|f| f.starts_with("@net:") || f == "@system") { continue; }
                if let Some(id) = row["id"].as_str() { got.insert(id.to_owned()); }
            }
        }
        for chip in message["tools"].as_array().into_iter().flatten() {
            for mail in card_mails(chip) {
                if mail.get("thread").is_some() || !mail["to"].as_str().is_some_and(|t| t.starts_with("@net:")) { continue; }
                if let Some(id) = mail["id"].as_str() { sent.insert(id.to_owned()); }
            }
        }
    }
    (got, sent)
}

/// Write the threads found onto the rows and cards that lacked one. A value already there is never replaced.
#[nolog]
pub(super) fn apply(messages: &mut [Value], got: &HashMap<String, Found>, sent: &HashMap<String, String>) {
    for message in messages {
        for segment in message.get_mut("segments").and_then(Value::as_array_mut).into_iter().flatten() {
            if segment["kind"] != "mail" { continue; }
            for row in segment.get_mut("rows").and_then(Value::as_array_mut).into_iter().flatten() {
                if row.get("thread").is_some() { continue; }
                let Some((thread, peer)) = row["id"].as_str().and_then(|id| got.get(id)) else { continue };
                row["thread"] = json!(thread);
                if let Some(peer) = peer { row["thread_peer"] = json!(peer); }
            }
        }
        for chip in message.get_mut("tools").and_then(Value::as_array_mut).into_iter().flatten() {
            let Some(chip) = chip.as_object_mut() else { continue };
            let one = chip.get_mut("mail").into_iter();
            // (two borrows of the chip: the single mail first, then the list)
            for mail in one { name_sent(mail, sent); }
            for mail in chip.get_mut("mails").and_then(Value::as_array_mut).into_iter().flatten() { name_sent(mail, sent); }
        }
    }
}

#[nolog]
fn name_sent(mail: &mut Value, sent: &HashMap<String, String>) {
    if !mail.is_object() || mail.get("thread").is_some() { return; }
    if let Some(thread) = mail["id"].as_str().and_then(|id| sent.get(id)) { mail["thread"] = json!(thread); }
}

#[nolog] // `messages` is a whole page of the transcript, with private text
pub(super) async fn restore(client: &Client, agent_id: i64, messages: &mut [Value]) -> Result<()> {
    let (got, sent) = unnamed(messages);
    if got.is_empty() && sent.is_empty() { return Ok(()); }
    let valid = |t: &String| crate::domain::hub_threads::valid_name(t);
    let (mut got_in, mut sent_in) = (HashMap::new(), HashMap::new());
    let got: Vec<String> = got.into_iter().collect();
    for chunk in got.chunks(1000) {
        let chunk = chunk.to_vec();
        for row in client.query(
            "SELECT uid, COALESCE(extra->>'hub_thread', extra->'org_inbox'->>'hub_thread'), extra->'thread_copy'->>'peer' FROM ot.mail
              WHERE recipient_agent_id = $1 AND uid = ANY($2::text[])
                AND COALESCE(extra->>'hub_thread', extra->'org_inbox'->>'hub_thread') IS NOT NULL",
            &[&agent_id, &chunk],
        ).await? {
            let thread: String = row.get(1);
            let peer: Option<String> = row.get::<_, Option<String>>(2).filter(|p| p.starts_with("@net:"));
            if valid(&thread) { got_in.insert(row.get::<_, String>(0), (thread, peer)); }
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
                { "id": "old-passive", "from": "@system", "body": "e" },
                { "id": "old-notice", "from": "@system", "body": "f" },
            ] }] }),
            json!({ "role": "assistant", "tools": [
                { "id": "t1", "name": "orgtree_message", "mail": { "id": "out-threaded", "to": "@net:bob.1" } },
                { "id": "t2", "name": "orgtree_message", "mail": { "id": "out-new", "to": "@net:bob.1", "thread": "auth-fix" } },
                { "id": "t3", "name": "orgtree_message", "mail": { "id": "out-inside", "to": "alice" } },
                { "id": "t4", "name": "Bash" },
                // a message to several recipients: one mail each, the hub contact's second
                { "id": "t5", "name": "orgtree_message", "mail": { "id": "many-alice", "to": "alice" },
                  "mails": [{ "id": "many-alice", "to": "alice" }, { "id": "many-bob", "to": "@net:bob.1" }] },
            ] }),
        ]
    }

    /// Only mail that can lie in a thread and names none yet is asked about: mail with a hub contact and `@system`
    /// mail (a passive copy). Rows and cards recorded since say it themselves, and other mail inside the org lies in
    /// none. Every mail of a card to several recipients counts, not only its first.
    #[test]
    fn only_mail_that_can_lie_in_a_thread_and_names_none_is_looked_up() {
        let (got, sent) = unnamed(&page());
        assert_eq!(got.into_iter().collect::<Vec<_>>(), ["old-main", "old-notice", "old-passive", "old-threaded"]);
        assert_eq!(sent.into_iter().collect::<Vec<_>>(), ["many-bob", "out-threaded"]);
    }

    /// An older row and an older sent card get the thread their stored mail has; a passive copy also the thread's
    /// contact. Mail of the main conversation stays without one, and a thread already named is never replaced.
    #[test]
    fn an_older_row_and_sent_card_get_their_stored_thread() {
        let mut messages = page();
        let named = |t: &str| (t.to_string(), None);
        let got = HashMap::from([("old-threaded".to_string(), named("auth-fix")), ("new-threaded".to_string(), named("other")),
            ("old-passive".to_string(), ("auth-fix".to_string(), Some("@net:bob.1".to_string())))]);
        let sent = HashMap::from([("out-threaded".to_string(), "auth-fix".to_string()), ("out-new".to_string(), "other".to_string()),
            ("many-bob".to_string(), "auth-fix".to_string())]);
        apply(&mut messages, &got, &sent);
        let rows = &messages[0]["segments"][0]["rows"];
        assert_eq!(rows[0]["thread"], "auth-fix");
        assert!(rows[0].get("thread_peer").is_none(), "mail from the contact needs no other name for it");
        assert!(rows[1].get("thread").is_none(), "the main conversation names no thread");
        assert_eq!(rows[2]["thread"], "billing");
        assert!(rows[3].get("thread").is_none());
        assert_eq!((rows[4]["thread"].as_str(), rows[4]["thread_peer"].as_str()), (Some("auth-fix"), Some("@net:bob.1")), "a passive copy names the contact");
        assert!(rows[5].get("thread").is_none(), "any other mail from the system lies in no thread");
        let tools = &messages[1]["tools"];
        assert_eq!(tools[0]["mail"]["thread"], "auth-fix");
        assert_eq!(tools[1]["mail"]["thread"], "auth-fix");
        assert!(tools[2]["mail"].get("thread").is_none());
        assert!(tools[3].get("mail").is_none(), "a card of another tool gets no mail");
        assert_eq!(tools[4]["mails"][1]["thread"], "auth-fix", "the hub contact's mail of a card to several recipients");
        assert!(tools[4]["mails"][0].get("thread").is_none() && tools[4]["mail"].get("thread").is_none());
    }
}
