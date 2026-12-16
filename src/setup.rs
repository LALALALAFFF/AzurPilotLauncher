//! Offline launcher. The core and its Python environment are managed separately.
use anyhow::{bail, Result};
use serde_json::Value as JsonValue;
use std::{fs, path::PathBuf, process::Command, sync::{Arc, atomic::AtomicBool}};
use tracing::warn;
use crate::{progress::SplashUpdate, settings::Settings};

pub fn azurpilot_repo_dir() -> PathBuf {
    if let Some(path) = std::env::var_os("AZURPILOT_REPO_DIR") {
        let path = PathBuf::from(path);
        if path.is_absolute() {
            return path;
        }
    }
    let exe = std::env::current_exe().expect("launcher executable");
    for parent in exe.ancestors().skip(1).take(6) {
        let candidate = parent.join("AzurPilot");
        if candidate.join(".git").exists() || candidate.join("maintain.py").is_file() && candidate.join("gui.py").is_file() {
            return candidate;
        }
    }
    exe.parent().expect("launcher directory").join("AzurPilot")
}

pub fn setup_environment() -> Result<()> {
    let root = azurpilot_repo_dir();
    // Finder may start the app in read-only / before the core is installed.
    if root.is_dir() && std::env::set_current_dir(&root).is_ok() {
        prepend_path_to_env("PATH", venv_bin_dir());
        prepend_path_to_env("PATH", root.join(".azurpilot/tools/adb"));
    } else {
        let base = dirs::data_local_dir()
            .ok_or_else(|| anyhow::anyhow!("找不到用户应用数据目录"))?
            .join("AzurPilot").join("launcher");
        fs::create_dir_all(&base)?;
        std::env::set_current_dir(base)?;
    }
    Ok(())
}

pub(crate) fn validate_local() -> Result<()> {
    let root = azurpilot_repo_dir();
    for file in [root.join("gui.py"), root.join("maintain.py"),
                 root.join("local_policy.py"), venv_python()] {
        if !file.is_file() {
            bail!("缺少本地文件 {}。请准备 AzurPilot 和 .venv，或设置 AZURPILOT_REPO_DIR。", file.display());
        }
    }
    Ok(())
}

pub fn setup_azurpilot_repo(
    _progress: impl FnMut(SplashUpdate),
    cancel: Arc<AtomicBool>,
    _skip_update: bool,
    _settings: &Settings,
) -> Result<()> {
    crate::launcher::ensure_not_cancelled(&cancel)?;
    validate_local()?;
    std::env::set_current_dir(azurpilot_repo_dir())?;
    Ok(())
}

fn prepend_path_to_env(key: &str, path: PathBuf) {
    let mut paths = Vec::new();
    paths.push(path);
    if let Some(ref old_path) = &std::env::var_os(key) {
        paths.extend(std::env::split_paths(old_path));
    }
    match std::env::join_paths(paths) {
        Ok(joined) => std::env::set_var(key, joined),
        Err(e) => warn!("Failed to join paths for {key}: {e}"),
    }
}

/// 仓库内虚拟环境目录：`.venv`（所有平台一致）。
fn venv_dir() -> PathBuf {
    azurpilot_repo_dir().join(".venv")
}

/// `.venv` 的可执行文件目录：Windows 为 `Scripts`，Unix 为 `bin`。
fn venv_bin_dir() -> PathBuf {
    let venv = venv_dir();
    if cfg!(windows) {
        venv.join("Scripts")
    } else {
        venv.join("bin")
    }
}

/// `.venv` 内 Python 解释器的完整路径。
pub fn venv_python() -> PathBuf {
    venv_bin_dir().join(if cfg!(windows) {
        "python.exe"
    } else {
        "python"
    })
}

pub fn get_deploy_config() -> Option<JsonValue> {
    let config_content = fs::read_to_string("./config/deploy.yaml").ok()?;
    let config: JsonValue = serde_yaml::from_str(&config_content).ok()?;
    Some(config)
}

pub(crate) fn isolate_python_child_environment(cmd: &mut Command) {
    cmd.env_remove("AZURPILOT_PREBUILT");
    for key in [
        "PYTHONHOME",
        "pythonhome",
        "PYTHONPATH",
        "pythonpath",
        "VIRTUAL_ENV",
        "virtual_env",
        "__PYVENV_LAUNCHER__",
    ] {
        cmd.env_remove(key);
    }
}

pub fn core_versions(action: &str, current: &str, target: &str) -> Result<JsonValue> {
    let root = azurpilot_repo_dir();
    if !root.join(".git").exists() {
        bail!("找不到核心 Git 工作区，请检查 AZURPILOT_REPO_DIR");
    }
    let fallback = if cfg!(windows) { "python.exe" } else { "python3" };
    for python in [venv_python(), PathBuf::from(fallback)] {
        let mut cmd = Command::new(python);
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            cmd.creation_flags(0x08000000);
        }
        let output = cmd.current_dir(&root)
            .args(["-I", "-B", "-X", "utf8", "-c", include_str!("../core_versions.py"),
                   action, current, target]).output();
        if let Ok(out) = output {
            if !out.status.success() {
                bail!("版本管理进程异常退出，请检查当前版本后重试");
            }
            {
                let data: JsonValue = serde_json::from_slice(&out.stdout)?;
                if let Some(error) = data["error"].as_str() {
                    bail!("{}", error);
                }
                return Ok(data);
            }
        }
    }
    bail!("版本管理无法运行，请检查本地 Python 3 和 Git")
}
