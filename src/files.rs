//! Pictures and sounds that the user points to: an https address or a data URI.

use crate::discord::{App, deny};
use anyhow::Result;
use base64::{Engine, engine::general_purpose::STANDARD};
use futures_util::StreamExt;

const MAX: usize = 10 * 1024 * 1024;

pub struct File {
    pub bytes: Vec<u8>,
    pub extension: &'static str,
    mime: &'static str,
}

impl File {
    pub fn data_uri(&self) -> String {
        format!("data:{};base64,{}", self.mime, STANDARD.encode(&self.bytes))
    }
}

/// Trusts the content, not the name or the server's claim about it.
fn detect(bytes: Vec<u8>) -> Result<File> {
    let (mime, extension) = match bytes.as_slice() {
        [0x89, b'P', b'N', b'G', ..] => ("image/png", "png"),
        [0xff, 0xd8, 0xff, ..] => ("image/jpeg", "jpg"),
        [b'G', b'I', b'F', b'8', ..] => ("image/gif", "gif"),
        [
            b'R',
            b'I',
            b'F',
            b'F',
            _,
            _,
            _,
            _,
            b'W',
            b'E',
            b'B',
            b'P',
            ..,
        ] => ("image/webp", "webp"),
        [b'O', b'g', b'g', b'S', ..] => ("audio/ogg", "ogg"),
        [b'I', b'D', b'3', ..] | [0xff, 0xfb | 0xf3 | 0xf2, ..] => ("audio/mpeg", "mp3"),
        [b'{', ..] => ("application/json", "json"),
        _ => return deny("That file is not a PNG, JPEG, GIF, WebP, MP3, OGG or Lottie file."),
    };
    Ok(File {
        bytes,
        extension,
        mime,
    })
}

/// Checks the address while a plan is being made, without fetching anything.
pub fn check(address: &str) -> Result<()> {
    let ok = address.starts_with("data:")
        || (address.len() <= 2000
            && url::Url::parse(address).is_ok_and(|u| {
                u.scheme() == "https"
                    && matches!(u.host(), Some(url::Host::Domain(_)))
                    && u.username().is_empty()
                    && u.password().is_none()
            }));
    if ok {
        Ok(())
    } else {
        deny("Files must be given as an https address or a data URI.")
    }
}

pub async fn load(app: &App, address: &str) -> Result<File> {
    check(address)?;
    if let Some(data) = address.strip_prefix("data:") {
        let Some((_, data)) = data.split_once(";base64,") else {
            return deny("Data URIs must be base64.");
        };
        return match STANDARD.decode(data.trim()) {
            Ok(bytes) => detect(bytes),
            Err(_) => deny("That data URI is not valid base64."),
        };
    }
    // Refuses private addresses and redirects, like every address a stranger gives us.
    let response = match app.untrusted_web.get(address).send().await {
        Ok(r) if r.status().is_success() => r,
        _ => return deny("That file could not be downloaded. Use a direct, public https address."),
    };
    let mut bytes = Vec::new();
    let mut stream = response.bytes_stream();
    while let Some(chunk) = stream.next().await {
        bytes.extend_from_slice(&chunk?);
        if bytes.len() > MAX {
            return deny("That file is larger than 10 MB.");
        }
    }
    detect(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_known_files_and_safe_addresses() {
        assert_eq!(
            detect(vec![0x89, b'P', b'N', b'G', 1]).unwrap().mime,
            "image/png"
        );
        assert!(detect(b"<html>".to_vec()).is_err());
        assert!(check("https://example.com/a.png").is_ok());
        for bad in [
            "http://example.com/a",
            "https://127.0.0.1/a",
            "https://[::1]/a",
            "file:///etc/passwd",
            "https://u:p@example.com/",
        ] {
            assert!(check(bad).is_err(), "{bad}");
        }
    }
}
