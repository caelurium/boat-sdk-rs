use super::*;
use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
use ring::digest;
use serde_json::json;
use std::collections::HashMap;
use wiremock::{
    matchers::{method, path},
    Mock, MockServer, Request, ResponseTemplate,
};

const REDIRECT: &str = "https://app.example/callback?tenant=example";
async fn setup(secret: Option<SecretString>) -> (MockServer, BoatOAuth) {
    let server = MockServer::start().await;
    let origin = server.uri();
    Mock::given(method("GET")).and(path("/.well-known/oauth-authorization-server"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"issuer":origin,"authorization_endpoint":format!("{origin}/discovered/authorize"),"token_endpoint":format!("{origin}/discovered/token"),"revocation_endpoint":format!("{origin}/discovered/revoke")}))).mount(&server).await;
    let oauth = BoatOAuth::discover(&origin, "example-client", REDIRECT, secret)
        .await
        .unwrap();
    (server, oauth)
}
fn params(url: &Url) -> HashMap<String, String> {
    url.query_pairs().into_owned().collect()
}
fn form(request: &Request) -> HashMap<String, String> {
    let mut url = Url::parse("https://example.test").unwrap();
    url.set_query(Some(std::str::from_utf8(&request.body).unwrap()));
    params(&url)
}
fn callback(p: &PendingAuthorization, issuer: &str) -> Url {
    let mut url = Url::parse(REDIRECT).unwrap();
    url.query_pairs_mut()
        .append_pair("state", &params(p.authorization_url())["state"])
        .append_pair("iss", issuer);
    url
}
fn token_reply() -> ResponseTemplate {
    ResponseTemplate::new(200).set_body_json(json!({"token_type":"Bearer","access_token":"example-access","refresh_token":"example-refresh","expires_in":3600,"scope":"account.read"}))
}

#[tokio::test]
async fn rotates_tokens_and_revokes_with_the_replacement() {
    let (server, oauth) = setup(Some(SecretString::new("example-client-secret"))).await;
    Mock::given(method("POST"))
        .and(path("/discovered/token"))
        .respond_with(token_reply())
        .expect(1)
        .mount(&server)
        .await;
    let replacement = oauth
        .refresh(&SecretString::new("previous-token"))
        .await
        .unwrap();
    assert_eq!(replacement.refresh_token.expose_secret(), "example-refresh");
    assert_eq!(replacement.access_token.expose_secret(), "example-access");
    Mock::given(method("POST"))
        .and(path("/discovered/revoke"))
        .respond_with(ResponseTemplate::new(200))
        .expect(1)
        .mount(&server)
        .await;
    oauth.revoke(&replacement.refresh_token).await.unwrap();
    let requests = server.received_requests().await.unwrap();
    let refresh = form(&requests[1]);
    assert_eq!(refresh["refresh_token"], "previous-token");
    assert_eq!(refresh["grant_type"], "refresh_token");
    assert_eq!(refresh["client_secret"], "example-client-secret");
    assert_eq!(form(&requests[2])["token"], "example-refresh");
    assert!(requests.iter().all(|r| r.url.query().is_none()
        && !r.headers.contains_key("authorization")
        && !r.headers.contains_key("x-boat-org")));
}

#[tokio::test]
async fn refresh_failure_is_redacted_and_not_replayed() {
    for status in [400, 502] {
        let (server, oauth) = setup(None).await;
        let reply = if status == 400 {
            ResponseTemplate::new(400).set_body_json(
                json!({"error":"invalid_grant","error_description":"private diagnostic"}),
            )
        } else {
            ResponseTemplate::new(502).set_body_string("private diagnostic")
        };
        Mock::given(method("POST"))
            .and(path("/discovered/token"))
            .respond_with(reply)
            .expect(1)
            .mount(&server)
            .await;
        let err = oauth
            .refresh(&SecretString::new("old-token"))
            .await
            .unwrap_err();
        assert!(!format!("{err:?} {err}").contains("private diagnostic"));
        assert!(
            matches!(err,OAuthError::Server{status:s,code} if s.as_u16()==status && code==(status==400).then_some("invalid_grant"))
        );
        assert!(
            !form(server.received_requests().await.unwrap().last().unwrap())
                .contains_key("client_secret")
        );
    }
}

#[tokio::test]
async fn discovers_endpoints_and_redeems_bound_code_for_granted_scopes() {
    for confidential in [false, true] {
        let (server, oauth) =
            setup(confidential.then(|| SecretString::new("example-secret"))).await;
        let p = oauth.begin(&["account.read", "sandbox.read"]).unwrap();
        assert_eq!(p.authorization_url().path(), "/discovered/authorize");
        let query = params(p.authorization_url());
        assert_eq!(query["scope"], "account.read sandbox.read");
        assert_eq!(query["code_challenge_method"], "S256");
        assert!(!query.contains_key("code_verifier") && !query.contains_key("client_secret"));
        assert_ne!(
            params(oauth.begin(&[]).unwrap().authorization_url())["state"],
            query["state"]
        );
        let mut cb = callback(&p, &server.uri());
        cb.query_pairs_mut().append_pair("code", "example +code");
        Mock::given(method("POST"))
            .and(path("/discovered/token"))
            .respond_with(token_reply())
            .expect(1)
            .mount(&server)
            .await;
        let tokens = p.exchange(cb.as_str()).await.unwrap();
        assert_eq!(tokens.scopes, ["account.read"]);
        assert!(!format!("{tokens:?}").contains("example-access"));
        let requests = server.received_requests().await.unwrap();
        let req = requests.last().unwrap();
        let data = form(req);
        assert_eq!(data["code"], "example +code");
        assert_eq!(data["redirect_uri"], REDIRECT);
        assert_eq!(data["grant_type"], "authorization_code");
        assert_eq!(data["client_id"], "example-client");
        assert_eq!(
            data.get("client_secret").map(String::as_str),
            confidential.then_some("example-secret")
        );
        assert_eq!(
            URL_SAFE_NO_PAD.encode(digest::digest(
                &digest::SHA256,
                data["code_verifier"].as_bytes()
            )),
            query["code_challenge"]
        );
        assert!(requests
            .iter()
            .all(|r| !r.headers.contains_key("authorization")
                && !r.headers.contains_key("x-boat-org")));
    }
}

#[tokio::test]
async fn rejects_mismatched_callbacks_and_denial_without_token_request() {
    let (server, oauth) = setup(None).await;
    for case in [
        "state",
        "issuer",
        "destination",
        "denied",
        "duplicate",
        "tenant",
    ] {
        let p = oauth.begin(&["account.read"]).unwrap();
        let mut cb = callback(&p, &server.uri());
        let mut pairs = params(&cb);
        match case {
            "state" => {
                pairs.insert("state".into(), "wrong".into());
            }
            "issuer" => {
                pairs.insert("iss".into(), "https://other.example".into());
            }
            "destination" => cb.set_path("/other"),
            "tenant" => {
                pairs.remove("tenant");
            }
            _ => {}
        }
        cb.set_query(None);
        cb.query_pairs_mut().extend_pairs(pairs);
        if case == "denied" {
            cb.query_pairs_mut().append_pair("error", "access_denied");
        } else {
            cb.query_pairs_mut().append_pair("code", "example");
        }
        if case == "duplicate" {
            cb.query_pairs_mut().append_pair("state", "other");
        }
        let err = p.exchange(cb.as_str()).await.unwrap_err();
        if case == "denied" {
            assert!(matches!(err, OAuthError::AccessDenied));
        } else {
            assert!(matches!(err, OAuthError::Callback));
        }
    }
    assert_eq!(server.received_requests().await.unwrap().len(), 1);
}
