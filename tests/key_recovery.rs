use base64::{engine::general_purpose::STANDARD, Engine};
use boat_sdk::{
    customer_keys::{CustomerIdentity, RecoveryTarget},
    Client, Config,
};
use serde_json::{json, Value};
use std::sync::atomic::{AtomicUsize, Ordering};
use wiremock::{
    matchers::{method, path, query_param},
    Mock, MockServer, Request, ResponseTemplate,
};

#[tokio::test]
async fn rotation_resumes_after_activation_without_starting_another_rotation() {
    let server = MockServer::start().await;
    let client = Client::from_config(
        Config::new("synthetic")
            .unwrap()
            .with_base_url(&server.uri())
            .unwrap(),
    )
    .unwrap();
    let f: Value = serde_json::from_str(include_str!("fixtures/customer_key.json")).unwrap();
    let old: CustomerIdentity = f["identity"].as_str().unwrap().parse().unwrap();
    let new = CustomerIdentity::generate();
    let mut wrap = f["response"]["customerKeyWraps"][0].clone();
    wrap["keyId"] = json!("old");
    let reads = AtomicUsize::new(0);
    Mock::given(method("GET"))
        .and(path("/api/boat/account/key/rotation/wraps"))
        .respond_with(move |_: &Request| {
            ResponseTemplate::new(200).set_body_json(
                json!({"wraps":if reads.fetch_add(1,Ordering::SeqCst)<2{vec![&wrap]}else{vec![]}}),
            )
        })
        .mount(&server)
        .await;
    let writes = AtomicUsize::new(0);
    Mock::given(method("POST"))
        .and(path("/api/boat/account/key/rotation/wraps"))
        .respond_with(move |_: &Request| {
            ResponseTemplate::new(if writes.fetch_add(1, Ordering::SeqCst) == 0 {
                503
            } else {
                200
            })
        })
        .expect(2)
        .mount(&server)
        .await;
    for (route, response) in [
        (
            "account/key",
            json!({"enabled":true,"key":{"publicKey":new.recipient()}}),
        ),
        ("account/key/sandbox-owners", json!({"sandboxes":[]})),
        ("account/key/owned-ledger", json!({"entries":[]})),
    ] {
        Mock::given(method("GET"))
            .and(path(format!("/api/boat/{route}")))
            .respond_with(ResponseTemplate::new(200).set_body_json(response))
            .mount(&server)
            .await;
    }
    assert!(client.rotate_customer_key(&old, &new).await.is_err());
    assert_eq!(client.rotate_customer_key(&old, &new).await.unwrap(), 1);
    assert!(!server.received_requests().await.unwrap().iter().any(|r| r
        .url
        .path()
        .ends_with("/challenge")
        || r.url.path().ends_with("/rotation")));
}

#[tokio::test]
async fn interrupted_recovery_rewraps_to_current_identity_without_granting_the_key() {
    let server = MockServer::start().await;
    let client = Client::from_config(
        Config::new("synthetic")
            .unwrap()
            .with_base_url(&server.uri())
            .unwrap(),
    )
    .unwrap();
    let f: Value = serde_json::from_str(include_str!("fixtures/customer_key.json")).unwrap();
    let old: CustomerIdentity = f["identity"].as_str().unwrap().parse().unwrap();
    let current = CustomerIdentity::generate();
    let status = json!({"enabled":true,"key":{"id":"new","publicKey":current.recipient()},"oldKeys":[{"id":"old","publicKey":old.recipient()}]});
    Mock::given(method("GET"))
        .and(path("/api/boat/account/key"))
        .respond_with(ResponseTemplate::new(200).set_body_json(status))
        .mount(&server)
        .await;
    let mut wrap = f["response"]["customerKeyWraps"][0].clone();
    wrap["keyId"] = json!("old");
    let reads = AtomicUsize::new(0);
    Mock::given(method("GET"))
        .and(path("/api/boat/account/key/held-wraps"))
        .and(query_param("keyId", "old"))
        .respond_with(move |_: &Request| {
            let wraps = if reads.fetch_add(1, Ordering::SeqCst) < 2 {
                vec![&wrap]
            } else {
                vec![]
            };
            ResponseTemplate::new(200).set_body_json(json!({"wraps":wraps}))
        })
        .mount(&server)
        .await;
    let writes = AtomicUsize::new(0);
    Mock::given(method("POST"))
        .and(path("/api/boat/account/key/rotation/wraps"))
        .respond_with(move |_: &Request| {
            ResponseTemplate::new(if writes.fetch_add(1, Ordering::SeqCst) == 0 {
                503
            } else {
                200
            })
        })
        .expect(2)
        .mount(&server)
        .await;
    assert!(client
        .recover_customer_key(&old, RecoveryTarget::BoatManaged)
        .await
        .is_err());
    assert!(client
        .recover_customer_key(&old, RecoveryTarget::Current(&current))
        .await
        .is_err());
    assert_eq!(
        client
            .recover_customer_key(&old, RecoveryTarget::Current(&current))
            .await
            .unwrap(),
        1
    );
    let requests = server.received_requests().await.unwrap();
    let request = requests.iter().rfind(|r| r.method == "POST").unwrap();
    let body: Value = serde_json::from_slice(&request.body).unwrap();
    let item = &body["items"][0];
    let mut response = f["response"].clone();
    response["customerKeyWraps"][0]["wrapped"] = item["wrapped"].clone();
    assert_eq!(
        current.open_response(response).unwrap()["value"],
        json!({"example":true})
    );
    for r in requests {
        let body = String::from_utf8(r.body).unwrap();
        assert!(
            !body.contains("AGE-SECRET-KEY")
                && !body.contains(&STANDARD.encode((0..32u8).collect::<Vec<_>>()))
        );
    }
}
