//! Safe image import for the AI Side Panel.
//!
//! Security & offline guarantees:
//! - Remote AI-referenced images are NEVER hot-linked into notes. They are
//!   fetched in Rust with strict SSRF checks across every redirect hop,
//!   validated against raster image magic bytes and size caps, and saved into
//!   the workspace file library (`files/` + SQLite) so they work offline via
//!   `tdfile://`.

use crate::ai::providers::AiChatState;
use crate::db::{Db, Error, Result};
use crate::library::FileMeta;
use base64::engine::general_purpose::STANDARD as B64;
use base64::Engine;
use futures_util::StreamExt;
use std::net::{IpAddr, Ipv4Addr};
use std::time::Duration;
use url::Url;

pub const MAX_IMPORT_IMAGE_BYTES: usize = 25 * 1024 * 1024;
const MAX_REDIRECT_HOPS: usize = 5;

fn is_forbidden_v4(v4: Ipv4Addr) -> bool {
    let o = v4.octets();
    let is_cgnat = o[0] == 100 && (o[1] & 0b1100_0000) == 64; // 100.64.0.0/10
    let is_benchmark = o[0] == 198 && (o[1] == 18 || o[1] == 19); // 198.18.0.0/15
    v4.is_loopback()
        || v4.is_private()
        || v4.is_link_local()
        || v4.is_broadcast()
        || v4.is_documentation()
        || v4.is_unspecified()
        || v4.is_multicast()
        || o[0] == 0
        || is_cgnat
        || is_benchmark
}

pub fn is_forbidden_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => is_forbidden_v4(v4),
        IpAddr::V6(v6) => {
            if let Some(mapped) = v6.to_ipv4_mapped() {
                return is_forbidden_v4(mapped);
            }
            let segs = v6.segments();
            let is_unique_local = (segs[0] & 0xfe00) == 0xfc00;
            let is_link_local = (segs[0] & 0xffc0) == 0xfe80;
            v6.is_loopback()
                || v6.is_unspecified()
                || v6.is_multicast()
                || is_unique_local
                || is_link_local
        }
    }
}

async fn validate_public_url(raw: &str) -> Result<Url> {
    let url = Url::parse(raw.trim()).map_err(|_| Error("Invalid image URL".into()))?;
    if !matches!(url.scheme(), "http" | "https") {
        return Err(Error("Only http:// or https:// image URLs can be downloaded".into()));
    }
    let host = url
        .host_str()
        .ok_or_else(|| Error("Image URL has no host".into()))?;
    let port = url.port_or_known_default().unwrap_or(443);

    // Reject literal forbidden IPs immediately before DNS resolution.
    let clean_host = host.trim_start_matches('[').trim_end_matches(']');
    if let Ok(ip) = clean_host.parse::<IpAddr>() {
        if is_forbidden_ip(ip) {
            return Err(Error("Refused to fetch image from a private or local network address".into()));
        }
        return Ok(url);
    }

    let addrs = tokio::net::lookup_host((clean_host, port))
        .await
        .map_err(|e| Error(format!("Could not resolve image host '{clean_host}': {e}")))?;
    let mut saw_any = false;
    for addr in addrs {
        saw_any = true;
        if is_forbidden_ip(addr.ip()) {
            return Err(Error(format!(
                "Refused to fetch image from '{clean_host}': resolves to a private or local network address"
            )));
        }
    }
    if !saw_any {
        return Err(Error(format!("No IP addresses resolved for '{clean_host}'")));
    }
    Ok(url)
}

pub fn sniff_raster_image(bytes: &[u8]) -> Option<(&'static str, &'static str)> {
    if bytes.len() >= 8 && bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        return Some(("image/png", "png"));
    }
    if bytes.len() >= 3 && bytes[0] == 0xff && bytes[1] == 0xd8 && bytes[2] == 0xff {
        return Some(("image/jpeg", "jpg"));
    }
    if bytes.len() >= 6 && (bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a")) {
        return Some(("image/gif", "gif"));
    }
    if bytes.len() >= 12 && bytes.starts_with(b"RIFF") && &bytes[8..12] == b"WEBP" {
        return Some(("image/webp", "webp"));
    }
    None
}

fn build_filename(name_hint: Option<&str>, url_path: Option<&str>, ext: &str) -> String {
    let raw_stem = name_hint
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .or_else(|| {
            url_path
                .and_then(|p| p.rsplit('/').find(|seg| !seg.is_empty()))
                .filter(|seg| !seg.starts_with('.'))
        })
        .unwrap_or("ai-image");
    let safe_stem: String = raw_stem
        .rsplit_once('.')
        .map(|(stem, _)| stem)
        .unwrap_or(raw_stem)
        .chars()
        .map(|c| {
            if matches!(c, '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|') || c.is_control() {
                ' '
            } else {
                c
            }
        })
        .collect::<String>()
        .trim()
        .chars()
        .take(64)
        .collect();
    let stem = if safe_stem.is_empty() || safe_stem.chars().all(|c| c == '.') {
        "ai-image"
    } else {
        safe_stem.as_str()
    };
    format!("{stem}.{ext}")
}

pub async fn fetch_image_bytes_in_memory(
    state: &AiChatState,
    url: &str,
) -> Result<(Vec<u8>, &'static str, &'static str, Option<String>)> {
    let mut current = validate_public_url(url).await?;
    let client = state.no_redirect_client();
    let mut resp = None;

    for _hop in 0..=MAX_REDIRECT_HOPS {
        let r = client
            .get(current.clone())
            .timeout(Duration::from_secs(30))
            .send()
            .await
            .map_err(|e| Error(format!("Failed to download image: {e}")))?;
        if r.status().is_redirection() {
            let loc = r
                .headers()
                .get(reqwest::header::LOCATION)
                .and_then(|v| v.to_str().ok())
                .ok_or_else(|| Error("Image redirect missing Location header".into()))?;
            let next_url = current
                .join(loc)
                .map_err(|_| Error("Invalid redirect image URL".into()))?;
            current = validate_public_url(next_url.as_str()).await?;
            continue;
        }
        resp = Some(r);
        break;
    }

    let r = resp.ok_or_else(|| Error("Too many redirects while downloading image".into()))?;
    if !r.status().is_success() {
        return Err(Error(format!("Image download failed with HTTP {}", r.status())));
    }
    if let Some(len) = r.content_length() {
        if len > MAX_IMPORT_IMAGE_BYTES as u64 {
            return Err(Error("Remote image exceeds the 25 MB size limit".into()));
        }
    }

    let mut bytes = Vec::new();
    let mut stream = r.bytes_stream();
    while let Some(chunk) = stream.next().await {
        let chunk = chunk.map_err(|e| Error(format!("Image download interrupted: {e}")))?;
        if bytes.len() + chunk.len() > MAX_IMPORT_IMAGE_BYTES {
            return Err(Error("Remote image exceeds the 25 MB size limit".into()));
        }
        bytes.extend_from_slice(&chunk);
    }

    let (mime, ext) = sniff_raster_image(&bytes).ok_or_else(|| {
        Error("Downloaded file is not a valid raster image (PNG, JPEG, WebP, or GIF)".into())
    })?;
    Ok((bytes, mime, ext, Some(current.path().to_string())))
}

pub async fn fetch_and_import(
    db: &Db,
    state: &AiChatState,
    url: &str,
    alt: Option<&str>,
    message_image_id: Option<&str>,
) -> Result<FileMeta> {
    let (bytes, mime, ext, url_path) = fetch_image_bytes_in_memory(state, url).await?;
    let name = build_filename(alt, url_path.as_deref(), ext);
    let meta = db.import_file(&bytes, &name, mime)?;
    if let Some(id) = message_image_id {
        let _ = db.ai_link_message_image_file(id, &meta.id);
    }
    Ok(meta)
}

pub fn save_bytes_to_library(
    db: &Db,
    data_or_data_url: &str,
    _mime_hint: &str,
    alt: Option<&str>,
    message_image_id: Option<&str>,
) -> Result<FileMeta> {
    let b64_part = data_or_data_url
        .trim()
        .split_once(',')
        .map(|(head, tail)| {
            if head.starts_with("data:") {
                tail
            } else {
                data_or_data_url
            }
        })
        .unwrap_or(data_or_data_url);
    let clean: String = b64_part.chars().filter(|c| !c.is_whitespace()).collect();
    let bytes = B64
        .decode(&clean)
        .map_err(|_| Error("Invalid base64 image data".into()))?;
    if bytes.is_empty() || bytes.len() > MAX_IMPORT_IMAGE_BYTES {
        return Err(Error("Image must be non-empty and under 25 MB".into()));
    }
    let (mime, ext) = sniff_raster_image(&bytes).ok_or_else(|| {
        Error("Clipboard or generated image is not a valid raster image (PNG, JPEG, WebP, or GIF)".into())
    })?;
    let name = build_filename(alt, None, ext);
    let meta = db.import_file(&bytes, &name, mime)?;
    if let Some(id) = message_image_id {
        let _ = db.ai_link_message_image_file(id, &meta.id);
    }
    Ok(meta)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ai::history::NewAiImage;
    use std::net::Ipv6Addr;

    #[test]
    fn rejects_loopback_private_and_link_local_ips() {
        for raw in [
            "127.0.0.1",
            "10.0.0.5",
            "172.16.4.2",
            "192.168.1.42",
            "169.254.169.254",
            "100.64.0.1",
            "0.0.0.0",
            "::1",
            "fc00::1",
            "fe80::1",
        ] {
            let ip: IpAddr = raw.parse().unwrap();
            assert!(is_forbidden_ip(ip), "expected forbidden: {raw}");
        }
        let mapped = IpAddr::V6(Ipv4Addr::new(127, 0, 0, 1).to_ipv6_mapped());
        assert!(is_forbidden_ip(mapped));
        let mapped_meta = IpAddr::V6(Ipv4Addr::new(169, 254, 169, 254).to_ipv6_mapped());
        assert!(is_forbidden_ip(mapped_meta));

        for raw in ["8.8.8.8", "1.1.1.1", "2606:4700:4700::1111"] {
            let ip: IpAddr = raw.parse().unwrap();
            assert!(!is_forbidden_ip(ip), "expected allowed: {raw}");
        }
        assert!(!is_forbidden_ip(IpAddr::V6(Ipv6Addr::new(0x2001, 0x4860, 0, 0, 0, 0, 0, 1))));
    }

    #[test]
    fn sniffs_raster_mimes_and_rejects_svg_or_html() {
        assert_eq!(sniff_raster_image(b"\x89PNG\r\n\x1a\n1234"), Some(("image/png", "png")));
        assert_eq!(sniff_raster_image(b"\xff\xd8\xff\xe0abc"), Some(("image/jpeg", "jpg")));
        assert_eq!(sniff_raster_image(b"GIF89a123"), Some(("image/gif", "gif")));
        assert_eq!(sniff_raster_image(b"RIFF\x00\x00\x00\x00WEBP"), Some(("image/webp", "webp")));
        assert_eq!(sniff_raster_image(b"<svg></svg>"), None);
        assert_eq!(sniff_raster_image(b"<html>not found</html>"), None);
    }

    #[test]
    fn saves_base64_image_bytes_into_library_and_links_message_image() {
        let dir = std::env::temp_dir().join(format!("td-ai-img-{}", uuid::Uuid::new_v4().simple()));
        let db = Db::open(&dir).unwrap();
        let page = db.create_page(None, None, "Signals", "").unwrap();
        let chat_id = db.ai_ensure_chat(&page.id).unwrap();
        let png = b"\x89PNG\r\n\x1a\n\x00\x00\x00\rIHDR";
        let data_url = format!("data:image/png;base64,{}", B64.encode(png));
        let msg = db
            .ai_insert_message(
                &chat_id,
                "assistant",
                "openai",
                "gpt-image-1",
                "",
                None,
                &[NewAiImage {
                    mime: "image/png".into(),
                    alt: "Bode plot".into(),
                    file_id: None,
                    data_url: data_url.clone(),
                    source: "generated".into(),
                }],
            )
            .unwrap();

        let meta = save_bytes_to_library(
            &db,
            &data_url,
            "image/png",
            Some("Bode plot"),
            Some(&msg.images[0].id),
        )
        .unwrap();
        assert_eq!(meta.mime, "image/png");
        assert!(meta.stored.ends_with(".png"));
        assert_eq!(std::fs::read(db.files_dir.join(&meta.stored)).unwrap(), png);

        let reloaded = db.ai_history_load(&page.id).unwrap().unwrap();
        assert_eq!(
            reloaded.messages[0].images[0].file_id.as_deref(),
            Some(meta.id.as_str())
        );
        assert_eq!(
            reloaded.messages[0].images[0].stored.as_deref(),
            Some(meta.stored.as_str())
        );
    }
}

