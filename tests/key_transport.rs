use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
use boat_sdk::{customer_keys::CustomerIdentity, Client, Config, Error};
use serde_json::{json, Value};
use std::sync::Arc;
use wiremock::{
    matchers::{method, path},
    Mock, MockServer, ResponseTemplate,
};

fn fixture() -> Value {
    serde_json::from_str(include_str!("fixtures/customer_key.json")).unwrap()
}
fn keyed(server: &MockServer) -> Client {
    let identity: CustomerIdentity = fixture()["identity"].as_str().unwrap().parse().unwrap();
    Client::from_config(
        Config::new("synthetic")
            .unwrap()
            .with_base_url(&server.uri())
            .unwrap()
            .with_customer_key(Arc::new(identity)),
    )
    .unwrap()
}
#[tokio::test]
async fn repeated_challenge_is_not_replayed_and_local_keys_never_enter_grants() {
    for verb in ["GET", "POST"] {
        let server = MockServer::start().await;
        let client = keyed(&server);
        let f = fixture();
        let local = &f["response"]["customerKeyWraps"][0];
        // A separate, non-local wrap; do not label the same ciphertext both ways.
        let identity: age::x25519::Identity = f["identity"].as_str().unwrap().parse().unwrap();
        let normal = json!({"id":"kw_normal","wrapped":base64::engine::general_purpose::STANDARD.encode(age::encrypt(&identity.to_public(),&[7;32]).unwrap())});
        Mock::given(method(verb))
            .and(path("/example"))
            .respond_with(
                ResponseTemplate::new(428)
                    .set_body_json(json!({"code":"key_required","wraps":[local,normal]})),
            )
            .expect(2)
            .mount(&server)
            .await;
        let result: Result<Value, Error> = if verb == "GET" {
            client.get_json(&["example"], &()).await
        } else {
            client.post_json(&["example"], &json!({"field":true})).await
        };
        assert!(matches!(result,Err(Error::Api{status,..}) if status.as_u16()==428));
        let requests = server.received_requests().await.unwrap();
        let second = &requests[1];
        let grant: Value = if verb == "GET" {
            serde_json::from_slice(
                &URL_SAFE_NO_PAD
                    .decode(second.headers["boat-key-grant"].as_bytes())
                    .unwrap(),
            )
            .unwrap()
        } else {
            let body: Value = second.body_json().unwrap();
            assert_eq!(body["field"], true);
            body["keyGrant"].clone()
        };
        assert_eq!(
            grant,
            json!({"keys":{"kw_normal":base64::engine::general_purpose::STANDARD.encode([7;32])}})
        );
        assert!(requests
            .iter()
            .all(|r| !r.headers.contains_key("boat-private-key")));
    }
}
#[tokio::test]
async fn successful_reads_decrypt_once_without_granting_local_keys() {
    let server = MockServer::start().await;
    let client = keyed(&server);
    Mock::given(method("GET"))
        .respond_with(ResponseTemplate::new(200).set_body_json(&fixture()["response"]))
        .expect(1)
        .mount(&server)
        .await;
    let result: Value = client.get_json(&["example"], &()).await.unwrap();
    assert_eq!(result, json!({"value":{"example":true}}));
}
