use boat_sdk::{
    customer_keys::CustomerIdentity, sandbox::requests::CreateSandboxRequest, Client, Config,
};
use serde_json::{json, Value};
use std::{
    collections::BTreeMap,
    sync::{
        atomic::{AtomicUsize, Ordering},
        Arc,
    },
};
use wiremock::{
    matchers::{method, path, query_param},
    Mock, MockServer, Request, ResponseTemplate,
};

#[tokio::test]
async fn retry_reuses_sealed_body_and_delivers_to_every_created_sandbox() {
    let server = MockServer::start().await;
    let identity = Arc::new(CustomerIdentity::generate());
    let client = Client::from_config(
        Config::new("synthetic")
            .unwrap()
            .with_base_url(&server.uri())
            .unwrap()
            .with_customer_key(identity.clone()),
    )
    .unwrap();
    Mock::given(method("GET"))
        .and(path("/api/boat/account/key"))
        .and(query_param("for", "create"))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_json(json!({"enabled":true,"key":{"publicKey":identity.recipient()}})),
        )
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path("/api/boat/account/key/content-wraps"))
        .respond_with(ResponseTemplate::new(200))
        .expect(1)
        .mount(&server)
        .await;
    let attempts = AtomicUsize::new(0);
    Mock::given(method("POST")).and(path("/sandboxes")).respond_with(move|_:&Request|{
        if attempts.fetch_add(1,Ordering::SeqCst)==0 {ResponseTemplate::new(503)} else {
            let sandbox=|id|json!({"id":id,"name":id,"state":"starting","desktopAvailable":false,"snapshotAvailable":false});
            ResponseTemplate::new(201).set_body_json(json!({"ok":true,"type":"sandbox.created","status":"starting","sandbox":sandbox("one"),"sandboxes":[sandbox("one"),sandbox("two")]}))
        }
    }).expect(2).mount(&server).await;
    for id in ["one", "two"] {
        Mock::given(method("GET"))
            .and(path(format!("/api/box/boxes/{id}/key-request")))
            .respond_with(
                ResponseTemplate::new(200).set_body_json(json!({"ready":true,"wraps":[]})),
            )
            .expect(1)
            .mount(&server)
            .await;
    }
    let input = CreateSandboxRequest {
        env: Some(BTreeMap::from([(
            "EXAMPLE".into(),
            "sensitive variable".into(),
        )])),
        setup_script: Some("sensitive script".into()),
        count: Some(2),
        ..Default::default()
    };
    assert!(client
        .create_sandbox(&input, Some("example-idem"))
        .await
        .is_err());
    let response = client
        .create_sandbox(&input, Some("example-idem"))
        .await
        .unwrap();
    assert_eq!(response.sandbox.id, "one");
    let requests = server.received_requests().await.unwrap();
    let writes: Vec<_> = requests
        .iter()
        .filter(|r| r.url.path() == "/sandboxes")
        .collect();
    assert_eq!(writes[0].body, writes[1].body);
    let body = writes[0].body_json::<Value>().unwrap();
    assert!(body["env"]["$sealedJson"]
        .as_str()
        .unwrap()
        .starts_with("bk1."));
    assert!(body["setupScript"].as_str().unwrap().starts_with("bk1."));
    assert!(requests
        .iter()
        .all(|r| !String::from_utf8_lossy(&r.body).contains("sensitive")));
}
