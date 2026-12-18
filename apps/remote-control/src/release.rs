pub const APP_VERSION: &str = env!("RC_APP_VERSION");

#[cfg(any(test, win_mac_desktop))]
pub const GITHUB_URL: &str = "https://github.com/HMSAngelo/remote-control";

#[cfg(windows)]
pub const MANIFEST: &str = "latest.json";
#[cfg(target_os = "macos")]
pub const MANIFEST: &str = "latest-macos.json";
#[cfg(target_os = "linux")]
pub const MANIFEST: &str = "latest-linux.json";

#[cfg(any(test, win_mac_desktop))]
pub fn manifest_urls() -> Vec<String> {
    manifest_urls_for(MANIFEST)
}

#[cfg(any(test, win_mac_desktop))]
pub fn manifest_urls_for(manifest: &str) -> Vec<String> {
    vec![format!("{GITHUB_URL}/releases/latest/download/{manifest}")]
}

#[cfg(all(test, target_os = "linux"))]
#[test]
fn linux_never_requests_desktop_manifests() {
    let urls = manifest_urls();
    assert!(!urls.is_empty());
    assert!(urls.iter().all(|url| url.ends_with("/latest-linux.json")));
}
