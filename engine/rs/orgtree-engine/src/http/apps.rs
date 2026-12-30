//! Authenticated user entry point. HTML never receives this route's credential.
use std::sync::Arc;
use axum::{Extension, Json, extract::{Path, State}};
use crate::client_tokens::Scope;
use serde_json::Value;
use crate::engine::Engine;
use super::{error::ApiResult, orgs::org};
#[nolog]
pub async fn request(State(engine):State<Arc<Engine>>,Path(slug):Path<String>,headers:axum::http::HeaderMap,scope:Option<Extension<Scope>>,Json(input):Json<Value>)->ApiResult<Json<Value>> {
    let org=org(&engine,&slug)?;
    if input["action"]=="permission_set"{native_user(&engine,&headers,scope.as_ref().map(|s|&s.0),&org.uuid)?;}
    Ok(Json(crate::domain::apps::run(&engine,&org,None,&input).await?))
}


#[derive(serde::Deserialize)]
pub struct ReadQuery { request:String }
#[nolog]
pub fn read_input(raw:&str)->Result<Value,super::error::ApiError>{
    if raw.len()>8192{return Err(super::error::ApiError::bad_request("Apps read request is too large"));}
    let input:Value=serde_json::from_str(raw).map_err(|_|super::error::ApiError::bad_request("invalid Apps read request"))?;
    use crate::domain::apps::wire::Request;
    if !matches!(crate::domain::apps::wire::parse(&input).map_err(|_|super::error::ApiError::bad_request("invalid Apps read request"))?,Request::List{..}|Request::AppGet{..}|Request::PanelGet{..}|Request::Refs{..}|Request::Events{..}|Request::Listeners{..}|Request::ListenerFires{..}|Request::PermissionHistory{..}){
        return Err(super::error::ApiError::bad_request("GET only supports Apps reads"));
    }
    Ok(input)
}
#[nolog]
pub async fn read(State(engine):State<Arc<Engine>>,Path(slug):Path<String>,axum::extract::Query(query):axum::extract::Query<ReadQuery>)->ApiResult<Json<Value>>{
    let input=read_input(&query.request)?;let org=org(&engine,&slug)?;
    Ok(Json(crate::domain::apps::run(&engine,&org,None,&input).await?))
}
#[cfg(test)] mod tests{
    use super::*;
    #[test] fn custom_apps_get_cannot_mutate_or_choose_identity(){
        for input in [serde_json::json!({"action":"panel_delete","panel":"p","expected_rev":1}),serde_json::json!({"action":"list","org":"other"})]{assert!(read_input(&input.to_string()).is_err());}
        assert!(read_input(r#"{"action":"list","kind":"panels","open":true}"#).is_ok());
        assert!(read_input(r#"{"action":"permission_history","app":"a"}"#).is_ok(),"Permission history is a read");
        assert!(read_input(r#"{"action":"listener_fires","app":"a","listener":"worker/notes"}"#).is_ok(),"a listener's fires are a read");
    }
}

/// Who may host an app panel and decide its grants: a person at a desktop, never an agent, a
/// viewer token or app code. That is this engine's own desktop (its token header), a computer the
/// owner let in through the remote door for one of its organizations (`Scope::Member`: trusted with
/// the organization as its owner is, USER 2026-11-14), or a full client of a standalone engine.
/// USER 2026-12-01 mb295f9ed07af "A + members can grant": members host panels and answer prompts.
#[nolog]
pub(super) fn native_user(engine:&Engine,headers:&axum::http::HeaderMap,scope:Option<&Scope>,org_uuid:&str)->Result<(),super::error::ApiError>{
    if super::token_ok_headers(&engine.cfg.desktop_token,false,headers){return Ok(());}
    match scope{
        // only the remote door makes a member scope (remote_access::admit), after its own org check; checked again here
        Some(Scope::Member{orgs,..}) if orgs.iter().any(|o|o==org_uuid)=>Ok(()),
        Some(Scope::Full) if engine.cfg.standalone=>Ok(()),
        _=>Err(super::error::ApiError::forbidden("app host and permission operations require the desktop user credential")),
    }
}

#[nolog]
pub async fn bridge(State(engine):State<Arc<Engine>>,Path(slug):Path<String>,headers:axum::http::HeaderMap,scope:Option<Extension<Scope>>,Json(input):Json<Value>)->ApiResult<Json<Value>>{
    let org=org(&engine,&slug)?;native_user(&engine,&headers,scope.as_ref().map(|s|&s.0),&org.uuid)?;
    Ok(Json(crate::domain::apps::bridge::run(&engine,&org,&input).await?))
}
/// Desktop windows report which panels they actually run, never authority.
#[nolog]
pub async fn runtime(State(engine):State<Arc<Engine>>,Path(slug):Path<String>,headers:axum::http::HeaderMap,scope:Option<Extension<Scope>>,Json(input):Json<Value>)->ApiResult<Json<Value>>{
    let org=org(&engine,&slug)?;native_user(&engine,&headers,scope.as_ref().map(|s|&s.0),&org.uuid)?;
    Ok(Json(crate::domain::apps::runtime::native(&engine,&org,&input).await?))
}

#[cfg(test)] mod native_control {
    #[test] fn custom_apps_native_guard_rejects_scoped_and_bearer_credentials(){
        let mut engine=crate::engine::Engine::for_tests(std::path::PathBuf::new());
        std::sync::Arc::get_mut(&mut engine).unwrap().cfg.desktop_token="root-test-secret".into();
        let mut headers=axum::http::HeaderMap::new();
        headers.insert("x-orgtree-desktop-token","scoped-client-secret".parse().unwrap());assert!(super::native_user(&engine,&headers,None,"org-a").is_err());
        headers.clear();headers.insert("authorization","Bearer root-test-secret".parse().unwrap());assert!(super::native_user(&engine,&headers,None,"org-a").is_err(),"a Bearer carrying the desktop token on a desktop engine");
        headers.insert("x-orgtree-desktop-token","root-test-secret".parse().unwrap());assert!(super::native_user(&engine,&headers,None,"org-a").is_ok());
    }
    /// USER 2026-12-01 mb295f9ed07af "A + members can grant (Rec.)": a computer let in through the remote door
    /// hosts the panels of an organization it was given and answers their prompts; nobody else without the
    /// desktop token does. The guard is the same for bridge (session, call, decide), runtime and permission_set.
    #[test] fn custom_apps_native_guard_admits_a_member_of_this_org_only(){
        use crate::client_tokens::Scope;
        let mut engine=crate::engine::Engine::for_tests(std::path::PathBuf::new());
        std::sync::Arc::get_mut(&mut engine).unwrap().cfg.desktop_token="root-test-secret".into();
        let none=axum::http::HeaderMap::new();
        let member=Scope::Member{orgs:vec!["org-a".into(),"org-b".into()],client_id:"frame".into(),full:false};
        assert!(super::native_user(&engine,&none,Some(&member),"org-a").is_ok(),"a member of this org hosts and grants");
        assert!(super::native_user(&engine,&none,Some(&member),"org-b").is_ok(),"each org it was given");
        let err=super::native_user(&engine,&none,Some(&member),"org-c").unwrap_err();
        assert_eq!(err.status,axum::http::StatusCode::FORBIDDEN,"an org it was not given");
        assert!(super::native_user(&engine,&none,Some(&Scope::Viewer{org:"org-a".into(),client_id:"v".into()}),"org-a").is_err(),"a viewer never hosts");
        assert!(super::native_user(&engine,&none,Some(&Scope::Invitation{org:"org-a".into()}),"org-a").is_err(),"a one-time code never hosts");
        // an agent or credential-bridge token arrives as a bare header with no scope of its own
        let mut agent=axum::http::HeaderMap::new();agent.insert("authorization","Bearer agent-bridge-secret".parse().unwrap());
        assert!(super::native_user(&engine,&agent,None,"org-a").is_err(),"an agent or bridge token");
        let mut bearer=axum::http::HeaderMap::new();bearer.insert("authorization","Bearer root-test-secret".parse().unwrap());
        assert!(super::native_user(&engine,&bearer,Some(&Scope::Full),"org-a").is_err(),"a full scope on a desktop engine (not standalone) adds nothing");
        // a standalone engine's full client is the person at that engine's desktop
        std::sync::Arc::get_mut(&mut engine).unwrap().cfg.standalone=true;
        assert!(super::native_user(&engine,&none,Some(&Scope::Full),"org-a").is_ok(),"a full client of a standalone engine");
        assert!(super::native_user(&engine,&none,Some(&Scope::Viewer{org:"org-a".into(),client_id:"v".into()}),"org-a").is_err(),"a standalone viewer");
        assert!(super::native_user(&engine,&none,None,"org-a").is_err(),"no credential at all");
    }
}
