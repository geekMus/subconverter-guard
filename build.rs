use std::env;
use std::fs;
use std::path::Path;
use std::process::Command;

/// 版本规则：<YYYY.MM.DD>[.N][+dev]
///   发布：2026.12.19 / 2026.12.19.1（来自 git tag、APP_VERSION 或 VERSION 文件）
///   开发：2026.12.19+dev（没有发布 tag 时自动生成）
fn parse_version(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    let value = trimmed.strip_prefix('v').unwrap_or(trimmed);
    if value.is_empty() {
        return None;
    }
    let (core, dev) = match value.strip_suffix("+dev") {
        Some(core) => (core, true),
        None => (value, false),
    };
    let segs: Vec<&str> = core.split('.').collect();
    if segs.len() != 3 && segs.len() != 4 {
        return None;
    }
    if segs
        .iter()
        .any(|p| p.is_empty() || !p.chars().all(|c| c.is_ascii_digit()))
    {
        return None;
    }
    if segs[0].len() != 4 || segs[1].len() != 2 || segs[2].len() != 2 {
        return None;
    }
    let year: i32 = segs[0].parse().ok()?;
    let month: u32 = segs[1].parse().ok()?;
    let day: u32 = segs[2].parse().ok()?;
    chrono::NaiveDate::from_ymd_opt(year, month, day)?;
    if segs.len() == 4 {
        let n: u32 = segs[3].parse().ok()?;
        if n == 0 {
            return None;
        }
    }
    Some(format!("{core}{}", if dev { "+dev" } else { "" }))
}

fn read_version_file(root: &Path) -> Option<String> {
    let raw = fs::read_to_string(root.join("VERSION")).ok()?;
    parse_version(&raw)
}

fn git_tag_version(root: &Path) -> Option<String> {
    let output = Command::new("git")
        .args(["describe", "--tags", "--exact-match"])
        .current_dir(root)
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    let text = String::from_utf8(output.stdout).ok()?;
    parse_version(text.trim())
}

fn env_value(key: &str) -> Option<String> {
    env::var(key)
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
}

fn git_value(root: &Path, args: &[&str]) -> Option<String> {
    Command::new("git")
        .args(args)
        .current_dir(root)
        .output()
        .ok()
        .filter(|o| o.status.success())
        .and_then(|o| String::from_utf8(o.stdout).ok())
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
}

fn main() {
    let root = env::var("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR not set");
    let root = Path::new(&root);
    for key in ["APP_VERSION", "APP_COMMIT", "APP_BRANCH"] {
        println!("cargo:rerun-if-env-changed={key}");
    }
    println!("cargo:rerun-if-changed=VERSION");
    for candidate in [".git/HEAD", ".git/packed-refs", ".git/refs/tags"] {
        if root.join(candidate).exists() {
            println!("cargo:rerun-if-changed={candidate}");
        }
    }

    let explicit = env::var("APP_VERSION").unwrap_or_default().trim().to_string();
    let version = if !explicit.is_empty() {
        parse_version(&explicit).unwrap_or_else(|| {
            panic!(
                "APP_VERSION「{explicit}」不符合日期版本格式（例如 2026.12.19、2026.12.19.1 或 2026.12.19+dev）"
            )
        })
    } else if let Some(v) = read_version_file(root) {
        v
    } else if let Some(v) = git_tag_version(root) {
        v
    } else {
        format!("{}+dev", chrono::Local::now().format("%Y.%m.%d"))
    };

    // Docker 构建上下文不含 .git，发布工作流通过 APP_COMMIT / APP_BRANCH 显式注入；
    // 本地构建才回退到 git，缺失时标记 unknown，避免发布镜像被误判成 dev 构建。
    let commit = env_value("APP_COMMIT")
        .or_else(|| git_value(root, &["rev-parse", "--short", "HEAD"]))
        .map(|value| value.chars().take(7).collect::<String>())
        .unwrap_or_else(|| "unknown".into());
    let branch = env_value("APP_BRANCH")
        .or_else(|| git_value(root, &["rev-parse", "--abbrev-ref", "HEAD"]))
        .unwrap_or_else(|| "unknown".into());
    let build_time = chrono::Utc::now().format("%Y-%m-%dT%H:%M:%SZ").to_string();
    let release = !version.ends_with("+dev");

    println!("cargo:rustc-env=SUBGATE_VERSION={version}");
    println!("cargo:rustc-env=SUBGATE_BUILD_COMMIT={commit}");
    println!("cargo:rustc-env=SUBGATE_BUILD_BRANCH={branch}");
    println!("cargo:rustc-env=SUBGATE_BUILD_TIME={build_time}");
    println!("cargo:rustc-env=SUBGATE_VERSION_RELEASE={}", if release { "true" } else { "false" });
}
