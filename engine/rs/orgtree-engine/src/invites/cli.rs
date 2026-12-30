//! `orgtree-engine invite ...` on a standalone engine (docs/standalone-engine.md, "Invite files"): it asks the running
//! engine over HTTP with the token of its data folder, so `docker exec` works and there is one place that decides.

use std::io::Write;
use std::process::ExitCode;

use serde_json::{json, Value};

const HELP: &str = "\
orgtree-engine invite create (--org <slug> [--org <slug> ...] | --full-access) --address <url> [--address <url> ...]
                             [--valid 1h|1d|7d] [--name <name>] [--note <text>] [--out <file or folder, or - for the output>]
orgtree-engine invite list
orgtree-engine invite revoke <id>

--org           org access: only this organization (repeat it for more). The file ends in .org-invite.
--full-access   full access: every organization, now and later, and the app settings with the provider sign-ins.
                The file ends in .orgtree-invite.
--address       how other computers reach this engine, like https://orgtree.example.com or http://100.x.y.z:7430.
--valid         how long the invite can be used: 1h, 1d (default) or 7d. It works once.
--name          what this engine is called there, instead of this computer's name.

Treat the file like a password until it has been used.";

/// What the arguments ask for.
#[derive(Debug, PartialEq)]
enum Task {
    Create { body: Value, out: String },
    /// Neither an organization nor full access was chosen: show what there is to choose.
    Choose,
    List,
    Revoke(String),
}

#[nolog]
fn parse(args: &[String]) -> Result<Task, String> {
    match args.first().map(String::as_str) {
        Some("list") if args.len() == 1 => return Ok(Task::List),
        Some("revoke") if args.len() == 2 => return Ok(Task::Revoke(args[1].clone())),
        Some("create") => {}
        _ => return Err(HELP.into()),
    }
    let (mut orgs, mut addresses, mut full, mut out, mut body) = (Vec::new(), Vec::new(), false, ".".to_string(), json!({}));
    let mut rest = args[1..].iter();
    while let Some(flag) = rest.next() {
        if flag == "--full-access" {
            full = true;
            continue;
        }
        let value = rest.next().filter(|v| !v.is_empty()).ok_or_else(|| format!("{flag} needs a value\n\n{HELP}"))?.clone();
        match flag.as_str() {
            "--org" => orgs.push(value),
            "--address" => addresses.push(value),
            "--valid" => body["valid"] = json!(value),
            "--name" => body["name"] = json!(value),
            "--note" => body["note"] = json!(value),
            "--out" => out = value,
            _ => return Err(format!("unknown option {flag}\n\n{HELP}")),
        }
    }
    match (orgs.is_empty(), full) {
        (true, false) => return Ok(Task::Choose),
        (false, true) => return Err("choose organizations or full access, not both".into()),
        _ => {}
    }
    body["access"] = json!(if full { "full" } else { "org" });
    if !full {
        body["orgs"] = json!(orgs);
    }
    body["addresses"] = json!(addresses);
    Ok(Task::Create { body, out })
}

#[nolog]
pub fn run(args: &[String]) -> ExitCode {
    let task = match parse(args) {
        Ok(task) => task,
        Err(why) => {
            eprintln!("{why}");
            return ExitCode::from(2);
        }
    };
    let runtime = match tokio::runtime::Builder::new_current_thread().enable_all().build() {
        Ok(runtime) => runtime,
        Err(error) => {
            eprintln!("orgtree-engine invite: {error}");
            return ExitCode::from(1);
        }
    };
    match runtime.block_on(perform(task)) {
        Ok(()) => ExitCode::SUCCESS,
        Err(why) => {
            eprintln!("orgtree-engine invite: {why}");
            ExitCode::from(1)
        }
    }
}

struct Running {
    base: String,
    token: String,
    http: reqwest::Client,
}

#[nolog]
impl Running {
    /// The engine that runs with this environment's data folder.
    fn find() -> Result<Running, String> {
        let var = |name: &str| std::env::var(name).ok().filter(|v| !v.is_empty());
        let data = var("ORGTREE_DATA").ok_or("ORGTREE_DATA is not set: it is the engine's data folder")?;
        let token = match var("ORGTREE_STANDALONE_TOKEN") {
            Some(token) => token,
            None => std::fs::read_to_string(std::path::Path::new(&data).join("standalone-token"))
                .map_err(|error| format!("the engine's token in {data} could not be read: {error}"))?.trim().to_string(),
        };
        let bind = crate::config::parse_bind(var("ORGTREE_BIND").as_deref()).map_err(|e| e.to_string())?;
        let port = crate::config::parse_port(var("ORGTREE_PORT").as_deref()).map_err(|e| e.to_string())?
            .ok_or("ORGTREE_PORT is not set: say at which port the engine listens")?;
        let ip = if bind.is_unspecified() { std::net::IpAddr::from([127, 0, 0, 1]) } else { bind };
        let http = reqwest::Client::builder().no_proxy().timeout(std::time::Duration::from_secs(20)).build().map_err(|e| e.to_string())?;
        Ok(Running { base: format!("http://{}", std::net::SocketAddr::new(ip, port)), token, http })
    }

    async fn ask(&self, method: reqwest::Method, path: &str, body: Option<&Value>) -> Result<Value, String> {
        let mut request = self.http.request(method, format!("{}{path}", self.base)).bearer_auth(&self.token);
        if let Some(body) = body {
            request = request.json(body);
        }
        let response = request.send().await.map_err(|_| format!("no Orgtree engine answers at {}. Is it running?", self.base))?;
        let ok = response.status().is_success();
        let answer: Value = response.json().await.unwrap_or(Value::Null);
        if ok { Ok(answer) } else { Err(answer["detail"].as_str().unwrap_or("the engine refused this").to_string()) }
    }
}

#[nolog]
async fn perform(task: Task) -> Result<(), String> {
    let engine = Running::find()?;
    match task {
        Task::Choose => {
            let orgs = engine.ask(reqwest::Method::GET, "/api/orgs", None).await?;
            let rows = orgs.as_array().or_else(|| orgs["orgs"].as_array()).cloned().unwrap_or_default();
            eprintln!("Say what the invite gives:\n");
            for org in &rows {
                eprintln!("  --org {:<24} {}", org["slug"].as_str().unwrap_or(""), org["name"].as_str().unwrap_or(""));
            }
            eprintln!("  --full-access{:<17} every organization, now and later, and the app settings\n", "");
            Err("nothing was made".into())
        }
        Task::Create { body, out } => {
            let made = engine.ask(reqwest::Method::POST, "/api/standalone/invites", Some(&body)).await?;
            let (Some(name), Some(content)) = (made["file_name"].as_str(), made["content"].as_str()) else { return Err("the engine answered no file".into()) };
            if out == "-" {
                print!("{content}");
                return std::io::stdout().flush().map_err(|e| e.to_string());
            }
            let path = std::path::Path::new(&out);
            let path = if path.is_dir() { path.join(name) } else { path.to_path_buf() };
            if let Err(error) = save(&path, content) {
                // nobody has the code: an invite without its file is only a risk
                let _ = engine.ask(reqwest::Method::DELETE, &format!("/api/standalone/invites/{}", made["invite"]["id"].as_str().unwrap_or("")), None).await;
                return Err(format!("{} could not be written: {error}. The invite was taken back.", path.display()));
            }
            println!("{}", path.display());
            eprintln!("It works once, until {}. Treat it like a password until it has been used.", made["invite"]["expires_at"].as_str().unwrap_or("it runs out"));
            Ok(())
        }
        Task::List => {
            let listed = engine.ask(reqwest::Method::GET, "/api/standalone/invites", None).await?;
            for invite in listed["invites"].as_array().into_iter().flatten() {
                let gives = if invite["access"] == "full" { "full access".to_string() }
                    else { invite["orgs"].as_array().into_iter().flatten().filter_map(|o| o["slug"].as_str()).collect::<Vec<_>>().join(", ") };
                println!("{}  until {}  {}  {}", invite["id"].as_str().unwrap_or(""), invite["expires_at"].as_str().unwrap_or(""), gives, invite["note"].as_str().unwrap_or(""));
            }
            Ok(())
        }
        Task::Revoke(id) => {
            if uuid::Uuid::parse_str(&id).is_err() {
                return Err("an invite's id is shown by: orgtree-engine invite list".into());
            }
            engine.ask(reqwest::Method::DELETE, &format!("/api/standalone/invites/{id}"), None).await.map(|_| println!("revoked"))
        }
    }
}

/// A new file that only its owner can read; an existing one is never replaced.
#[nolog]
fn save(path: &std::path::Path, content: &str) -> std::io::Result<()> {
    let mut options = std::fs::OpenOptions::new();
    options.create_new(true).write(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    options.open(path)?.write_all(content.as_bytes())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(line: &str) -> Vec<String> {
        line.split(' ').map(str::to_string).collect()
    }

    #[test]
    fn the_command_never_guesses_what_an_invite_gives() {
        assert_eq!(parse(&args("create --address https://a.example")), Ok(Task::Choose));
        assert!(parse(&args("create --org shop --full-access --address https://a.example")).is_err());
        assert!(parse(&args("create --org")).unwrap_err().starts_with("--org needs a value"));
        assert!(parse(&args("create --all")).is_err());
        let Ok(Task::Create { body, out }) = parse(&args("create --org shop --org web --address https://a.example --valid 7d --out -")) else { panic!() };
        assert_eq!((body, out.as_str()), (json!({ "access": "org", "orgs": ["shop", "web"], "addresses": ["https://a.example"], "valid": "7d" }), "-"));
        let Ok(Task::Create { body, .. }) = parse(&args("create --full-access --address https://a.example")) else { panic!() };
        assert_eq!(body, json!({ "access": "full", "addresses": ["https://a.example"] }));
        assert_eq!(parse(&args("list")), Ok(Task::List));
        assert_eq!(parse(&args("revoke abc")), Ok(Task::Revoke("abc".into())));
    }
}
