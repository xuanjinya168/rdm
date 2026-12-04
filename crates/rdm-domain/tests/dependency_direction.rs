//! 架构约束：内部 crate 之间的依赖方向。
//!
//! 规则来自 CONTRIBUTING.md 的分层设计，这里把它变成可执行的测试：
//! 领域层不依赖任何内部 crate，其余后端 crate 只能依赖比它更靠近
//! 领域层的 crate，桌面应用可以依赖任意后端 crate，但没有任何后端
//! crate 可以反向依赖桌面应用。
//!
//! 测试直接解析各 crate 的 `Cargo.toml`（含普通、dev、build 以及
//! 按目标平台划分的依赖段），因此新增依赖时无需手工同步这里的清单。

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use toml::Value;

/// 每个后端 crate 允许依赖的内部 crate。
const ALLOWED_INTERNAL_DEPS: &[(&str, &[&str])] = &[
    ("rdm-domain", &[]),
    ("rdm-storage", &["rdm-domain"]),
    ("rdm-http", &["rdm-domain"]),
    ("rdm-resolver", &["rdm-domain"]),
    ("rdm-bridge", &["rdm-domain"]),
    ("rdm-engine", &["rdm-domain", "rdm-storage", "rdm-http"]),
    (
        "rdm-service",
        &["rdm-domain", "rdm-storage", "rdm-http", "rdm-engine"],
    ),
];

/// 桌面应用 crate 的名字；它位于独立 workspace，不在 `crates/` 下。
const DESKTOP: &str = "rdm-desktop";

fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(Path::parent)
        .expect("rdm-domain 应位于 <仓库根>/crates/rdm-domain")
        .to_path_buf()
}

/// `crates/*` 下所有含 `Cargo.toml` 的目录，按名字排序。
fn backend_manifests() -> Vec<(String, PathBuf)> {
    let mut manifests: Vec<(String, PathBuf)> = std::fs::read_dir(repo_root().join("crates"))
        .expect("应能读取 crates/ 目录")
        .filter_map(|entry| {
            let path = entry.ok()?.path();
            path.is_dir()
                .then(|| path.join("Cargo.toml"))
                .and_then(|m| {
                    m.is_file().then(|| {
                        let name = path.file_name()?.to_string_lossy().into_owned();
                        Some((name, m))
                    })
                })?
        })
        .collect();
    manifests.sort();
    manifests
}

fn parse_manifest(path: &Path) -> Value {
    let text = std::fs::read_to_string(path)
        .unwrap_or_else(|error| panic!("读取 {} 失败: {error}", path.display()));
    toml::from_str(&text).unwrap_or_else(|error| panic!("解析 {} 失败: {error}", path.display()))
}

/// 收集一个依赖段（如 `dependencies`）中指向内部 crate 的名字。
/// 通过 `package = "rdm-…"` 重命名的依赖同样会被识别。
fn internal_names(section: Option<&Value>, into: &mut BTreeSet<String>) {
    let Some(Value::Table(table)) = section else {
        return;
    };
    for (key, spec) in table {
        let renamed = spec.get("package").and_then(Value::as_str);
        if key.starts_with("rdm-") {
            into.insert(key.clone());
        } else if let Some(name) = renamed {
            if name.starts_with("rdm-") {
                into.insert(name.to_string());
            }
        }
    }
}

/// 清单中出现的全部内部依赖（普通、dev、build 与平台特定依赖段）。
fn internal_deps(manifest: &Value) -> BTreeSet<String> {
    let mut deps = BTreeSet::new();
    for key in ["dependencies", "dev-dependencies", "build-dependencies"] {
        internal_names(manifest.get(key), &mut deps);
    }
    if let Some(Value::Table(targets)) = manifest.get("target") {
        for target in targets.values() {
            for key in ["dependencies", "dev-dependencies", "build-dependencies"] {
                internal_names(target.get(key), &mut deps);
            }
        }
    }
    deps
}

fn allowed_map() -> BTreeMap<&'static str, BTreeSet<&'static str>> {
    ALLOWED_INTERNAL_DEPS
        .iter()
        .map(|(name, allowed)| (*name, allowed.iter().copied().collect()))
        .collect()
}

#[test]
fn backend_crates_only_depend_on_allowed_internal_crates() {
    let allowed = allowed_map();
    let manifests = backend_manifests();
    assert!(
        !manifests.is_empty(),
        "未在 crates/ 下找到任何 crate，路径解析可能已失效"
    );

    let mut violations = Vec::new();
    for (name, path) in &manifests {
        let Some(permitted) = allowed.get(name.as_str()) else {
            violations.push(format!(
                "crate `{name}` 未在依赖方向规则中登记；请先在 \
                 ALLOWED_INTERNAL_DEPS 中声明它允许依赖的内部 crate"
            ));
            continue;
        };
        let permitted_list = if permitted.is_empty() {
            "（不允许任何内部依赖）".to_string()
        } else {
            permitted
                .iter()
                .map(|dep| format!("`{dep}`"))
                .collect::<Vec<_>>()
                .join("、")
        };
        for dep in internal_deps(&parse_manifest(path)) {
            if !permitted.contains(dep.as_str()) {
                violations.push(format!(
                    "依赖方向违规：crate `{name}` 不得依赖 `{dep}`；`{name}` 允许的内部依赖为 \
                     {permitted_list}"
                ));
            }
        }
    }

    assert!(violations.is_empty(), "{}", violations.join("\n"));
}

#[test]
fn no_backend_crate_depends_on_desktop() {
    let mut violations = Vec::new();
    for (name, path) in backend_manifests() {
        for dep in internal_deps(&parse_manifest(&path)) {
            if dep == DESKTOP {
                violations.push(format!(
                    "依赖方向违规：后端 crate `{name}` 不得依赖桌面应用 `{DESKTOP}`"
                ));
            }
        }
    }

    assert!(violations.is_empty(), "{}", violations.join("\n"));
}

#[test]
fn desktop_depends_only_on_existing_backend_crates() {
    let manifest_path = repo_root().join("apps").join(DESKTOP).join("Cargo.toml");
    let manifest = parse_manifest(&manifest_path);
    assert!(
        manifest.get("workspace").is_some(),
        "`{DESKTOP}` 应保持为独立 workspace（自带 `[workspace]`）"
    );

    let backends: BTreeSet<String> = backend_manifests()
        .into_iter()
        .map(|(name, _)| name)
        .collect();
    let mut violations = Vec::new();
    for dep in internal_deps(&manifest) {
        if !backends.contains(&dep) {
            violations.push(format!(
                "依赖方向违规：桌面应用 `{DESKTOP}` 依赖了 `{dep}`，但 crates/ 下不存在该 crate"
            ));
        }
    }

    assert!(violations.is_empty(), "{}", violations.join("\n"));
}
