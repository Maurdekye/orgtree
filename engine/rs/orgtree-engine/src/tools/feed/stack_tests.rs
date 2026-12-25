//! How much stack an agent's tool call takes in a debug build, from the MCP message to the last poll frame
//! (docs/rust-engine/tool-cards.md#stack-safety). At 4.18.0 the first `orgtree_feed action=subscribe` overflowed the
//! 2 MiB engine worker stack: `feed::run` awaited all of its actions inline. Each call here is measured instead of run
//! to an overflow, so a red names the call and its size. Against the scripted fake hub and the isolated
//! `orginbox_queue_fixture` database:
//! `cargo test -p orgtree-engine --bin orgtree-engine -- --ignored --test-threads=1 tools::feed::stack_tests`.
use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;
use std::task::{Context, Poll};

use serde_json::{json, Value};

use super::feed_thread_tests::{caller, scene};
use crate::domain::hub_feeds::rights_tests::World;
use crate::net::feeds::fake_hub::{self, FakeHub};

/// What one tool call may take of the engine worker's 2 MiB. The rest is for what stands above it there (tokio's
/// worker, the CLI's MCP connection, tracing) and for a fire action's call under a watchdog's runner.
const BUDGET: usize = 1024 << 10;
/// The painted part of the stack below a poll: a call deeper than this reads as this much.
const PAINTED: usize = 6 << 20;
const WORDS: usize = PAINTED / 8;
const MARK: u64 = 0x5AFE_57AC_C0DE_D00D;

/// Paints the stack below the caller's frame, or (`paint` false) tells how many bytes of it were written since.
#[nolog]
#[inline(never)]
fn below(paint: bool) -> usize {
    let mut area = std::mem::MaybeUninit::<[u64; WORDS]>::uninit();
    let at = area.as_mut_ptr().cast::<u64>();
    let mut i = 0;
    // SAFETY: every access is inside `area`, which this frame owns; the paint wrote it all before a scan reads it.
    unsafe {
        if paint {
            while i < WORDS {
                at.add(i).write_volatile(MARK);
                i += 1;
            }
            return 0;
        }
        while i < WORDS && at.add(i).read_volatile() == MARK {
            i += 1;
        }
    }
    (WORDS - i) * 8
}

/// A future with the deepest stack any of its polls took.
struct Deep<F> {
    call: Pin<Box<F>>,
    deepest: usize,
}

impl<F: Future> Future for Deep<F> {
    type Output = (F::Output, usize);
    #[nolog]
    fn poll(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Self::Output> {
        below(true);
        let polled = self.call.as_mut().poll(cx);
        self.deepest = self.deepest.max(below(false));
        polled.map(|out| (out, self.deepest))
    }
}

#[nolog]
fn deep<F: Future>(make: impl FnOnce() -> F) -> Deep<F> {
    Deep { call: crate::util::boxed(make), deepest: 0 }
}

/// The measure itself: a frame of a known size is seen, and hardly more than it.
#[test]
#[nolog]
fn a_known_frame_is_measured() {
    on_a_wide_stack(|| async {
        let ((), small) = deep(|| async {}).await;
        let ((), big) = deep(|| async {
            std::hint::black_box([1u8; 300 << 10]);
        })
        .await;
        assert!(small < 32 << 10, "an empty call took {small} bytes");
        assert!((300 << 10..1000 << 10).contains(&big), "a call with 300 KB of its own took {big} bytes");
    });
}

/// Runs `test` on a stack that holds the painted part as well; the engine's own workers keep the default.
#[nolog]
fn on_a_wide_stack<F: Future<Output = ()>>(test: impl FnOnce() -> F + Send + 'static) {
    std::thread::Builder::new()
        .stack_size(PAINTED * 3)
        .spawn(move || tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap().block_on(crate::util::boxed(test)))
        .unwrap()
        .join()
        .unwrap();
}

/// A hub that answers every route the calls below use, for the feeds `build` and `ops`.
#[nolog]
async fn hub(w: &World) -> FakeHub {
    let hub = fake_hub::start(Arc::new(|method: &str, path: &str, b: &Value| {
        let feed = b["feed_id"].as_str().unwrap_or(if path.contains("feed_id=ops") { "ops" } else { "build" });
        let post = json!({ "id": "p10", "seq": "10", "from": "bob.1", "at": "2026-12-25T10:00:00Z", "body": "post 10" });
        match (method, path) {
            ("GET", p) if p.starts_with("/api/feeds/resolve") => {
                (200, json!({ "feed": { "id": feed, "state": { "mode": "subscribe", "listed": true, "rev": "2", "start": "10" } }, "head": "10", "changes": "M1" }))
            }
            ("GET", p) if p.starts_with("/api/feeds/subscribers") => (200, json!({ "items": [{ "from": "bob.1" }], "count": "1" })),
            ("GET", p) if p.starts_with("/api/feeds/body") => (200, Value::String("the whole long text".into())),
            ("GET", p) if p == "/api/feeds" || p.starts_with("/api/feeds?") => (200, json!({ "items": [] })),
            ("POST", "/api/feeds/read") => (200, json!({ "posts": [post], "more": "0", "more_unread": "0" })),
            ("POST", "/api/feeds/subscribe") => (200, json!({ "posts": [], "more": "0", "more_unread": "0" })),
            ("POST", "/api/feeds/delivery") => (200, json!({ "changes": [], "cursor": "M2", "more": false })),
            ("POST", "/api/feeds/state") => (200, json!({ "feed_id": feed, "mode": "off", "listed": true, "rev": "3", "duplicate": false })),
            ("POST", "/api/feeds/send") => (200, json!({ "feed_id": feed, "post_id": "p11", "seq": "11", "at": "2026-12-25T10:00:00Z", "created": false, "duplicate": false })),
            ("POST", "/api/feeds/name") => (200, json!({ "name": b["name"], "by": "us.9", "at": "2026-12-25T10:00:00Z", "duplicate": false })),
            ("POST", "/api/feeds/remove") => (200, json!({ "feed_id": feed, "post_id": b["post_id"], "removed": true, "duplicate": false })),
            ("POST", "/api/feeds/reactions") => (200, json!({ "reactions": [], "duplicate": false })),
            _ => (404, json!({ "code": "not_found", "detail": "no route" })),
        }
    }))
    .await;
    fake_hub::connect(&w.e, w.org, "h1", &hub.url, "us.9");
    hub
}

/// What the calls took, printed the deepest first and held to `BUDGET`.
#[nolog]
fn within_budget(mut took: Vec<(usize, String)>) {
    took.sort_by(|a, b| b.cmp(a));
    for (bytes, call) in &took {
        println!("{:>5} KB  {call}", bytes >> 10);
    }
    let over: Vec<String> = took.iter().filter(|t| t.0 > BUDGET).map(|t| format!("{} KB: {}", t.0 >> 10, t.1)).collect();
    assert!(over.is_empty(), "more than {} KB of stack:\n{}", BUDGET >> 10, over.join("\n"));
}

/// One call as the CLI's MCP message, answered without an error; the stack it took.
#[nolog]
async fn call(w: &World, took: &mut Vec<(usize, String)>, who: &str, tool: &str, args: Value) {
    let me = caller(w, who);
    let said = format!("{who} {tool} {args}");
    let msg = json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": { "name": tool, "arguments": args } });
    let (out, bytes) = deep(|| crate::tools::handle_mcp(&w.e, &me, &msg)).await;
    assert_ne!(out["result"]["isError"], true, "{said}: {out}");
    took.push((bytes, said));
}

#[test]
#[ignore = "needs the isolated orginbox_queue_fixture database"]
#[nolog]
fn every_feed_call_of_an_agent_fits_the_engine_workers_stack() {
    on_a_wide_stack(|| async {
        let w = scene().await;
        let _hub = hub(&w).await;
        let mut took = Vec::new();
        for (who, tool, args) in [
            // the org's first subscription joins on the hub inside the call: the one that overflowed
            ("front", "orgtree_feed", json!({ "action": "subscribe", "feed": "@feed:96f6f426/build" })),
            ("front", "orgtree_feed", json!({ "action": "subscribe", "feed": "@feed:96f6f426/build", "wake": false })),
            ("front", "orgtree_feed", json!({ "action": "list" })),
            ("front", "orgtree_feed", json!({ "action": "read", "feed": "@feed:96f6f426/build" })),
            ("front", "orgtree_feed", json!({ "action": "subscribers", "feed": "@feed:96f6f426/build" })),
            ("front", "orgtree_feed", json!({ "action": "name", "feed": "@feed:96f6f426/build", "name": "Builds" })),
            ("front", "orgtree_message", json!({ "to": "@feed:96f6f426/build", "body": "hello" })),
            ("front", "orgtree_react", json!({ "feed": "@feed:96f6f426/build", "message_id": "p10", "emoji": "👍" })),
            ("front", "orgtree_feed", json!({ "action": "remove", "feed": "@feed:96f6f426/build", "post": "p11" })),
            ("front", "orgtree_feed", json!({ "action": "unsubscribe", "feed": "@feed:96f6f426/build" })),
            ("boss", "orgtree_thread", json!({ "action": "create", "feed": "@feed:96f6f426/ops", "agent": "reader" })),
            ("boss", "orgtree_thread", json!({ "action": "list" })),
            ("reader", "orgtree_feed", json!({ "action": "read", "feed": "@feed:96f6f426/ops" })),
            ("reader", "orgtree_message", json!({ "to": "@feed:96f6f426/ops", "body": "hello" })),
            ("boss", "orgtree_thread", json!({ "action": "close", "feed": "@feed:96f6f426/ops", "agent": "reader" })),
        ] {
            call(&w, &mut took, who, tool, args).await;
        }
        let org = w.e.orgs.by_id(w.org).unwrap();
        for args in [
            json!({ "action": "subscribe", "feed": "@feed:96f6f426/build", "agent": "front" }),
            json!({ "action": "read", "feed": "@feed:96f6f426/build" }),
            json!({ "action": "org", "feed": "@feed:96f6f426/build", "org_references_only": true }),
            json!({ "action": "unsubscribe", "feed": "@feed:96f6f426/build", "agent": "front" }),
        ] {
            let (out, bytes) = deep(|| super::run_as_user(&w.e, &org, &args)).await;
            out.unwrap_or_else(|e| panic!("the user's {args}: {e:#}"));
            took.push((bytes, format!("@user orgtree_feed {args}")));
        }
        within_budget(took);
    });
}

/// The other organization tools that 4.18.0 gave new code.
#[test]
#[ignore = "needs the isolated orginbox_queue_fixture database"]
#[nolog]
fn the_calls_that_read_and_rearrange_the_org_fit_the_engine_workers_stack() {
    on_a_wide_stack(|| async {
        let w = scene().await;
        w.c.execute("UPDATE ot.agents SET grant_credits = 100 WHERE kind = 'agent'", &[]).await.unwrap();
        let mut took = Vec::new();
        for (who, tool, args) in [
            ("boss", "orgtree_chart", json!({})),
            ("boss", "orgtree_state_inspect", json!({})),
            ("boss", "orgtree_message", json!({ "to": "front", "body": "hello" })),
            ("boss", "orgtree_swap", json!({ "a": "front", "b": "plain" })),
            ("boss", "orgtree_retool", json!({ "node": "front", "effort": "high" })),
            ("boss", "orgtree_self_subjugate", json!({ "target": "scout" })),
        ] {
            call(&w, &mut took, who, tool, args).await;
        }
        within_budget(took);
    });
}
