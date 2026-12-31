use std::{env, path::PathBuf, process::Command};

fn run(command: &mut Command) {
    let status = command.status().expect("failed to run macOS build tool");
    assert!(status.success(), "{command:?} failed: {status}");
}

fn main() {
    println!("cargo::rerun-if-changed=native/capture.m");
    println!("cargo::rerun-if-changed=native/input.m");
    println!("cargo::rerun-if-changed=native/skydive.m");
    println!("cargo::rerun-if-changed=native/panel.m");
    println!("cargo::rerun-if-changed=native/panel_audio.h");
    println!("cargo::rerun-if-changed=native/panel_glass.h");
    println!("cargo::rerun-if-changed=native/Info.plist");
    if env::var("CARGO_CFG_TARGET_OS").unwrap() != "macos" {
        return;
    }

    println!("cargo::rerun-if-env-changed=MACOSX_DEPLOYMENT_TARGET");
    let (arch, minimum) = match env::var("CARGO_CFG_TARGET_ARCH").unwrap().as_str() {
        "aarch64" => ("arm64", "11.0"),
        "x86_64" => ("x86_64", "10.12"),
        arch => panic!("unsupported macOS architecture: {arch}"),
    };
    let minimum = env::var("MACOSX_DEPLOYMENT_TARGET").unwrap_or_else(|_| minimum.into());
    let out = PathBuf::from(env::var_os("OUT_DIR").unwrap());
    let mut archive = Command::new("/usr/bin/libtool");
    archive.args(["-static", "-o"]).arg(out.join("libkil.a"));
    for name in ["capture", "input", "skydive", "panel"] {
        let object = out.join(format!("{name}.o"));
        run(Command::new("/usr/bin/clang")
            .args([
                "-arch",
                arch,
                "-fobjc-arc",
                "-fblocks",
                "-fobjc-arc-exceptions",
                "-O2",
            ])
            .arg(format!("-mmacosx-version-min={minimum}"))
            .arg("-c")
            .arg(format!("native/{name}.m"))
            .arg("-o")
            .arg(&object));
        archive.arg(object);
    }
    run(&mut archive);

    println!("cargo::rustc-link-search=native={}", out.display());
    println!("cargo::rustc-link-lib=static=kil");
    let runtime = Command::new("/usr/bin/clang")
        .arg("--print-runtime-dir")
        .output()
        .expect("failed to locate Clang runtime");
    assert!(runtime.status.success(), "{}", runtime.status);
    let runtime = String::from_utf8(runtime.stdout).unwrap();
    println!("cargo::rustc-link-search=native={}", runtime.trim());
    println!("cargo::rustc-link-lib=static=clang_rt.osx");
    println!("cargo::rustc-link-lib=objc");
    for framework in [
        "CoreFoundation",
        "Foundation",
        "AppKit",
        "ApplicationServices",
        "CoreGraphics",
        "ImageIO",
        "AVFoundation",
        "Speech",
    ] {
        println!("cargo::rustc-link-lib=framework={framework}");
    }
    println!("cargo::rustc-link-arg=-Wl,-weak_framework,ScreenCaptureKit");
    let plist = env::current_dir().unwrap().join("native/Info.plist");
    println!(
        "cargo::rustc-link-arg-bins=-Wl,-sectcreate,__TEXT,__info_plist,{}",
        plist.display()
    );
}
