//! Link `href` validation (Phase 1 spec §4.4).

pub const MAX_LEN: usize = 2048;

/// True for an absolute `http`, `https` or `mailto` URL the app can store as a link.
pub fn is_valid(href: &str) -> bool {
    if href.is_empty() || href.len() > MAX_LEN || href.chars().any(char::is_control) {
        return false;
    }
    // Url::parse forgives leading spaces; the stored string must start with the scheme.
    let Some((scheme, rest)) = href.split_once(':') else {
        return false;
    };
    let scheme = scheme.to_ascii_lowercase();
    if !matches!(scheme.as_str(), "http" | "https" | "mailto") {
        return false;
    }
    let Ok(url) = url::Url::parse(href) else {
        return false;
    };
    if url.scheme() != scheme {
        return false;
    }
    match scheme.as_str() {
        "mailto" => !rest.trim().is_empty(),
        // WHATWG would read `http:///path` as host `path`.
        _ => {
            url.host_str().is_some_and(|h| !h.is_empty())
                && rest.starts_with("//")
                && !rest[2..].starts_with(['/', '\\'])
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde::Deserialize;

    #[derive(Deserialize)]
    struct Fixture {
        href: String,
        valid: bool,
    }

    #[test]
    fn matches_the_shared_fixtures() {
        let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../tests/fixtures/urls.json");
        let fixtures: Vec<Fixture> =
            serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
        assert!(fixtures.len() > 20);
        for f in fixtures {
            assert_eq!(is_valid(&f.href), f.valid, "{:?}", f.href);
        }
    }

    #[test]
    fn rejects_long_urls() {
        let ok = format!("https://x.com/{}", "a".repeat(MAX_LEN - 14));
        assert_eq!(ok.len(), MAX_LEN);
        assert!(is_valid(&ok));
        assert!(!is_valid(&format!("{ok}a")));
    }
}
