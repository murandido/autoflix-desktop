use anyhow::{Context, Result, bail};
use serde::Deserialize;
use std::path::Path;
use std::process::Command;

pub fn app_user_agent() -> &'static str {
    concat!("CrustyFin/", env!("CARGO_PKG_VERSION"))
}

pub fn configure_hidden_command(cmd: &mut Command) {
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    #[cfg(not(target_os = "windows"))]
    let _ = cmd;
}

pub fn parse_semver(raw: &str) -> Option<(u64, u64, u64)> {
    for token in raw.split_whitespace() {
        let trimmed = token.trim().trim_start_matches(['v', 'V']);
        let core = trimmed.split(['-', '+', ',', ';']).next().unwrap_or("");
        let mut parts = core.split('.');
        let Some(Ok(major)) = parts.next().map(str::parse::<u64>) else {
            continue;
        };
        let Some(Ok(minor)) = parts.next().map(str::parse::<u64>) else {
            continue;
        };
        let patch = parts
            .next()
            .and_then(|p| p.parse::<u64>().ok())
            .unwrap_or(0);
        return Some((major, minor, patch));
    }
    None
}

pub fn is_newer_semver(candidate: &str, current: &str) -> bool {
    // Unparseable tags (e.g. "nightly") are never treated as newer: offering them would prompt
    // users into arbitrary side-grades or downgrades.
    match (parse_semver(candidate), parse_semver(current)) {
        (Some(a), Some(b)) => a > b,
        _ => false,
    }
}

/// Hosts that serve GitHub release assets (the `browser_download_url` on github.com redirects to
/// one of the CDN hosts). Update payloads may only be fetched from these, over https.
const TRUSTED_RELEASE_HOSTS: &[&str] = &[
    "github.com",
    "objects.githubusercontent.com",
    "release-assets.githubusercontent.com",
    "github-releases.githubusercontent.com",
];
pub(crate) fn is_trusted_release_url(url: &url::Url) -> bool {
    url.scheme() == "https"
        && url.username().is_empty()
        && url.password().is_none()
        && url.port().is_none_or(|p| p == 443)
        && url
            .host_str()
            .is_some_and(|h| TRUSTED_RELEASE_HOSTS.iter().any(|t| h.eq_ignore_ascii_case(t)))
}

pub(crate) fn validate_release_asset_url(raw: &str) -> Result<String> {
    let safe = validate_external_http_url(raw)?;
    let parsed = url::Url::parse(&safe).context("Invalid release asset URL")?;
    if !is_trusted_release_url(&parsed) {
        bail!("Refusing to download from untrusted location {}", parsed.host_str().unwrap_or("?"));
    }
    Ok(safe)
}

/// HTTP client for GitHub release downloads (app updates, mpv, libmpv): every redirect hop must also be a trusted https release host.
pub(crate) fn release_download_client(timeout: std::time::Duration) -> reqwest::Client {
    let policy = reqwest::redirect::Policy::custom(|attempt| {
        if attempt.previous().len() >= 10 {
            attempt.error("too many redirects while downloading release asset")
        } else if is_trusted_release_url(attempt.url()) {
            attempt.follow()
        } else {
            attempt.error("release download redirected to an untrusted host")
        }
    });
    crate::http::build_reqwest_client_with_policy(Some(timeout), policy)
}

/// Read a response body without ever buffering more than `cap` bytes.
pub(crate) async fn read_body_capped(mut resp: reqwest::Response, cap: u64, what: &str) -> Result<Vec<u8>> {
    if resp.content_length().is_some_and(|len| len > cap) {
        bail!("{} is larger than the {} MB safety limit", what, cap / (1024 * 1024));
    }
    let mut out = Vec::with_capacity(resp.content_length().unwrap_or(0).min(cap) as usize);
    while let Some(chunk) = resp.chunk().await.with_context(|| format!("Failed reading {}", what))? {
        if out.len() as u64 + chunk.len() as u64 > cap {
            bail!("{} exceeded the {} MB safety limit", what, cap / (1024 * 1024));
        }
        out.extend_from_slice(&chunk);
    }
    Ok(out)
}

pub fn validate_external_http_url(raw: &str) -> Result<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty()
        || trimmed.chars().any(|c| c.is_control() || c.is_whitespace())
    {
        anyhow::bail!("Refusing to open malformed external URL");
    }
    let parsed = url::Url::parse(trimmed).context("Invalid external URL")?;
    match parsed.scheme() {
        "http" | "https" => {}
        other => anyhow::bail!("Unsupported external URL scheme '{}'", other),
    }
    if parsed.host_str().is_none() || !parsed.username().is_empty() || parsed.password().is_some() {
        anyhow::bail!("Refusing external URL without valid public host or with embedded credentials");
    }
    Ok(parsed.to_string())
}

pub fn open_directory(path: &Path) -> Result<()> {
    let _ = std::fs::create_dir_all(path);
    #[cfg(target_os = "windows")]
    {
        let mut cmd = Command::new("explorer");
        cmd.arg(path);
        cmd.spawn().context("Failed to open Explorer")?;
        Ok(())
    }
    #[cfg(target_os = "macos")]
    {
        Command::new("open")
            .arg(path)
            .spawn()
            .context("Failed to open Finder")?;
        Ok(())
    }
    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    {
        Command::new("xdg-open")
            .arg(path)
            .spawn()
            .context("Failed to open file manager")?;
        Ok(())
    }
}

#[derive(Debug, Clone, Deserialize)]
pub(crate) struct GhReleaseAsset {
    pub name: String,
    pub browser_download_url: String,
    pub size: Option<u64>,
}

#[derive(Debug, Clone, Deserialize)]
pub(crate) struct GhReleaseResponse {
    pub tag_name: String,
    #[serde(default)]
    pub assets: Vec<GhReleaseAsset>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn semver_parsing_and_comparison_work() {
        assert_eq!(parse_semver("v0.2.0"), Some((0, 2, 0)));
        assert_eq!(parse_semver("mpv v0.42.0 Copyright"), Some((0, 42, 0)));
        assert!(is_newer_semver("v0.2.1", "0.2.0"));
        assert!(is_newer_semver("v0.43.0", "mpv v0.42.0"));
        assert!(!is_newer_semver("v0.2.0", "0.2.0"));
        assert!(!is_newer_semver("v0.1.9", "0.2.0"));
        // Non-semver tags must never be offered as an "update".
        assert!(!is_newer_semver("nightly", "1.1.0"));
        assert!(!is_newer_semver("v1.1.0", "dev-build"));
    }

    #[test]
    fn release_downloads_are_pinned_to_https_github_hosts() {
        let ok = [
            "https://github.com/denindavis01/CrustyFin/releases/download/v1.2.0/CrustyFin.exe",
            "https://objects.githubusercontent.com/github-production-release-asset/1/2?x=1",
            "https://release-assets.githubusercontent.com/github-production-release-asset/1/2",
        ];
        for u in ok {
            assert!(validate_release_asset_url(u).is_ok(), "{u}");
        }
        let bad = [
            "http://github.com/denindavis01/CrustyFin/releases/download/v1.2.0/CrustyFin.exe",
            "https://example.com/CrustyFin.exe",
            "https://github.com.evil.example/CrustyFin.exe",
            "https://evilgithub.com/CrustyFin.exe",
            "https://github.com:8443/x.exe",
            "https://user@github.com/x.exe",
            "file:///C:/CrustyFin.exe",
        ];
        for u in bad {
            assert!(validate_release_asset_url(u).is_err(), "{u}");
        }
    }

    #[test]
    fn validate_external_http_url_rejects_dangerous_schemes_and_injections() {
        assert!(validate_external_http_url("https://github.com/denindavis01/CrustyFin/releases").is_ok());
        assert!(validate_external_http_url("http://192.168.1.20:8096").is_ok());
        assert!(validate_external_http_url("file:///C:/Windows/System32/cmd.exe").is_err());
        assert!(validate_external_http_url("javascript:alert(1)").is_err());
        assert!(validate_external_http_url("ms-msdt:/id PCWDiagnostic").is_err());
        assert!(validate_external_http_url("https://github.com/a & calc.exe").is_err());
        assert!(validate_external_http_url("https://user:pass@github.com/x").is_err());
        assert!(validate_external_http_url("").is_err());
    }
}
