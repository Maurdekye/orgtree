//! Dormant owner boundary. There is no router entry, relay or challenge DTO.
//! The future guard must derive the listener, door, relay, window and scope
//! evidence before forwarding. None of these inputs may come from a body.
use super::{token_ok_headers, TOKEN_HEADER};
use crate::client_tokens::Scope;
use axum::http::{header::AUTHORIZATION, HeaderMap};
use uuid::Uuid;

#[nolog]
pub(super) fn private(path: &str) -> bool {
    path.strip_prefix("/api/orgs/")
        .and_then(|s| s.split_once('/'))
        .is_some_and(|(_, rest)| {
            rest == "net/receiver-verification" || rest.starts_with("net/receiver-verification/")
        })
}

#[derive(Clone, Copy)]
pub(crate) enum Caller {
    Desktop(Uuid),
    Door,
    Relay,
    RemoteWindow,
    Agent,
    App,
    Unknown,
}

#[derive(PartialEq, Eq, Clone, Copy)]
pub(crate) enum Action {
    Status,
    Begin,
    Confirm,
    Cancel,
    Revoke,
}

// Issued per request. No Debug, serde, cached "is owner" bit or token.
pub(crate) struct Owner {
    session: Uuid,
    org: i64,
    slot: String,
    action: Action,
}

#[nolog]
impl Owner {
    pub(crate) fn session(self, org: i64, slot: &str, action: Action) -> Option<Uuid> {
        (self.org == org && self.slot == slot && self.action == action).then_some(self.session)
    }
}

pub(crate) struct Context<'a> {
    pub caller: Caller,
    pub standalone: bool,
    pub scope: Option<&'a Scope>,
    pub launcher_token: &'a str,
    pub headers: &'a HeaderMap,
}

#[nolog]
impl Context<'_> {
    pub(crate) fn authorize(&self, org: i64, slot: &str, action: Action) -> Option<Owner> {
        let Caller::Desktop(session) = self.caller else {
            return None;
        };
        if session.is_nil()
            || self.standalone
            || self.scope.is_some()
            || self.headers.contains_key(crate::remote::HEADER)
            || self.headers.contains_key(AUTHORIZATION)
            || self.headers.get_all(TOKEN_HEADER).iter().count() != 1
            || !token_ok_headers(self.launcher_token, false, self.headers)
        {
            return None;
        }
        Some(Owner {
            session,
            org,
            slot: slot.to_owned(),
            action,
        })
    }
}

#[test]
#[nolog]
fn only_an_explicit_local_desktop_can_authorize_each_action() {
    let mut headers = HeaderMap::new();
    let session = Uuid::from_u128(7);
    let desktop = Caller::Desktop(session);
    let accepts = |h: &HeaderMap, token: &str, caller, standalone, scope: Option<&Scope>| {
        let context = Context {
            headers: h,
            launcher_token: token,
            caller,
            standalone,
            scope,
        };
        context.authorize(1, "s", Action::Begin).is_some()
    };
    assert!(!accepts(&headers, "local", desktop, false, None));
    headers.insert(TOKEN_HEADER, "local".parse().unwrap());
    for action in [
        Action::Status,
        Action::Begin,
        Action::Confirm,
        Action::Cancel,
        Action::Revoke,
    ] {
        let context = Context {
            caller: desktop,
            standalone: false,
            scope: None,
            launcher_token: "local",
            headers: &headers,
        };
        let check = || context.authorize(1, "s", action).unwrap();
        assert!(check().session(1, "s", action) == Some(session));
        assert!(check().session(2, "s", action).is_none());
        assert!(check().session(1, "t", action).is_none());
        let wrong = if action == Action::Begin {
            Action::Confirm
        } else {
            Action::Begin
        };
        assert!(check().session(1, "s", wrong).is_none());
    }
    for caller in [
        Caller::Desktop(Uuid::nil()),
        Caller::Door,
        Caller::Relay,
        Caller::RemoteWindow,
        Caller::Agent,
        Caller::App,
        Caller::Unknown,
    ] {
        assert!(!accepts(&headers, "local", caller, false, None));
    }
    for scope in [
        Scope::Full,
        Scope::Viewer {
            org: "o".into(),
            client_id: "v".into(),
        },
        Scope::Member {
            orgs: vec!["o".into()],
            client_id: "m".into(),
            full: true,
        },
        Scope::Invitation { org: "o".into() },
    ] {
        assert!(!accepts(&headers, "local", desktop, false, Some(&scope)));
    }
    assert!(!accepts(&headers, "local", desktop, true, None));
    assert!(!accepts(&headers, "", desktop, false, None));
    assert!(!accepts(&headers, "wrong", desktop, false, None));
    headers.insert(crate::remote::HEADER, "remote".parse().unwrap());
    assert!(!accepts(&headers, "local", desktop, false, None));
    headers.remove(crate::remote::HEADER);
    headers.insert(AUTHORIZATION, "Bearer local".parse().unwrap());
    assert!(!accepts(&headers, "local", desktop, false, None));
    headers.remove(AUTHORIZATION);
    headers.append(TOKEN_HEADER, "local".parse().unwrap());
    assert!(!accepts(&headers, "local", desktop, false, None));
}

#[test]
#[nolog]
fn omit_bodies_headers_and_targets_before_parsing_even_for_unknown_children() {
    let base = "/api/orgs/demo/net/receiver-verification";
    for suffix in [
        "",
        "/",
        "/status",
        "/begin",
        "/confirm",
        "/cancel",
        "/revoke",
        "/bad/opaque",
    ] {
        let path = format!("{base}{suffix}");
        let uri = format!("{path}?challenge=opaque").parse().unwrap();
        assert!(super::quiet_body(&path, &HeaderMap::new()));
        for verbose in [true, false] {
            assert!(!super::log_headers(&path, verbose));
            assert_eq!(
                super::request_target_for_log(&path, &uri, verbose),
                "[receiver verification]"
            );
        }
    }
    assert!(!private(&format!("{base}-other")));
    assert!(super::log_headers("/api/orgs/demo/net", true));
}
