use super::*;

fn fixture() -> (Value, CustomerIdentity) {
    let f = serde_json::from_str(include_str!("../../../tests/fixtures/owner_relay.json")).unwrap();
    let i: Value =
        serde_json::from_str(include_str!("../../../tests/fixtures/customer_key.json")).unwrap();
    (f, i["identity"].as_str().unwrap().parse().unwrap())
}
#[test]
fn verifies_python_attestation_and_opens_python_seal() {
    let (f, identity) = fixture();
    let root = f["root"].as_str().unwrap();
    let vm = trust::attest(&f["body"], root, &identity).unwrap();
    assert_eq!(vm.name, "test-vm");
    assert!(trust::attest(&f["body"], trust::ROOT, &identity).is_err());
    let mut bad = f["body"].clone();
    bad["ownerChain"][0]["rotation"]["issuedAt"] = json!(2);
    assert!(trust::attest(&bad, root, &identity).is_err());
    let vm_key = StaticSecret::from([4; 32]);
    assert_eq!(
        &*seal::open(&vm_key, f["sealed"].as_str().unwrap(), "test-context").unwrap(),
        b"example"
    );
    assert!(seal::open(&vm_key, f["sealed"].as_str().unwrap(), "other").is_err());
}

#[test]
fn opens_typescript_sdk_seal() {
    use bech32::FromBase32;
    let (_, identity) = fixture();
    let secret = identity.with_secret(|s| {
        let (_, words, _) = bech32::decode(s).unwrap();
        let bytes = Vec::<u8>::from_base32(&words).unwrap();
        StaticSecret::from(<[u8; 32]>::try_from(bytes).unwrap())
    });
    let wire: Value =
        serde_json::from_str(include_str!("../../../tests/fixtures/typescript_seal.json")).unwrap();
    assert_eq!(
        &*seal::open(&secret, wire["sealed"].as_str().unwrap(), "example-context").unwrap(),
        b"TypeScript relay value"
    );
}

#[test]
fn authenticates_route_scoped_request_and_nonce_bound_reply() {
    let (f, owner) = fixture();
    let vm = trust::attest(&f["body"], f["root"].as_str().unwrap(), &owner).unwrap();
    let request = RelayRequest::new(
        &vm,
        &owner,
        "/customer-keys",
        &json!({"keys":{"example":"private value"}}),
    )
    .unwrap();
    let parts: Vec<_> = request.auth.split('.').collect();
    let head = String::from_utf8(B64.decode(parts[1]).unwrap()).unwrap();
    let header: Value = serde_json::from_str(&head).unwrap();
    let cert = &header["cert"]["cert"];
    assert_eq!(cert["scopes"], json!(["/customer-keys"]));
    trust::verify(
        owner.signing_key().unwrap().public_key(),
        "boat-owner-cert",
        &cert.to_string(),
        header["cert"]["certSig"].as_str().unwrap(),
    )
    .unwrap();
    trust::verify(
        &PublicKey::from_openssh(cert["sessionPub"].as_str().unwrap()).unwrap(),
        "boat-owner-req",
        &head,
        &String::from_utf8(B64.decode(parts[2]).unwrap()).unwrap(),
    )
    .unwrap();
    let plain = seal::open(
        &StaticSecret::from([4; 32]),
        &request.sealed,
        &format!("test-vm\n/customer-keys\n{}", request.nonce),
    )
    .unwrap();
    assert!(std::str::from_utf8(&plain)
        .unwrap()
        .contains("private value"));
    assert!(!head.contains("private value"));
    let to = B64
        .decode(header["replyPub"].as_str().unwrap())
        .unwrap()
        .try_into()
        .unwrap();
    let sealed = seal::seal(
        to,
        br#"{"success":true}"#,
        &format!("test-vm\n{}", request.nonce),
    )
    .unwrap();
    let signer = PrivateKey::new(Ed25519Keypair::from_seed(&[3; 32]).into(), "vm").unwrap();
    let sig = sign(
        &signer,
        "boat-vm-reply",
        &format!("{}\n{sealed}", request.nonce),
    )
    .unwrap();
    let reply = format!("r1.{}.{sealed}", B64.encode(sig));
    assert_eq!(request.open(&vm, &reply).unwrap(), json!({"success":true}));
    assert!(request.open(&vm, &format!("{reply}x")).is_err());
}
