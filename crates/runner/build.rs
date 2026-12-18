//! Names the build `openherd --version` and `doctor` show: the commit CI built it from
//! (`GITHUB_SHA`, which GitHub's runners set), or `dev`.

fn main() {
    println!("cargo:rerun-if-env-changed=GITHUB_SHA");
    let build = std::env::var("GITHUB_SHA")
        .ok()
        .and_then(|sha| sha.get(..7).map(str::to_string))
        .unwrap_or_else(|| "dev".to_string());
    println!("cargo:rustc-env=OPENHERD_BUILD={build}");
}
