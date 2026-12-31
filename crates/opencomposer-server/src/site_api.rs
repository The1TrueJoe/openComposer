//! The server's sites over HTTP, for a program that keeps them while the server runs: add or
//! change one, take one away, list them. On the MCP port, behind its token.
//!
//!   GET    /sites        every site, its proxy's password left out, and whether it's connected
//!   PUT    /sites/<id>   add or replace a site: a sites file entry (the id may be left out)
//!   DELETE /sites/<id>   take a site away
//!
//! A change is saved with the rest of the settings. When it moves the controller (host,
//! address, proxy, web API address), the site's open connection is closed, so the next use
//! connects the new way; pinned certificates are kept while the address stays the same.
//!
//! What it is not: the sites file. That is read once at startup, and when there is one it
//! replaces what was saved here.

use std::sync::Arc;

use axum::Router;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use c4_site::Site;
use c4_site::file::Entry;
use opencomposer_core::state::App;
use serde_json::{Value, json};

pub fn router(app: Arc<App>) -> Router {
    Router::new()
        .route("/sites", get(list))
        .route("/sites/{id}", axum::routing::put(put).delete(remove))
        .with_state(app)
}

fn refuse(status: StatusCode, why: impl Into<String>) -> Response {
    (status, axum::Json(why.into())).into_response()
}

/// A site as this API shows it.
fn shown(s: &Site, connected: &[String]) -> Value {
    let proxy = s.proxy.as_deref().map(|p| match c4_net::Route::parse(Some(p)) {
        Ok(c4_net::Route::Socks5(r)) => {
            let user = r.login.map(|(u, _)| format!("{u}@")).unwrap_or_default();
            format!("socks5://{user}{}:{}", r.host, r.port)
        }
        _ => String::new(),
    });
    json!({
        "id": s.id,
        "name": s.name,
        "host": s.host,
        "mode": s.mode,
        "fingerprint": s.fingerprint,
        "sysman_fingerprint": s.sysman_fingerprint,
        "web_api": s.web_api,
        "web_api_addr": s.web_api_addr,
        "proxy": proxy,
        "address": s.address,
        "mac": s.mac,
        "neighbours": s.neighbours,
        "connected": connected.contains(&s.id),
    })
}

async fn list(State(app): State<Arc<App>>) -> Response {
    let connected = app.connected().await;
    let sites: Vec<Value> = app.config().directors.iter().map(|s| shown(s, &connected)).collect();
    axum::Json(json!({ "sites": sites })).into_response()
}

/// Whether going from `a` to `b` changes how the controller is reached.
fn moved(a: &Site, b: &Site) -> bool {
    a.host != b.host || a.address != b.address || a.proxy != b.proxy || a.web_api_addr != b.web_api_addr
}

async fn put(State(app): State<Arc<App>>, Path(id): Path<String>, body: axum::body::Bytes) -> Response {
    let mut v: Value = match serde_json::from_slice(&body) {
        Ok(v @ Value::Object(_)) => v,
        Ok(_) => return refuse(StatusCode::BAD_REQUEST, "send the site as a JSON object, as in the sites file"),
        Err(e) => return refuse(StatusCode::BAD_REQUEST, format!("bad site: {e}")),
    };
    match v.get("id").and_then(Value::as_str) {
        None => v["id"] = json!(id),
        Some(given) if given != id => {
            return refuse(StatusCode::BAD_REQUEST, format!("the address names site “{id}” but the site says “{given}”"));
        }
        Some(_) => {}
    }
    let entry: Entry = match serde_json::from_value(v) {
        Ok(e) => e,
        Err(e) => return refuse(StatusCode::BAD_REQUEST, format!("bad site: {e}")),
    };
    if let Err(e) = entry.check() {
        return refuse(StatusCode::BAD_REQUEST, e.to_string());
    }
    let mut before = None;
    let mut after = None;
    let saved = app.update_config(|c| {
        let site = entry.to_site(&c.directors);
        match c.directors.iter_mut().find(|d| d.id == id) {
            Some(d) => {
                before = Some(d.clone());
                *d = site.clone();
            }
            None => c.directors.push(site.clone()),
        }
        if c.active_director.is_none() {
            c.active_director = Some(id.clone());
        }
        after = Some(site);
    });
    if let Err(e) = saved {
        return refuse(StatusCode::INTERNAL_SERVER_ERROR, format!("couldn't save the settings: {e}"));
    }
    let after = after.expect("set while saving");
    if before.as_ref().is_some_and(|b| moved(b, &after)) {
        app.disconnect(&id).await;
    }
    tracing::info!(site = %id, host = %after.host, mode = after.mode.as_str(), added = before.is_none(), "site saved");
    let status = if before.is_none() { StatusCode::CREATED } else { StatusCode::OK };
    (status, axum::Json(shown(&after, &app.connected().await))).into_response()
}

async fn remove(State(app): State<Arc<App>>, Path(id): Path<String>) -> Response {
    let mut found = false;
    let saved = app.update_config(|c| {
        let n = c.directors.len();
        c.directors.retain(|d| d.id != id);
        found = c.directors.len() != n;
        if c.active_director.as_deref() == Some(id.as_str()) {
            c.active_director = c.directors.first().map(|d| d.id.clone());
        }
    });
    if let Err(e) = saved {
        return refuse(StatusCode::INTERNAL_SERVER_ERROR, format!("couldn't save the settings: {e}"));
    }
    if !found {
        return refuse(StatusCode::NOT_FOUND, format!("no site “{id}” on this server"));
    }
    app.disconnect(&id).await;
    tracing::info!(site = %id, "site removed");
    StatusCode::NO_CONTENT.into_response()
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::body::Body;
    use axum::http::Request;
    use tower::ServiceExt;

    async fn call(r: &Router, method: &str, uri: &str, body: Value) -> (StatusCode, Value) {
        let req = Request::builder()
            .method(method)
            .uri(uri)
            .header("content-type", "application/json")
            .body(if body.is_null() { Body::empty() } else { Body::from(body.to_string()) })
            .unwrap();
        let res = r.clone().oneshot(req).await.unwrap();
        let status = res.status();
        let bytes = axum::body::to_bytes(res.into_body(), 1 << 20).await.unwrap();
        (status, serde_json::from_slice(&bytes).unwrap_or(Value::Null))
    }

    #[tokio::test]
    async fn adds_changes_and_removes_sites() {
        let dir = std::env::temp_dir().join(format!("oc-sites-api-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let app = App::new(opencomposer_core::config::Paths { data: dir.clone() });
        let r = router(app.clone());

        let site = json!({ "name": "North", "host": "192.0.2.10", "mode": "read_only",
            "proxy": "socks5://grant:secret@proxy.example:1080", "mac": "00:0f:ff:00:00:01" });
        let (st, body) = call(&r, "PUT", "/sites/north", site.clone()).await;
        assert_eq!(st, StatusCode::CREATED, "{body}");
        assert_eq!(body["proxy"], "socks5://grant@proxy.example:1080");
        assert_eq!(app.config().directors[0].proxy.as_deref(), Some("socks5://grant:secret@proxy.example:1080"));
        assert_eq!(app.config().active_director.as_deref(), Some("north"));

        // A pin learned at this address survives a new proxy.
        app.update_config(|c| c.directors[0].fingerprint = Some("ab".into())).unwrap();
        let mut again = site.clone();
        again["proxy"] = json!("socks5://grant2:other@proxy.example:1080");
        let (st, _) = call(&r, "PUT", "/sites/north", again).await;
        assert_eq!(st, StatusCode::OK);
        assert_eq!(app.config().directors[0].fingerprint.as_deref(), Some("ab"));
        assert_eq!(app.config().directors.len(), 1);

        let (st, list) = call(&r, "GET", "/sites", Value::Null).await;
        assert_eq!(st, StatusCode::OK);
        assert_eq!(list["sites"][0]["id"], "north");
        assert_eq!(list["sites"][0]["connected"], false);
        assert!(!list.to_string().contains("other"), "a password in {list}");

        let mut wrong = site.clone();
        wrong["id"] = json!("south");
        assert_eq!(call(&r, "PUT", "/sites/north", wrong).await.0, StatusCode::BAD_REQUEST);
        let mut bad = site.clone();
        bad["proxy"] = json!("http://proxy.example");
        assert_eq!(call(&r, "PUT", "/sites/north", bad).await.0, StatusCode::BAD_REQUEST);
        let mut typo = site.clone();
        typo["hots"] = json!("x");
        assert_eq!(call(&r, "PUT", "/sites/north", typo).await.0, StatusCode::BAD_REQUEST);

        assert_eq!(call(&r, "DELETE", "/sites/north", Value::Null).await.0, StatusCode::NO_CONTENT);
        assert_eq!(call(&r, "DELETE", "/sites/north", Value::Null).await.0, StatusCode::NOT_FOUND);
        assert!(app.config().directors.is_empty());
        assert_eq!(app.config().active_director, None);
        let _ = std::fs::remove_dir_all(dir);
    }
}
