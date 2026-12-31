//! A managed login's model evidence belongs to the checked account in that
//! folder. The primary catalog has its own lifecycle in providers::mod.
use super::{agy_auth::{self, CatalogIdentity, Login}, agy_models, agy_offers_in, catalog, Engine, AGY_MODELS_REUSE};
use std::{collections::HashMap, path::{Path, PathBuf}, sync::{Arc, Mutex}, time::Instant};

#[derive(Default)]
pub(super) struct Profiles {
    checked: Mutex<HashMap<String, Checked>>,
    read: tokio::sync::Mutex<()>,
}

struct Checked {
    home: PathBuf,
    identity: CatalogIdentity,
    models: Option<(Instant, Vec<String>)>,
}

/// Only a named, isolated preflight may associate a refreshed file stamp
/// with a prior list. A different login in the same folder starts empty.
#[nolog]
pub(super) fn verified(engine: &Engine, login: &Login, identity: CatalogIdentity) {
    let Login::Profile { id, home } = login else { return };
    let mut rows = engine.providers.agy_profiles.checked.lock().unwrap_or_else(|p| p.into_inner());
    if let Some(row) = rows.get_mut(id) {
        if row.home == *home && row.identity.principal == identity.principal {
            row.identity = identity;
            return;
        }
    }
    rows.insert(id.clone(), Checked { home: home.clone(), identity, models: None });
}

#[nolog]
pub(super) fn forget(engine: &Engine, id: &str) {
    engine.providers.agy_profiles.checked.lock().unwrap_or_else(|p| p.into_inner()).remove(id);
}

#[nolog]
fn enabled(a: &crate::accounts::AccountInfo) -> bool {
    a.provider == catalog::GOOGLE && !a.ambient && !a.is_apikey() && a.enabled
        && !matches!(a.auth.as_str(), "signed_out" | "unauthenticated")
        && a.config_dir.as_deref().is_some_and(|d| !d.trim().is_empty())
}

#[nolog]
pub(super) fn models(engine: &Engine, login: &Login) -> Option<(Instant, Vec<String>)> {
    let Login::Profile { id, home } = login else { return None };
    let identity = {
        let rows = engine.providers.agy_profiles.checked.lock().unwrap_or_else(|p| p.into_inner());
        let row = rows.get(id).filter(|r| r.home == *home)?;
        row.models.as_ref()?;
        row.identity
    };
    if !agy_auth::profile_matches(engine, login, identity) { return None; }
    let rows = engine.providers.agy_profiles.checked.lock().unwrap_or_else(|p| p.into_inner());
    rows.get(id).filter(|r| r.home == *home && r.identity == identity)?.models.clone()
}

#[nolog]
pub(super) fn offered(engine: &Engine, tier: &str) -> bool {
    let view = engine.accounts.view();
    view.all().into_iter().filter(|a| enabled(a)).any(|a| {
        let login = agy_auth::login_of(&view, Some(&a.id));
        models(engine, &login).is_some_and(|(_, ids)| agy_offers_in(&engine.catalog, tier, &ids))
    })
}

#[nolog]
pub(super) fn all_models(engine: &Engine) -> Vec<String> {
    let view = engine.accounts.view();
    let mut out = Vec::new();
    for a in view.all().into_iter().filter(|a| enabled(a)) {
        let login = agy_auth::login_of(&view, Some(&a.id));
        if let Some((_, ids)) = models(engine, &login) {
            out.extend(ids);
        }
    }
    out
}

/// Apply only a result from the command's own checked identity. A successful
/// empty list is authoritative. Transient failures leave the receipt alone.
#[nolog]
fn apply(engine: &Engine, login: &Login, result: Result<agy_models::Catalog, agy_models::ReadError>) {
    let Login::Profile { id, home } = login else { return };
    match result {
        Ok(agy_models::Catalog { ids, identity: Some(identity) }) if agy_auth::profile_matches(engine, login, identity) => {
            let mut rows = engine.providers.agy_profiles.checked.lock().unwrap_or_else(|p| p.into_inner());
            if let Some(row) = rows.get_mut(id).filter(|r| r.home == *home && r.identity == identity) {
                row.models = Some((Instant::now(), ids));
            }
        }
        Err(agy_models::ReadError::Auth(agy_auth::Failure::SignedOut | agy_auth::Failure::NotIsolated
            | agy_auth::Failure::UnsupportedVersion)) => forget(engine, id),
        _ => {}
    }
}

#[nolog]
pub(super) async fn refresh(engine: &Arc<Engine>, exe: &Path, only: Option<&str>) {
    let _guard = engine.providers.agy_profiles.read.lock().await;
    let view = engine.accounts.view();
    let logins: Vec<_> = view.all().into_iter().filter(|a| enabled(a))
        .map(|a| agy_auth::login_of(&view, Some(&a.id))).collect();
    engine.providers.agy_profiles.checked.lock().unwrap_or_else(|p| p.into_inner())
        .retain(|id, _| logins.iter().any(|l| l.account() == Some(id.as_str())));
    let mut read = false;
    for login in logins {
        if only.is_some() && only != login.account() { continue; }
        if models(engine, &login).is_some_and(|(at, _)| at.elapsed() < AGY_MODELS_REUSE) { continue; }
        apply(engine, &login, agy_models::read_for(engine, exe, &login).await);
        agy_auth::wake_if_newly_held(engine, &login).await;
        read = true;
    }
    if read { super::publish(engine); }
}

#[cfg(test)]
mod tests {
    use super::*;
    use super::super::{agy_offered, agy_offered_on, agy_run_model, payload};
    use std::sync::Arc;

    #[tokio::test]
    async fn profile_only_neon_is_listed_and_admitted_even_with_primary_signed_out() {
        let root = std::env::temp_dir().join(format!("orgtree-agy-offers-{}", crate::util::random_hex(6)));
        let home = root.join("profile");
        let dir = home.join(".gemini").join("antigravity-cli");
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("antigravity-oauth-token");
        std::fs::write(&file, b"synthetic").unwrap();
        let mut account = crate::usage::agy_reading_tests::profile("google-2");
        account.config_dir = Some(home.to_string_lossy().into_owned());
        let mut engine = Engine::for_tests(root.clone());
        Arc::get_mut(&mut engine).unwrap().accounts = crate::accounts::Accounts::for_tests(vec![account]);
        agy_auth::catalog_test_metadata(&engine, Ok(None));
        engine.providers.state.rcu(|s| {
            let mut st = (**s).clone();
            st.agy.installed = true;
            st.agy_signed_out = Some(true);
            st.probed = true;
            st
        });
        let account = Some("google-2");
        let login = agy_auth::login_of(&engine.accounts.view(), account);
        let checked = |who| agy_auth::catalog_identity_of(agy_auth::profile_stamp(&home).unwrap().unwrap(), Some(who)).unwrap();
        let a = checked("a@example.invalid");
        let receipt = |identity| Ok(agy_models::Catalog { ids: vec!["gemini-4-neon-high".into(), "gemini-5-titanium-xhigh".into()], identity: Some(identity) });
        verified(&engine, &login, a);
        apply(&engine, &login, receipt(a));
        assert!(agy_offered(&engine, "neon"));
        assert!(agy_offered_on(&engine, "neon", account));
        assert!(!agy_offered_on(&engine, "neon", None));
        assert_eq!(agy_run_model(&engine, "titanium", "fallback".into(), account), "gemini-5-titanium");
        assert_eq!(crate::org_accounts::best_allowed_for(&engine, "synthetic", "neon", None).as_deref(), account);
        let providers = payload(&engine);
        let google = providers["providers"].as_array().unwrap().iter().find(|p| p["id"] == catalog::GOOGLE).unwrap();
        assert!(google["tiers"].as_array().unwrap().iter().any(|t| t["tier"] == "neon"));
        apply(&engine, &login, Err(agy_models::ReadError::Exit(Some(1))));
        assert!(agy_offered(&engine, "neon"), "transient error keeps this principal's offer");
        std::fs::write(&file, b"synthetic changed").unwrap();
        assert!(!agy_offered(&engine, "neon"), "unverified credential change");
        let renewed = checked("a@example.invalid");
        verified(&engine, &login, renewed);
        assert!(agy_offered(&engine, "neon"), "same named login after rotation");
        let b = checked("b@example.invalid");
        verified(&engine, &login, b);
        apply(&engine, &login, receipt(renewed));
        assert!(!agy_offered(&engine, "neon"), "late read from the previous principal");
        apply(&engine, &login, receipt(b));
        assert!(agy_offered(&engine, "neon"));
        apply(&engine, &login, Ok(agy_models::Catalog { ids: vec![], identity: Some(b) }));
        assert!(!agy_offered(&engine, "neon"), "successful omission wins");
        apply(&engine, &login, receipt(b));
        apply(&engine, &login, Err(agy_models::ReadError::Auth(agy_auth::Failure::SignedOut)));
        assert!(!agy_offered(&engine, "neon"));
        std::fs::remove_dir_all(&root).unwrap();
    }
}
