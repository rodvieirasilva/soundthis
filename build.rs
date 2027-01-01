use std::path::Path;
use std::process::Command;

fn main() {
    if Path::new(".git/HEAD").exists() {
        println!("cargo:rerun-if-changed=.git/HEAD");
    }
    // Also watch the ref HEAD points at so a new commit invalidates the cached git SHA.
    if let Ok(head) = std::fs::read_to_string(".git/HEAD") {
        if let Some(ref_path) = head.trim().strip_prefix("ref: ") {
            let path = Path::new(".git").join(ref_path);
            if path.exists() {
                println!("cargo:rerun-if-changed={}", path.display());
            }
        }
    }
    if Path::new(".git/packed-refs").exists() {
        println!("cargo:rerun-if-changed=.git/packed-refs");
    }
    println!("cargo:rerun-if-env-changed=SOUNDTHIS_GIT_SHA");
    println!("cargo:rerun-if-env-changed=SOUNDTHIS_BUILD_TIME_UTC");

    let git_sha = std::env::var("SOUNDTHIS_GIT_SHA")
        .ok()
        .filter(|v| !v.trim().is_empty())
        .or_else(|| {
            Command::new("git")
                .args(["rev-parse", "--short", "HEAD"])
                .output()
                .ok()
                .filter(|o| o.status.success())
                .and_then(|o| String::from_utf8(o.stdout).ok())
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
        })
        .unwrap_or_else(|| "unknown".to_string());

    let build_time_utc = std::env::var("SOUNDTHIS_BUILD_TIME_UTC")
        .ok()
        .filter(|v| !v.trim().is_empty())
        .or_else(|| {
            Command::new("date")
                .args(["-u", "+%Y-%m-%dT%H:%M:%SZ"])
                .output()
                .ok()
                .filter(|o| o.status.success())
                .and_then(|o| String::from_utf8(o.stdout).ok())
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
        })
        .unwrap_or_else(|| "unknown".to_string());

    println!("cargo:rustc-env=SOUNDTHIS_GIT_SHA={git_sha}");
    println!("cargo:rustc-env=SOUNDTHIS_BUILD_TIME_UTC={build_time_utc}");
}
