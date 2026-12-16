use boat_sdk::customer_keys::CustomerIdentity;
use serde_json::{json, Value};

// Synthetic pyrage X25519 wrap and AESGCM value, opened with
// boat_sdk.customer_key._open_tree from Python boat-sdk 1.17.0.
fn fixture() -> Value {
    serde_json::from_str(include_str!("fixtures/customer_key.json")).unwrap()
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
