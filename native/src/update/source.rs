use crate::locale::tr;
use serde::{Deserialize, Serialize};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};
use url::Url;

const GH_PROXY: &str = "https://gh-proxy.com";
const GHFAST: &str = "https://ghfast.top";

#[derive(Clone, Copy, Default, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum Source {
    #[default]
    Auto,
    GitHub,
    GhProxy,
    GhFast,
    Custom,
}

pub fn mirror_prefix(value: &str) -> Option<String> {
    let url = Url::parse(value.trim()).ok()?;
    if url.scheme() != "https"
        || !url.has_host()
        || !url.username().is_empty()
        || url.password().is_some()
        || url.query().is_some()
        || url.fragment().is_some()
    {
        return None;
    }
    Some(url.as_str().trim_end_matches('/').to_owned())
}

impl Source {
    fn urls(self, official: &str, custom: &str) -> Result<Vec<String>, String> {
        let mirror = |prefix: &str| format!("{prefix}/{official}");
        Ok(match self {
            Self::Auto => {
                let mut urls = vec![official.to_owned(), mirror(GH_PROXY), mirror(GHFAST)];
                if let Some(prefix) = mirror_prefix(custom) {
                    let url = mirror(&prefix);
                    if !urls.contains(&url) {
                        urls.push(url);
                    }
                }
                urls
            }
            Self::GitHub => vec![official.to_owned()],
            Self::GhProxy => vec![mirror(GH_PROXY)],
            Self::GhFast => vec![mirror(GHFAST)],
            Self::Custom => vec![mirror(
                &mirror_prefix(custom).ok_or(tr("请先保存有效的 HTTPS 镜像地址。"))?,
            )],
        })
    }

    pub(super) fn ranked_urls(self, official: &str, custom: &str) -> Result<Vec<String>, String> {
        let mut urls = self.urls(official, custom)?;
        if self == Self::Auto {
            urls = std::thread::scope(|scope| {
                let mut order: Vec<_> = urls
                    .into_iter()
                    .map(|url| scope.spawn(move || (latency(&url), url)))
                    .collect::<Vec<_>>()
                    .into_iter()
                    .filter_map(|probe| probe.join().ok())
                    .collect();
                order.sort_by_key(|(latency, _)| latency.unwrap_or(Duration::MAX));
                order.into_iter().map(|(_, url)| url).collect()
            })
        }
        Ok(urls)
    }
}

pub(super) fn asset_request() -> Command {
    let mut command = super::curl();
    command.args(["--location", "--max-redirs", "5"]);
    command
}

fn latency(url: &str) -> Option<Duration> {
    let started = Instant::now();
    let result = asset_request()
        .args([
            "--max-time",
            "5",
            "--range",
            "0-0",
            "--max-filesize",
            "1",
            "--limit-rate",
            "1024",
            "--output",
            if cfg!(windows) { "NUL" } else { "/dev/null" },
            "--write-out",
            "%{http_code} %{size_download}",
            "--",
            url,
        ])
        .stderr(Stdio::null())
        .output()
        .ok()?;
    (result.status.success() && result.stdout == b"206 1").then(|| started.elapsed())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_accepts_https_mirror_prefixes_without_credentials() {
        assert_eq!(
            mirror_prefix(" https://mirror.example/proxy/ ").as_deref(),
            Some("https://mirror.example/proxy")
        );
        for invalid in [
            "http://mirror.example",
            "https://user@mirror.example",
            "mirror.example",
            "https://mirror.example/?token=secret",
            "https://mirror.example/#fragment",
        ] {
            assert!(mirror_prefix(invalid).is_none(), "{invalid}");
        }
    }

    #[test]
    fn manual_selection_only_uses_its_source_and_auto_includes_fallbacks() {
        let asset = "https://github.com/Autsunset/Quireloft/releases/download/v1.0.0/app";
        assert_eq!(Source::GitHub.urls(asset, GHFAST).unwrap(), [asset]);
        assert_eq!(
            Source::Custom
                .urls(asset, "https://mirror.example")
                .unwrap(),
            [format!("https://mirror.example/{asset}")]
        );
        assert!(Source::Custom.urls(asset, "").is_err());
        assert_eq!(Source::Auto.urls(asset, GHFAST).unwrap().len(), 3);
        assert_eq!(
            Source::Auto.urls(asset, "https://mirror.example").unwrap(),
            [
                asset.to_owned(),
                format!("{GH_PROXY}/{asset}"),
                format!("{GHFAST}/{asset}"),
                format!("https://mirror.example/{asset}"),
            ]
        );
    }
}
