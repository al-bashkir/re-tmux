// Cargo reads build script directives from stdout, so println! is right here.
#![allow(clippy::disallowed_macros)]

fn main() {
    println!("cargo::rerun-if-changed=src/cmd_parse.lalrpop");
    lalrpop::process_root().unwrap();

    // The features systemd and cgroups (on by default) work only on Linux: on another system the
    // build is the one of tmux 3.8 without systemd. The code tests `cfg(systemd)` and
    // `cfg(cgroups)`, which are set here from the target (not the host, for a cross build).
    println!("cargo::rustc-check-cfg=cfg(systemd)");
    println!("cargo::rustc-check-cfg=cfg(cgroups)");
    let linux = std::env::var("CARGO_CFG_TARGET_OS").is_ok_and(|os| os == "linux");
    if linux && std::env::var_os("CARGO_FEATURE_SYSTEMD").is_some() {
        println!("cargo::rustc-cfg=systemd");
        // The feature cgroups turns systemd on as well (Cargo.toml), as configure of tmux 3.8
        // refuses cgroups without systemd.
        if std::env::var_os("CARGO_FEATURE_CGROUPS").is_some() {
            println!("cargo::rustc-cfg=cgroups");
        }
    }

    if std::env::var_os("CARGO_FEATURE_UTEMPTER").is_some() {
        println!("cargo::rustc-link-lib=utempter");
    }

    #[cfg(target_os = "macos")]
    {
        use std::path::PathBuf;
        use std::process::Command;

        fn brew_link_prefix(target: &str) -> PathBuf {
            let output = Command::new("brew")
                .arg("--prefix")
                .arg(target)
                .output()
                .expect("homebrew is not installed");

            assert!(output.status.success(), "`brew --prefix {target}` failed");
            let path = String::from_utf8(output.stdout).unwrap();
            PathBuf::from(path.trim()).join("lib")
        }

        println!("cargo::rerun-if-env-changed=RETMUX_DISABLE_HOMEBREW_LIBS");
        if matches!(
            std::env::var("RETMUX_DISABLE_HOMEBREW_LIBS"),
            Err(std::env::VarError::NotPresent)
        ) {
            println!(
                "cargo::rustc-link-search={}",
                brew_link_prefix("libevent").display()
            );
        }
    }

    if is_static_linking() {
        // rustc looks for a static library only in the -L paths, not in the default paths of
        // the linker (/usr/lib/<multiarch> on Debian): give it the directory of pkg-config.
        #[cfg(not(target_os = "macos"))]
        if let Some(dir) = pkg_config_libdir("libevent_core") {
            println!("cargo::rustc-link-search=native={dir}");
        }
        println!("cargo::rustc-link-lib=static=event_core");
    } else {
        println!("cargo::rustc-link-lib=event_core");
    }
}

/// The library directory of the pkg-config package `package`; None without pkg-config or the
/// package.
#[cfg(not(target_os = "macos"))]
fn pkg_config_libdir(package: &str) -> Option<String> {
    println!("cargo::rerun-if-env-changed=PKG_CONFIG_PATH");
    let output = std::process::Command::new("pkg-config")
        .args(["--variable=libdir", package])
        .output()
        .ok()?;
    let dir = String::from_utf8(output.stdout).ok()?.trim().to_owned();
    (output.status.success() && !dir.is_empty()).then_some(dir)
}

/// determine how external c libraries should be linked
///
/// default to static linking on mac and dynamic linking on linux
/// this can be configured with the static or dynamic feature flags
///
/// because feature flags are additive, both can be set at the same time
/// if this is the case, follow the platform default rules
fn is_static_linking() -> bool {
    let mut static_linking;
    if cfg!(target_os = "macos") {
        static_linking = true;
        if cfg!(feature = "dynamic") {
            static_linking = false;
        }
        if cfg!(feature = "static") {
            static_linking = true;
        }
    } else {
        static_linking = false;
        if cfg!(feature = "static") {
            static_linking = true;
        }
        if cfg!(feature = "dynamic") {
            static_linking = false;
        }
    }
    static_linking
}
