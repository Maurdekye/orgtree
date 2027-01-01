//! Shared scope vocabulary for Orgtree tools. Missing switches preserve the
//! historical grant; explicit denial is inherited through the scope chain.
use serde_json::{json, Map, Value};

pub const GROUPS: &[&str] = &["docket", "team", "messaging", "inspection", "watchdogs", "runtime", "user", "orgmod", "logo"];
/// User 2026-10-15 22:10Z: on by default, as the other tool groups.
pub const LOGO_DEFAULT: bool = true;

#[nolog]
pub fn enabled(tools: &Value, group: &str) -> bool {
    // Provisional compatibility: an explicit old Logo denial also denies the
    // replacement category until the user explicitly changes that category.
    if group=="orgmod" {
        return tools.pointer("/orgtree/orgmod").and_then(Value::as_bool)
            .or_else(||tools.pointer("/orgtree/logo").and_then(Value::as_bool)).unwrap_or(true);
    }
    tools.get("orgtree").and_then(|g| g.get(group)).and_then(Value::as_bool)
        .unwrap_or(if group == "logo" { LOGO_DEFAULT } else { true })
}

/// Reject misspelled or non-boolean grants at mutation boundaries. A missing
/// group remains compatible with existing scopes; invalid input is not a grant.
#[logged]
pub fn validate(tools: &Value) -> anyhow::Result<()> {
    if let Some(groups) = tools.get("orgtree") {
        let Some(groups) = groups.as_object() else {
            crate::refuse!(BadRequest, "tools.orgtree must be an object of group switches");
        };
        for (name, value) in groups {
            if !GROUPS.contains(&name.as_str()) {
                crate::refuse!(BadRequest, "unknown Orgtree tool group {name}");
            }
            if !value.is_boolean() {
                crate::refuse!(BadRequest, "tools.orgtree.{name} must be true or false");
            }
        }
    }
    Ok(())
}

#[nolog]
pub fn normalize(tools: &Value) -> Value {
    Value::Object(GROUPS.iter().map(|g| ((*g).to_owned(), json!(enabled(tools, g)))).collect())
}

#[nolog]
pub fn intersect(child: &Value, parent: &Value) -> Value {
    Value::Object(GROUPS.iter().map(|g| ((*g).to_owned(), json!(enabled(child, g) && enabled(parent, g)))).collect())
}

/// None means an unknown tool, not an unrestricted tool. Status, next turn,
/// session and interrupt have empty prerequisite lists: every agent must be
/// able to report done/blocked, to inspect its own next turn even with every
/// group switched off, to ask where its turns run and to end (and restart)
/// its own turn (docket let-agents-query-machine-sign-in-state-and-which).
/// Storage is there for every agent to empty its own temp folder; `allows_call` asks for more for the rest.
/// Interrupting another agent still needs `runtime`, which
/// `control::interrupt` checks.
#[nolog]
pub fn required(name: &str) -> Option<&'static [&'static str]> {
    Some(match name.strip_prefix("orgtree_")? {
        "status" | "next_turn" | "session" | "interrupt" | "storage" => &[],
        "apps" | "org_logo" | "hub_invite" | "backup" => &["orgmod"],
        "work" => &["docket"],
        "staff" => &["docket", "team"],
        "hire" | "project" | "rehire" | "retire" | "dissolve" | "move" | "reorder" | "rename" | "reallocate"
        | "switch_model" | "cheap_compact" | "compact" | "retool" | "swap" | "self_subjugate" | "fast_defaults" | "import" | "duplicate" => &["team"],
        "message" | "send_notice" | "inbox" | "react" | "audience" | "transfers" | "block" | "lockdown" | "thread" | "feed" => &["messaging"],
        "chart" | "state_inspect" | "context_inspect" | "usage" | "list_tiers" | "list_orgs" | "read_transcript" | "read_reply_source" | "read_scratch" | "files" | "export" => &["inspection"],
        "watchdog" => &["watchdogs"],
        "halt" | "unhalt" | "thaw" | "unstick" | "continue_on" | "account_mark" => &["runtime"],
        "ask" | "withdraw_ask" | "present" | "send_file" | "request_credits" | "request_scope" => &["user"],
        _ => return None,
    })
}

#[nolog]
pub fn allows(tools: &Value, name: &str) -> bool {
    // Project administration is team-gated; watchdog-only callers get a
    // restricted card and call gate so every slot claimant can release.
    if name == "orgtree_project" {
        return enabled(tools,"team") || enabled(tools,"watchdogs");
    }
    required(name).is_some_and(|groups| groups.iter().all(|g| enabled(tools, g)))
}

/// Shared dispatch boundary for action-bearing tools.
#[nolog]
pub fn allows_call(tools: &Value, name: &str, args: &Value) -> bool {
    if name == "orgtree_list_tiers" && args["refresh"].as_bool() == Some(true) {
        return allows(tools, name) && enabled(tools, "runtime");
    }
    if name == "orgtree_storage" {
        let own = args["scope"].as_str().unwrap_or("self") == "self" && args["node"].is_null() && args["include_shared"].as_bool() != Some(true);
        return if args["action"] == "sizes" { enabled(tools, "inspection") } else { own || enabled(tools, "team") };
    }
    if name == "orgtree_project" && !enabled(tools,"team") {
        return enabled(tools,"watchdogs")
            && matches!(args["action"].as_str(),Some("slots"|"release_slot"|"dead_letters"|"retry_dead_letter"|"drop_dead_letter"|"fire_event"|"listeners"|"held_jobs"))
            && !args["force"].as_bool().unwrap_or(false);
    }
    allows(tools, name)
}

/// Group requests reuse scope cards' existing `kind: tool` identity.
#[nolog]
pub fn request_group(name: &str) -> Option<&str> {
    if name=="orgtree.logo" {return Some("orgmod");}
    name.strip_prefix("orgtree.").filter(|g| GROUPS.contains(g))
}

#[logged]
pub fn grant_requested(tools: &mut Value, name: &str) {
    if let Some(group) = request_group(name) {
        if !tools["orgtree"].is_object() { tools["orgtree"] = json!({}); }
        tools["orgtree"][group] = json!(true);
    } else {
        tools[name] = json!(true);
    }
}

#[logged]
pub fn schema() -> Value {
    let properties: Map<String, Value> = GROUPS.iter().map(|g| ((*g).to_owned(), json!({"type": "boolean"}))).collect();
    json!({"type": "object", "properties": properties, "additionalProperties": false,
        "description": "Orgtree tool groups (omitted groups stay on); status reporting and self next-turn reads are always available. staff needs docket and team."})
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn storage_empties_the_own_temp_folder_without_a_group_and_nothing_else() {
        let off = |g: &str| json!({"orgtree":{g:false}});
        let may = |tools: &Value, args: Value| allows_call(tools, "orgtree_storage", &args);
        assert!(may(&off("team"), json!({"action":"empty_temp"})) && may(&off("inspection"), json!({"action":"empty_temp","scope":"self"})));
        for args in [json!({"action":"empty_temp","scope":"team"}), json!({"action":"empty_temp","node":"bob"}), json!({"action":"empty_temp","include_shared":true})] {
            assert!(!may(&off("team"), args.clone()) && may(&json!({}), args));
        }
        assert!(!may(&off("inspection"), json!({"action":"sizes"})) && may(&off("team"), json!({"action":"sizes","scope":"org"})));
    }

    #[test]
    fn provider_status_refresh_requires_runtime_and_inspection() {
        let no_runtime = json!({"orgtree":{"runtime":false}});
        assert!(allows_call(&no_runtime,"orgtree_list_tiers",&json!({})));
        assert!(!allows_call(&no_runtime,"orgtree_list_tiers",&json!({"refresh":true})));
        assert!(!allows_call(&json!({"orgtree":{"inspection":false}}),"orgtree_list_tiers",&json!({"refresh":true})));
        assert!(allows_call(&json!({}),"orgtree_list_tiers",&json!({"refresh":true})));
    }

    #[test]
    fn invalid_group_grants_are_refused() {
        for bad in [json!({"orgtree":null}), json!({"orgtree":{"docket":"false"}}), json!({"orgtree":{"typo":false}})] {
            assert!(validate(&bad).is_err());
        }
        assert!(validate(&json!({})).is_ok());
        assert!(validate(&json!({"orgtree":{"docket":false}})).is_ok());
    }

    #[test]
    fn every_served_tool_has_a_group_and_status_survives_all_off() {
        let off = json!({"orgtree": GROUPS.iter().map(|g| ((*g).to_owned(), json!(false))).collect::<Map<_,_>>()});
        for tool in crate::tools::defs::implemented() {
            assert!(required(tool).is_some(), "unclassified tool: {tool}");
            assert!(allows(&json!({}), tool), "default lost {tool}");
            assert_eq!(allows(&off, tool), matches!(*tool, "orgtree_status" | "orgtree_next_turn" | "orgtree_session" | "orgtree_interrupt" | "orgtree_storage"), "all off: {tool}");
        }
        assert!(!allows(&json!({}), "orgtree_unknown"));
        assert!(!allows(&json!({"orgtree":{"docket":false}}), "orgtree_staff"));
        assert!(!allows(&json!({"orgtree":{"team":false}}), "orgtree_staff"));
    }

    /// Docket let-agents-query-machine-sign-in-state-and-which: every agent
    /// may ask where its turns run, whatever its tool groups, as it may report
    /// its status.
    #[test]
    fn the_session_query_is_served_to_every_agent() {
        let off = json!({"orgtree": GROUPS.iter().map(|g| ((*g).to_owned(), json!(false))).collect::<Map<_,_>>()});
        assert!(crate::tools::defs::implemented().contains(&"orgtree_session"), "orgtree_session is not served");
        assert_eq!(required("orgtree_session"), Some(&[][..]));
        assert!(allows(&off, "orgtree_session"));
        let card = crate::tools::defs::list().into_iter().find(|t| t["name"] == "orgtree_session").expect("no orgtree_session card");
        assert_eq!(card["inputSchema"]["required"], json!([]), "it takes no arguments");
    }

    /// The user, 2026-10-16 12:05Z: every agent may end its own turn, and have
    /// a new one start at once (orgtree_interrupt on itself, `restart`).
    #[test]
    fn every_agent_may_interrupt_itself() {
        let off = json!({"orgtree": GROUPS.iter().map(|g| ((*g).to_owned(), json!(false))).collect::<Map<_,_>>()});
        assert_eq!(required("orgtree_interrupt"), Some(&[][..]));
        assert!(allows(&off, "orgtree_interrupt"));
        let card = crate::tools::defs::list().into_iter().find(|t| t["name"] == "orgtree_interrupt").expect("no orgtree_interrupt card");
        assert_eq!(card["inputSchema"]["properties"]["restart"]["type"], "boolean", "{card}");
    }

    #[test]
    fn logo_defaults_on_and_inherits_denials_separately_from_user_and_team() {
        const _: () = assert!(LOGO_DEFAULT);
        assert_eq!(required("orgtree_org_logo"),Some(&["orgmod"][..]));
        assert!(allows(&json!({"orgtree":{"user":false,"team":false}}),"orgtree_org_logo"));
        assert!(!allows(&json!({"orgtree":{"logo":false}}),"orgtree_org_logo"));
        assert_eq!(intersect(&json!({"orgtree":{"logo":true}}),&json!({"orgtree":{"logo":false}}))["logo"],false);
        assert!(validate(&json!({"orgtree":{"logo":true}})).is_ok());
        let mut tools=json!({});
        grant_requested(&mut tools,"orgtree.logo");
        assert_eq!(tools["orgtree"]["orgmod"],true);
        assert_eq!(schema()["properties"]["logo"]["type"],"boolean");
    }
}


#[cfg(test)]
mod custom_apps_contract_tests {
    use super::*;
    #[test]
    fn custom_apps_are_org_modifying_tools() {
        assert_eq!(required("orgtree_apps"),Some(&["orgmod"][..]));
        assert_eq!(required("orgtree_org_logo"),Some(&["orgmod"][..]));
        let denied=serde_json::json!({"orgtree":{"orgmod":false}});
        assert!(!allows(&denied,"orgtree_apps"));
        assert!(!allows(&denied,"orgtree_org_logo"));
        // Existing explicit Logo refusals cannot turn into a new grant.
        assert!(!allows(&serde_json::json!({"orgtree":{"logo":false}}),"orgtree_org_logo"));
    }
    #[test]
    fn custom_apps_card_exposes_saved_copies_and_revision_checked_state() {
        let card=crate::tools::defs::list().into_iter().find(|c|c["name"]=="orgtree_apps")
            .expect("custom apps tool is missing");
        let p=&card["inputSchema"]["properties"];
        for action in ["list","app_get","app_create","app_update","app_delete","panel_open",
            "panel_get","panel_update","panel_duplicate","panel_delete","state_set","state_patch","event","events"] {
            assert!(p["action"]["enum"].as_array().unwrap().contains(&json!(action)),"missing {action}");
        }
        assert_eq!(p["expected_rev"]["type"],"integer");
    }
}
