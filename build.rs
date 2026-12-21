fn main() {
    println!(
        "cargo:rustc-env=CODEX_PROXY_TARGET={}",
        std::env::var("TARGET").unwrap()
    );
    println!("cargo:rerun-if-env-changed=CODEX_PROXY_RELEASE_REPOSITORY");
    println!("cargo:rerun-if-changed=assets/app.ico");
    #[cfg(windows)]
    {
        let mut resource = winresource::WindowsResource::new();
        resource.set_icon("assets/app.ico");
        resource.set("ProductName", "Codex Proxy");
        resource.set("FileDescription", "Codex CLI Proxy to Claude");
        resource
            .compile()
            .expect("Embed application icon and version information");
    }
}
