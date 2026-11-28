//! Keeps the webview on the app (Phase 2 spec §2.4). Every top-level navigation
//! away from the app's own pages is blocked and logged; links open in the
//! system browser through `link_open` instead.

use tauri::plugin::{Builder, TauriPlugin};
use tauri::{Manager, Runtime, Url};

/// Whether `url` is one of the app's own pages. `dev_url` is the Vite server, in development only.
pub fn is_app_url(url: &Url, dev_url: Option<&Url>) -> bool {
    match (url.scheme(), url.host_str()) {
        ("tauri", Some("localhost")) => true,
        ("http" | "https", Some("tauri.localhost")) => true,
        _ => dev_url.is_some_and(|d| d.origin() == url.origin()),
    }
}

pub fn plugin<R: Runtime>() -> TauriPlugin<R> {
    Builder::new("nav-guard")
        .on_navigation(|webview, url| {
            let config = webview.app_handle().config();
            let dev = if tauri::is_dev() {
                config.build.dev_url.as_ref()
            } else {
                None
            };
            let allowed = is_app_url(url, dev);
            if !allowed {
                // Only the scheme and host: a path or query could hold private text.
                tracing::warn!(
                    scheme = url.scheme(),
                    host = url.host_str().unwrap_or(""),
                    "blocked a navigation away from the app"
                );
            }
            allowed
        })
        .build()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn url(s: &str) -> Url {
        Url::parse(s).unwrap()
    }

    #[test]
    fn allows_only_the_apps_own_pages() {
        let dev = url("http://localhost:1420");
        for ok in [
            "tauri://localhost/",
            "tauri://localhost/index.html#x",
            "http://tauri.localhost/",
        ] {
            assert!(is_app_url(&url(ok), None), "{ok}");
        }
        assert!(is_app_url(&url("http://localhost:1420/x"), Some(&dev)));
        for blocked in [
            "https://example.com/",
            "http://localhost:1420/",
            "http://localhost:1421/",
            "file:///etc/passwd",
            "tauri://evil.com/",
            "about:blank",
        ] {
            assert!(!is_app_url(&url(blocked), None), "{blocked}");
        }
        assert!(!is_app_url(&url("https://example.com/"), Some(&dev)));
    }
}
