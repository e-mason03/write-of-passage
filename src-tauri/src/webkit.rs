//! A workaround for WebKitGTK with NVIDIA's proprietary driver: its DMA-BUF
//! renderer leaves parts of the window unpainted when it regains focus.

pub const DMABUF_OFF: &str = "WEBKIT_DISABLE_DMABUF_RENDERER";

/// Whether to switch the DMA-BUF renderer off. A value the user already set,
/// even "0", is left alone.
pub fn should_disable_dmabuf(nvidia: bool, already_set: bool) -> bool {
    nvidia && !already_set
}

static APPLIED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Sets the workaround when NVIDIA's driver is loaded. Call first thing in
/// `main`, while the process has one thread.
pub fn apply() {
    let nvidia =
        cfg!(target_os = "linux") && std::path::Path::new("/proc/driver/nvidia/version").exists();
    if should_disable_dmabuf(nvidia, std::env::var_os(DMABUF_OFF).is_some()) {
        // SAFETY: no other thread exists yet to read the environment.
        unsafe { std::env::set_var(DMABUF_OFF, "1") };
        APPLIED.store(true, std::sync::atomic::Ordering::Relaxed);
    }
}

/// Whether `apply` switched the renderer off, for the log.
pub fn applied() -> bool {
    APPLIED.load(std::sync::atomic::Ordering::Relaxed)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_on_nvidia_and_never_over_the_users_own_setting() {
        assert!(should_disable_dmabuf(true, false));
        assert!(!should_disable_dmabuf(true, true));
        assert!(!should_disable_dmabuf(false, false));
        assert!(!should_disable_dmabuf(false, true));
    }
}
