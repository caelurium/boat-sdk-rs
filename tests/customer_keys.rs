use boat_sdk::customer_keys::CustomerIdentity;
use boat_sdk::{Client, Config, Error};
use serde_json::{json, Value};
use wiremock::{
    matchers::{body_json, header, method, path},
    Mock, MockServer, ResponseTemplate,
};

#[tokio::test]
async fn pin_checks_the_full_recipient_in_the_selected_account() {
    let server = MockServer::start().await;
    let client = Client::from_config(
        Config::new("synthetic")
            .unwrap()
            .with_base_url(&server.uri())
            .unwrap()
            .with_organization("example-org")
            .unwrap(),
    )
    .unwrap();
    let identity = CustomerIdentity::generate();
    Mock::given(method("GET")).and(path("/account/key")).and(header("x-boat-org","example-org")).respond_with(ResponseTemplate::new(200).set_body_json(json!({"enabled":true,"key":{"publicKey":identity.recipient(),"fingerprint":"example"}}))).expect(2).mount(&server).await;
    assert_eq!(
        client.pin_customer_key(&identity).await.unwrap().recipient,
        identity.recipient()
    );
    assert!(matches!(
        client.pin_customer_key(&CustomerIdentity::generate()).await,
        Err(Error::KeyMismatch)
    ));
}

#[tokio::test]
async fn forget_preserves_the_session_requirement_and_never_retries() {
    let server = MockServer::start().await;
    let client = Client::from_config(
        Config::new("synthetic")
            .unwrap()
            .with_base_url(&server.uri())
            .unwrap(),
    )
    .unwrap();
    Mock::given(method("DELETE"))
        .and(path("/account/key"))
        .and(body_json(json!({"confirm":"example","forget":true})))
        .respond_with(ResponseTemplate::new(403))
        .expect(1)
        .mount(&server)
        .await;
    assert!(matches!(
        client.forget_customer_key("  ").await,
        Err(Error::Request)
    ));
    assert!(
        matches!(client.forget_customer_key("example").await,Err(Error::Api{status,..}) if status.as_u16()==403)
    );
}

// Synthetic pyrage X25519 wrap and AESGCM value, opened with
// boat_sdk.customer_key._open_tree from Python boat-sdk 1.17.0.
fn fixture() -> Value {
    serde_json::from_str(include_str!("fixtures/customer_key.json")).unwrap()
}

#[test]
fn verifies_official_python_owner_proof() {
    let identity: CustomerIdentity = fixture()["identity"].as_str().unwrap().parse().unwrap();
    let expected: boat_sdk::customer_keys::OwnerBinding =
        serde_json::from_str(include_str!("fixtures/customer_owner.json")).unwrap();
    identity.verify_owner_binding(&expected).unwrap();
    let native = identity.owner_binding().unwrap();
    assert_eq!(native.sign_pub, expected.sign_pub);
    assert_eq!(native.sig, expected.sig);
    assert!(CustomerIdentity::generate()
        .verify_owner_binding(&expected)
        .is_err());
}

#[test]
fn opens_python_sealed_json_and_round_trips_identity() {
    let fixture = fixture();
    let identity: CustomerIdentity = fixture["identity"].as_str().unwrap().parse().unwrap();
    assert_eq!(identity.recipient(), fixture["recipient"]);
    let response = identity.open_response(fixture["response"].clone()).unwrap();
    assert_eq!(response, json!({"value":{"example":true}}));
    let fresh = CustomerIdentity::generate();
    let restored = fresh.with_secret(|s| {
        format!("# age-keygen\n{s}\n")
            .parse::<CustomerIdentity>()
            .unwrap()
    });
    assert_eq!(restored.recipient(), fresh.recipient());
}

#[test]
fn rejects_wrong_key_and_modified_value_without_echoing_input() {
    let fixture = fixture();
    let secret = fixture["identity"].as_str().unwrap();
    let identity: CustomerIdentity = secret.parse().unwrap();
    assert!(!format!("{identity:?}").contains(secret));
    assert!(CustomerIdentity::generate()
        .open_response(fixture["response"].clone())
        .is_err());
    let mut response = fixture["response"].clone();
    let text = response["value"]["$sealedJson"].as_str().unwrap();
    let (aad, encoded) = text.rsplit_once('.').unwrap();
    let modified = format!("{aad}.B{}", &encoded[1..]);
    response["value"]["$sealedJson"] = json!(modified);
    let err = identity.open_response(response).unwrap_err();
    assert!(!format!("{err} {err:?}").contains(&modified));
}
