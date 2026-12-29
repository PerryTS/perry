//! The signature check of images.
//!
//! With [`ENV`] on, an image runs only as `name@digest`, where `cosign` confirmed
//! the digest. A tag can name another image between the check and the start, so
//! nothing starts by its tag.

use crate::backend::ContainerBackend;
use crate::error::{ComposeError, Result};
use crate::types::ComposeService;

const ENV: &str = "PERRY_CONTAINER_VERIFY_IMAGES";

pub const CHAINGUARD_IDENTITY: &str =
    "https://github.com/chainguard-images/images/.github/workflows/release.yaml@refs/heads/main";
pub const CHAINGUARD_ISSUER: &str = "https://token.actions.githubusercontent.com";

/// Does the setting demand verified images? A word it does not know is an error.
fn demands_verified(setting: Option<&str>) -> std::result::Result<bool, String> {
    match setting.map(str::to_ascii_lowercase).as_deref() {
        None | Some("" | "0" | "off" | "false" | "no") => Ok(false),
        Some("1" | "on" | "true" | "yes" | "enforce" | "strict") => Ok(true),
        Some(other) => Err(format!(
            "{ENV} is {other:?}: write 1 to demand verified images, or 0 to turn the check off"
        )),
    }
}

fn required() -> Result<bool> {
    let setting = std::env::var_os(ENV);
    let setting = setting.as_ref().map(|value| value.to_string_lossy());
    demands_verified(setting.as_deref()).map_err(ComposeError::validation)
}

fn refused(image: &str, reason: impl Into<String>) -> ComposeError {
    ComposeError::VerificationFailed {
        image: image.to_string(),
        reason: reason.into(),
    }
}

/// The one digest that all entries of `cosign verify` name.
fn confirmed_digest(stdout: &[u8]) -> Option<String> {
    let entries: Vec<serde_json::Value> = serde_json::from_slice(stdout).ok()?;
    let digest = |entry: &serde_json::Value| {
        let digest = entry.pointer("/critical/image/docker-manifest-digest")?;
        let digest = digest.as_str()?;
        let hex = digest.strip_prefix("sha256:")?;
        (hex.len() == 64 && hex.bytes().all(|b| b.is_ascii_hexdigit())).then(|| digest.to_string())
    };
    let first = digest(entries.first()?)?;
    let same = |entry| digest(entry).as_ref() == Some(&first);
    entries.iter().all(same).then_some(first)
}

/// Check the signature of `image` and return the name to start it by.
pub async fn verify_image(image: &str) -> Result<String> {
    let output = crate::rt::Command::new("cosign")
        .args([
            "verify",
            "--certificate-identity",
            CHAINGUARD_IDENTITY,
            "--certificate-oidc-issuer",
            CHAINGUARD_ISSUER,
            "--",
            image,
        ])
        .output()
        .await
        .map_err(|e| refused(image, format!("cosign did not run: {e}")))?;
    if !output.status.success() {
        return Err(refused(image, String::from_utf8_lossy(&output.stderr)));
    }
    let digest = confirmed_digest(&output.stdout)
        .ok_or_else(|| refused(image, "cosign named no single digest"))?;
    let name = image.split_once('@').map_or(image, |(name, _)| name);
    Ok(format!("{name}@{digest}"))
}

/// The name to start `image` by.
pub async fn checked_image(image: &str) -> Result<String> {
    if required()? {
        verify_image(image).await
    } else {
        Ok(image.to_string())
    }
}

/// An image that is built here has no signature.
pub fn check_build(image: &str) -> Result<()> {
    if required()? {
        return Err(refused(
            image,
            "an image that is built here has no signature",
        ));
    }
    Ok(())
}

/// `service` with the image to start it by.
pub async fn checked_service(name: &str, service: &ComposeService) -> Result<ComposeService> {
    let mut checked = service.clone();
    if service.needs_build() {
        check_build(&service.image_ref(name))?;
    } else if let Some(image) = &service.image {
        checked.image = Some(checked_image(image).await?);
    } else if required()? {
        return Err(refused(name, "the service names no image"));
    }
    Ok(checked)
}

/// Check the image of a container that exists. One that was created by a tag may
/// hold another image than the tag names now, so it is refused.
pub async fn check_container(backend: &dyn ContainerBackend, id: &str) -> Result<()> {
    if !required()? {
        return Ok(());
    }
    let image = backend.inspect(id).await?.image;
    if !image.contains('@') {
        return Err(refused(
            &image,
            format!("container {id} was created without the check"),
        ));
    }
    verify_image(&image).await.map(drop)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_known_words_turn_the_check_on_or_off() {
        for on in ["1", "on", "true", "YES", "enforce", "strict"] {
            assert_eq!(demands_verified(Some(on)), Ok(true), "{on}");
        }
        for off in [
            None,
            Some(""),
            Some("0"),
            Some("off"),
            Some("False"),
            Some("no"),
        ] {
            assert_eq!(demands_verified(off), Ok(false), "{off:?}");
        }
        for unknown in ["warn", "enforced", " 1", "2"] {
            assert!(demands_verified(Some(unknown)).is_err(), "{unknown}");
        }
    }

    #[test]
    fn the_digest_comes_from_every_entry_of_cosign() {
        let entry = |digest: &str| {
            format!(r#"{{"critical":{{"image":{{"docker-manifest-digest":"{digest}"}}}}}}"#)
        };
        let (a, b) = (format!("sha256:{:064}", 1), format!("sha256:{:064}", 2));
        let of =
            |entries: &[String]| confirmed_digest(format!("[{}]", entries.join(",")).as_bytes());
        assert_eq!(of(&[entry(&a), entry(&a)]), Some(a.clone()));
        assert_eq!(of(&[entry(&a), entry(&b)]), None);
        assert_eq!(of(&[entry(&a), "{}".into()]), None);
        assert_eq!(of(&[entry("sha256:1")]), None);
        assert_eq!(of(&[]), None);
        assert_eq!(confirmed_digest(b"usage"), None);
    }
}
