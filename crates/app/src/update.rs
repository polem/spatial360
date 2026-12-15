use std::time::Duration;

use serde::Deserialize;

const LATEST: &str = "https://api.github.com/repos/polem/spatial360/releases/latest";
pub const CHECK_EVERY: Duration = Duration::from_secs(24 * 60 * 60);
/// Set at build time by packages that are updated another way, such as the .deb.
pub const EXPLANATION: Option<&str> = option_env!("SPATIAL360_UPDATE_EXPLANATION");
pub const CURRENT: &str = env!("CARGO_PKG_VERSION");

#[derive(Clone, PartialEq, Debug)]
pub struct Release {
    pub version: String,
    pub url: String,
}

/// The latest published release, if it is newer than this build.
pub fn newer_release() -> Result<Option<Release>, String> {
    #[derive(Deserialize)]
    struct Latest {
        tag_name: String,
        html_url: String,
    }
    let latest: Latest = ureq::get(LATEST)
        .header("User-Agent", "Spatial360")
        .call()
        .and_then(|mut response| response.body_mut().read_json())
        .map_err(|e| e.to_string())?;
    let version = latest.tag_name.trim_start_matches('v');
    Ok(is_newer(version, CURRENT).then(|| Release { version: version.into(), url: latest.html_url }))
}

fn is_newer(candidate: &str, current: &str) -> bool {
    let parse = |v: &str| v.split('.').map(str::parse::<u64>).collect::<Result<Vec<_>, _>>().ok();
    matches!((parse(candidate), parse(current)), (Some(c), Some(v)) if c > v)
}

#[cfg(test)]
mod tests {
    use super::is_newer;

    #[test]
    fn only_a_higher_version_number_is_newer() {
        assert!(is_newer("0.10.0", "0.9.3"));
        assert!(!is_newer("0.4.1", "0.4.1"));
        assert!(!is_newer("0.4.0", "0.4.1"));
        assert!(!is_newer("nightly", "0.4.1"));
    }
}
