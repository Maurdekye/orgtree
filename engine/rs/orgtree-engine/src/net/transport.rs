//! Mail-hub request transport shared with the read-only health Test.
use super::*;

// The initial connection must fail before short (two-second) health/typing
// request deadlines expire. A total request timeout cannot safely be replayed:
// it may occur after the server accepted a write.
pub(super) const DIRECT_CONNECT_TIMEOUT:Duration=Duration::from_secs(1);

static PROXY:LazyLock<reqwest::Client>=LazyLock::new(||reqwest::Client::builder()
    .connect_timeout(Duration::from_secs(5))
    .redirect(reqwest::redirect::Policy::none())
    .user_agent(concat!("orgtree-engine/",env!("CARGO_PKG_VERSION")))
    .build().expect("mail hub proxy client"));

#[nolog]
pub(crate) fn is_loopback_url(url:&reqwest::Url)->bool {
    let Some(host)=url.host_str() else {return false};
    if host.eq_ignore_ascii_case("localhost")||host.to_ascii_lowercase().ends_with(".localhost") {
        return true;
    }
    let bare=host.strip_prefix('[').and_then(|s|s.strip_suffix(']')).unwrap_or(host);
    bare.parse::<std::net::IpAddr>().is_ok_and(|ip|ip.is_loopback())
}

#[nolog]
pub(super) async fn healthz(address:&str,timeout:Duration)->Option<Value> {
    healthz_with_token(address,None,timeout).await
}

#[nolog]
pub(super) async fn healthz_with_token(address:&str,token:Option<&str>,timeout:Duration)->Option<Value> {
    let mut req=HTTP.get(format!("{address}/healthz")).timeout(timeout);
    if let Some(tok)=token.filter(|t|!t.is_empty()) {
        req=req.header("X-Hub-Token",tok);
    }
    let response=send(req).await.ok()?;
    if !response.status().is_success(){return None;}
    response.json::<Value>().await.ok().filter(Value::is_object)
}

#[nolog]
pub(super) async fn healthz_for(engine:&Engine,address:&str,timeout:Duration)->Option<Value> {
    let tok=engine.net.tokens.token_for(engine,address);
    healthz_with_token(address,tok.as_deref(),timeout).await
}

#[nolog]
fn attach_hub_token(engine:&Engine,mut request:reqwest::Request)->reqwest::Request {
    if request.url().path().ends_with("/api/tokens/redeem") {
        return request;
    }
    if request.headers().contains_key("x-hub-token") {
        return request;
    }
    if let Some(tok)=engine.net.tokens.token_for_url(engine,request.url()) {
        if let Ok(val)=reqwest::header::HeaderValue::from_str(&tok) {
            request.headers_mut().insert("x-hub-token",val);
        }
    }
    request
}

#[nolog]
fn retryable(error:&reqwest::Error,url:&reqwest::Url)->bool {
    // All mail clients disable redirects: reqwest's error URL alone does
    // NOT identify an initial connect failure after an automatic redirect.
    // With no redirects, a response/read failure cannot be replayed here.
    // Never fall back to a system/env proxy for loopback URLs so local hub
    // credentials cannot leak to an external proxy while the local hub restarts.
    !is_loopback_url(url)&&error.is_connect()&&error.url()==Some(url)
}

#[nolog]
pub(crate) async fn send(request:reqwest::RequestBuilder)->Result<reqwest::Response> {
    send_with_proxy(request,&PROXY).await
}

#[nolog]
pub(crate) async fn send_for(engine:&Engine,request:reqwest::RequestBuilder)->Result<reqwest::Response> {
    send_for_with_proxy(engine,request,&PROXY).await
}

#[nolog]
pub(super) async fn send_for_with_proxy(engine:&Engine,request:reqwest::RequestBuilder,proxy:&reqwest::Client)->Result<reqwest::Response> {
    let (client,request)=request.build_split();
    let request=attach_hub_token(engine,request?);
    let url=request.url().clone();let replay=request.try_clone();
    let response=match client.execute(request).await {
        Err(error) if retryable(&error,&url)&&replay.is_some()=>proxy.execute(replay.unwrap()).await,
        result=>result,
    }?;
    final_response(response)
}

/// Callers supply no-redirect direct/proxy clients; configured URLs must be
/// final hub endpoints. Return 3xx responses instead of following them.
#[nolog]
pub(super) async fn send_with_proxy(request:reqwest::RequestBuilder,proxy:&reqwest::Client)->Result<reqwest::Response> {
    let (client,request)=request.build_split();let request=request?;
    let url=request.url().clone();let replay=request.try_clone();
    let response=match client.execute(request).await {
        Err(error) if retryable(&error,&url)&&replay.is_some()=>proxy.execute(replay.unwrap()).await,
        result=>result,
    }?;
    final_response(response)
}

#[nolog]
fn final_response(response:reqwest::Response)->Result<reqwest::Response> {
    // reqwest error_for_status accepts 3xx. Reject centrally so downloads,
    // uploads and health callers cannot mistake redirect bodies for data.
    anyhow::ensure!(!response.status().is_redirection(),"mail hub returned HTTP {}; configure the final hub URL",response.status().as_u16());
    Ok(response)
}

/// Streaming upload bodies must be opened separately for each attempt.
#[nolog]
pub(super) async fn stream<F,Fut>(build:F)->Result<reqwest::Response>
where F:FnMut(reqwest::Client)->Fut,
      Fut:std::future::Future<Output=Result<reqwest::RequestBuilder>> {
    stream_with_proxy(build,&PROXY).await
}

#[nolog]
pub(super) async fn stream_for<F,Fut>(engine:&Engine,mut build:F)->Result<reqwest::Response>
where F:FnMut(reqwest::Client)->Fut,
      Fut:std::future::Future<Output=Result<reqwest::RequestBuilder>> {
    let request=attach_hub_token(engine,build(HTTP.clone()).await?.build()?);
    let url=request.url().clone();
    let response=match HTTP.execute(request).await {
        Err(error) if retryable(&error,&url)=>{
            let retry_req=attach_hub_token(engine,build(PROXY.clone()).await?.build()?);
            PROXY.execute(retry_req).await?
        }
        result=>result?,
    };
    final_response(response)
}

#[nolog]
pub(super) async fn stream_with_proxy<F,Fut>(mut build:F,proxy:&reqwest::Client)->Result<reqwest::Response>
where F:FnMut(reqwest::Client)->Fut,
      Fut:std::future::Future<Output=Result<reqwest::RequestBuilder>> {
    let request=build(HTTP.clone()).await?.build()?;
    let url=request.url().clone();
    let response=match HTTP.execute(request).await {
        Err(error) if retryable(&error,&url)=>build(proxy.clone()).await?.send().await?,
        result=>result?,
    };
    final_response(response)
}
