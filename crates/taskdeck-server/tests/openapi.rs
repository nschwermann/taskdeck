//! Keeps the checked-in OpenAPI document in step with the code.

#[test]
fn checked_in_openapi_matches_the_code() {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../api/openapi.yaml");
    let checked_in = std::fs::read_to_string(path).unwrap_or_default();
    assert!(
        checked_in == taskdeck_server::openapi::yaml(),
        "api/openapi.yaml is out of date. Regenerate it with:\n\
         cargo run -p taskdeck-server -- openapi > api/openapi.yaml"
    );
}
