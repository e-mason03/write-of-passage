fn main() {
    wop_lib::webkit::apply();
    // Before Tauri and the single-instance plugin, so a headless backup never
    // hands itself to a running app (Phase 3 spec §6).
    let args: Vec<String> = std::env::args().collect();
    if let Some(code) = wop_lib::headless::handle(&args) {
        std::process::exit(code);
    }
    wop_lib::run()
}
