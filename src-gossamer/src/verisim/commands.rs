// SPDX-License-Identifier: MPL-2.0
// Copyright (c) 2026 Jonathan D.A. Jewell (hyperpolymath) <j.d.a.jewell@open.ac.uk>

//! VeriSimDB IPC command handlers. Each returns the server's JSON body as
//! text, or an error naming the URL and status. See [`super`] for the routes.

use super::{api_endpoint, orch_endpoint, segment};
use crate::http_client;
use serde_json::json;

/// `GET /api/v1/health`.
pub async fn verisim_health() -> Result<String, String> {
    http_client::get_raw(&api_endpoint(5), "/health").await
}

/// `POST /api/v1/vcl/execute` with `{"query": vcl}` (verisim-api's
/// `VclExecuteRequest`).
pub async fn verisim_vcl_execute(vcl: String) -> Result<String, String> {
    http_client::post_json_raw(&api_endpoint(10), "/vcl/execute", &json!({ "query": vcl })).await
}

/// `GET /api/v1/octads?limit&offset` (defaults 100 and 0).
pub async fn verisim_octads_list(
    limit: Option<u64>,
    offset: Option<u64>,
) -> Result<String, String> {
    let path = format!(
        "/octads?limit={}&offset={}",
        limit.unwrap_or(100),
        offset.unwrap_or(0)
    );
    http_client::get_raw(&api_endpoint(10), &path).await
}

/// `GET /api/v1/octads/{id}`.
pub async fn verisim_octads_get(entity_id: String) -> Result<String, String> {
    http_client::get_raw(
        &api_endpoint(10),
        &format!("/octads/{}", segment(&entity_id)),
    )
    .await
}

/// `GET /api/v1/drift/entity/{id}`.
pub async fn verisim_drift_entity(entity_id: String) -> Result<String, String> {
    http_client::get_raw(
        &api_endpoint(10),
        &format!("/drift/entity/{}", segment(&entity_id)),
    )
    .await
}

/// `POST /api/v1/normalizer/trigger/{id}`.
pub async fn verisim_normalizer_trigger(entity_id: String) -> Result<String, String> {
    let path = format!("/normalizer/trigger/{}", segment(&entity_id));
    http_client::post_json_raw(&api_endpoint(30), &path, &json!({})).await
}

/// `GET {VERISIMDB_ORCH_URL}/status`.
pub async fn verisim_orch_status() -> Result<String, String> {
    http_client::get_raw(&orch_endpoint(5), "/status").await
}

/// `POST /api/v1/state/{key}` with `{"state": state}`. Not served by
/// verisim-api today; the 404 is returned as an error.
pub async fn verisim_save_state(key: String, state: String) -> Result<String, String> {
    let path = format!("/state/{}", segment(&key));
    http_client::post_json_raw(&api_endpoint(10), &path, &json!({ "state": state })).await
}

/// `GET /api/v1/state/{key}`. Not served by verisim-api today; the 404 is
/// returned as an error.
pub async fn verisim_load_state(key: String) -> Result<String, String> {
    http_client::get_raw(&api_endpoint(10), &format!("/state/{}", segment(&key))).await
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_http::Server;

    /// Run `f` with `VERISIMDB_URL` pointed at a canned server.
    fn with_server<F, Fut>(
        responses: Vec<(u16, &str)>,
        url_suffix: &str,
        f: F,
    ) -> Vec<crate::test_http::Request>
    where
        F: FnOnce() -> Fut,
        Fut: std::future::Future<Output = ()>,
    {
        let _env = crate::test_env::lock();
        let server = Server::start(
            responses
                .into_iter()
                .map(|(s, b)| (s, b.to_string()))
                .collect(),
        )
        .expect("test server");
        std::env::set_var("VERISIMDB_URL", format!("{}{}", server.base, url_suffix));
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap()
            .block_on(f());
        std::env::remove_var("VERISIMDB_URL");
        server.finish()
    }

    #[test]
    fn calls_the_routes_verisim_api_serves() {
        let ok = (200, "{\"ok\":1}");
        let reqs = with_server(vec![ok; 6], "", || async {
            verisim_health().await.unwrap();
            verisim_octads_list(Some(5), Some(10)).await.unwrap();
            verisim_octads_get("a/b".into()).await.unwrap();
            verisim_vcl_execute("SELECT * FROM octads".into())
                .await
                .unwrap();
            verisim_drift_entity("e1".into()).await.unwrap();
            verisim_normalizer_trigger("e1".into()).await.unwrap();
        });
        let got: Vec<(String, String)> = reqs
            .iter()
            .map(|r| (r.method.clone(), r.path.clone()))
            .collect();
        let want = [
            ("GET", "/api/v1/health"),
            ("GET", "/api/v1/octads?limit=5&offset=10"),
            ("GET", "/api/v1/octads/a%2Fb"),
            ("POST", "/api/v1/vcl/execute"),
            ("GET", "/api/v1/drift/entity/e1"),
            ("POST", "/api/v1/normalizer/trigger/e1"),
        ];
        assert_eq!(
            got,
            want.iter()
                .map(|(m, p)| (m.to_string(), p.to_string()))
                .collect::<Vec<_>>()
        );
        // verisim-api's VclExecuteRequest reads `query`, not `vcl`.
        let body: serde_json::Value = serde_json::from_str(&reqs[3].body).unwrap();
        assert_eq!(body, json!({ "query": "SELECT * FROM octads" }));
    }

    #[test]
    fn an_api_prefixed_url_is_not_doubled() {
        let reqs = with_server(vec![(200, "{}")], "/api/v1", || async {
            verisim_health().await.unwrap();
        });
        assert_eq!(reqs[0].path, "/api/v1/health");
    }

    #[test]
    fn failures_are_errors_not_empty_data() {
        let reqs = with_server(vec![(404, "not found"), (500, "boom")], "", || async {
            let err = verisim_load_state("k".into()).await.unwrap_err();
            assert!(err.contains("404"), "{err}");
            let err = verisim_octads_list(None, None).await.unwrap_err();
            assert!(err.contains("500"), "{err}");
        });
        assert_eq!(reqs[0].path, "/api/v1/state/k");
        assert_eq!(reqs[1].path, "/api/v1/octads?limit=100&offset=0");
    }

    #[test]
    fn an_unreachable_server_is_an_error() {
        let _env = crate::test_env::lock();
        // Port 9 (discard) on loopback: nothing listens there.
        std::env::set_var("VERISIMDB_URL", "http://127.0.0.1:9");
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let err = rt.block_on(verisim_health()).unwrap_err();
        std::env::remove_var("VERISIMDB_URL");
        assert!(err.contains("failed"), "{err}");
    }
}
