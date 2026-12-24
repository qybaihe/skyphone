use std::fs;
use std::path::Path;

fn main() {
    // This desktop library exposes no C ABI. MinGW auto-exports every Rust
    // symbol for the auxiliary DLL and overflows the PE export ordinal limit.
    if std::env::var("TARGET").is_ok_and(|t| t.ends_with("-windows-gnu")) {
        println!("cargo:rustc-link-arg-cdylib=-Wl,--exclude-all-symbols");
    }
    ensure_frontend_dist();
    tauri_build::build()
}

/// `tauri::generate_context!()` embeds `frontendDist` (`../ui/dist`) at compile time.
/// Release builds and `SKYPHONE_REQUIRE_UI_BUILD=1` require the real Vite bundle
/// (`cd app && npm ci && npm run build`). Debug `cargo test` / `cargo clippy` runs
/// without Node by materializing a minimal placeholder when `dist` is absent.
fn ensure_frontend_dist() {
    let dist = Path::new("../ui/dist");
    let index = dist.join("index.html");
    let assets = dist.join("assets");
    let require_build = std::env::var("PROFILE").as_deref() == Ok("release")
        || std::env::var("SKYPHONE_REQUIRE_UI_BUILD").as_deref() == Ok("1");

    println!("cargo:rerun-if-env-changed=SKYPHONE_REQUIRE_UI_BUILD");
    println!("cargo:rerun-if-changed=../ui/dist/index.html");
    println!("cargo:rerun-if-changed=../ui/dist/assets");
    println!("cargo:rerun-if-changed=../ui/src");

    if index.exists() && assets.is_dir() {
        return;
    }
    if require_build {
        panic!(
            "Desktop UI bundle missing at app/ui/dist. Run `cd app && npm ci && npm run build` \
             before building the Tauri app."
        );
    }
    if !index.exists() {
        let _ = fs::create_dir_all(dist);
        let _ = fs::write(
            &index,
            "<!doctype html><html><head><meta charset=\"utf-8\"><title>skyphone</title></head>\
             <body style=\"font-family:system-ui;padding:32px;background:#FFFFFF;color:#09090B\">\
             <h1>skyphone</h1><p>Frontend bundle not built yet. Run <code>cd app &amp;&amp; npm ci &amp;&amp; npm run build</code> \
             or <code>cd app &amp;&amp; npm run dev</code>.</p></body></html>",
        );
    }
}
