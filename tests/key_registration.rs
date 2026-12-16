use boat_sdk::{customer_keys::CustomerIdentity, Client, Config, Error};
use serde_json::{json, Value};
use wiremock::{
    matchers::{method, path},
    Mock, MockServer, ResponseTemplate,
};

#[tokio::test]
async fn storage_failure_precedes_registration_and_private_values_never_reach_boat() {
    let server = MockServer::start().await;
    let client = Client::from_config(
        Config::new("synthetic")
            .unwrap()
            .with_base_url(&server.uri())
            .unwrap(),
    )
    .unwrap();
    assert!(client
        .create_customer_key(|_| async { Err(Error::Configuration) })
        .await
        .is_err());
    assert!(server.received_requests().await.unwrap().is_empty());
    let f: Value = serde_json::from_str(include_str!("fixtures/customer_key.json")).unwrap();
    let identity: CustomerIdentity = f["identity"].as_str().unwrap().parse().unwrap();
    for (verb, endpoint, response) in [
        ("GET", "account/key", json!({"enabled":false})),
        (
            "GET",
            "environments",
            json!({"environments":[{"id":"example","envContents":"A=synthetic-secret","secretFiles":[{"path":"example","contents":"file-secret"}],"latestVersionNumber":2}]}),
        ),
        (
            "POST",
            "account/key/challenge",
            json!({"token":"test","challenge":f["response"]["customerKeyWraps"][0]["wrapped"]}),
        ),
        (
            "POST",
            "account/key",
            json!({"enabled":true,"key":{"publicKey":identity.recipient()},"removedSetupScripts":[{"environment":"example","repository":"repo","version":2,"script":"script-secret"}]}),
        ),
        ("POST", "account/key/content-wraps", json!({})),
        ("PUT", "environments/example", json!({})),
    ] {
        Mock::given(method(verb))
            .and(path(format!("/api/boat/{endpoint}")))
            .respond_with(ResponseTemplate::new(200).set_body_json(response))
            .expect(1)
            .mount(&server)
            .await;
    }
    let activation = client.use_customer_key(&identity).await.unwrap();
    assert!(activation.pending_environments.is_empty());
    assert_eq!(
        activation.scripts[0].contents.expose_secret(),
        "script-secret"
    );
    let req = server.received_requests().await.unwrap();
    let wrap = &req
        .iter()
        .find(|r| r.url.path().ends_with("content-wraps"))
        .unwrap()
        .body_json::<Value>()
        .unwrap()["wraps"][0];
    let update = req
        .iter()
        .find(|r| r.method == "PUT")
        .unwrap()
        .body_json::<Value>()
        .unwrap();
    let opened=identity.open_response(json!({"customerKeyWraps":[wrap],"vars":update["envContents"],"files":{"$sealedJson":update["secretFiles"]}})).unwrap();
    assert_eq!(opened["vars"], "A=synthetic-secret");
    assert_eq!(opened["files"][0]["contents"], "file-secret");
    assert_eq!(update["basedOnVersion"], 2);
    for r in req {
        let body = std::str::from_utf8(&r.body).unwrap();
        for private in [
            "synthetic-secret",
            "script-secret",
            "file-secret",
            "AGE-SECRET-KEY",
        ] {
            assert!(!body.contains(private));
        }
    }
}
