//! The licence key of the build hub.

use anyhow::{Context, Result, bail};
use serde::Deserialize;

#[derive(Deserialize)]
struct RegisterResponse {
    license_key: String,
}

/// Claim an anonymous licence key from the hub.
pub(crate) fn auto_register_license(server_url: &str) -> Result<String> {
    let client = perry_http_client::Client::new();
    let resp = client
        .execute(
            perry_http_client::Request::post(format!("{server_url}/api/v1/license/register"))
                .json_body("{}".into()),
        )
        .context("Failed to register license")?;
    if !resp.is_success() {
        let body = resp.text();
        bail!("License registration failed: {body}");
    }
    let reg: RegisterResponse = serde_json::from_slice(&resp.body)?;
    Ok(reg.license_key)
}
