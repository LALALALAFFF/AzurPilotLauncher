//! 启动器环境管理：定位核心、首次安装核心与依赖，以及版本管理入口。
//!
//! 首次安装（`deploy_environment`）只在本地找不到核心时执行：从用户自己的
//! GitHub 仓库获取官方核心源码，用内嵌 uv 安装 Python 3.14 与项目依赖，
//! 必要时下载便携 Node.js 构建前端，并尽力安装 Android platform-tools。
//! 安装到用户数据目录，避免 macOS App Translocation 导致的只读路径问题。
//! 安装完成后启动器只使用本地环境；更新与回退由用户手动触发。
use anyhow::{anyhow, bail, Context, Result};
use rust_i18n::t;
use serde_json::Value as JsonValue;
use std::{
    fs,
    io::{Read, Write},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
    thread,
    time::{Duration, Instant},
};
use tracing::{info, warn};

use crate::{progress::SplashUpdate, settings::Settings};

/// 核心仓库（用户自己维护的仓库）。
const CORE_URL: &str = "https://github.com/LALALALAFFF/AzurPilot.git";
const CORE_BRANCH: &str = "master";
/// 没有可用 Git 时的源码压缩包下载地址（codeload 直接提供 zip）。
const CORE_ARCHIVE_URL: &str =
    "https://codeload.github.com/LALALALAFFF/AzurPilot/zip/refs/heads/master";
const PYTHON_VERSION: &str = "3.14.11";
const BOOTSTRAP_UV: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/bootstrap_uv.bin"));

/// 用户数据目录：`~/Library/Application Support/AzurPilot`（macOS）。
pub(crate) fn app_data_dir() -> Option<PathBuf> {
    dirs::data_local_dir().map(|dir| dir.join("AzurPilot"))
}

/// 首次安装写入的核心目录；不随应用包移动，也不受 App Translocation 影响。
pub(crate) fn managed_core_dir() -> PathBuf {
    app_data_dir()
        .unwrap_or_else(|| PathBuf::from(".azurpilot-core"))
        .join("core")
}

fn core_checkout_present(dir: &Path) -> bool {
    dir.join("gui.py").is_file() && dir.join("maintain.py").is_file()
}

/// 定位核心仓库根目录。
///
/// 顺序：环境变量 `AZURPILOT_REPO_DIR` → 启动器附近（便携式同目录布局）→
/// 用户数据目录中的核心。都不存在时返回用户数据目录作为首次安装目标。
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
        if core_checkout_present(&candidate) {
            return candidate;
        }
    }
    managed_core_dir()
}

pub fn setup_environment() -> Result<()> {
    let root = azurpilot_repo_dir();
    // Finder 可能在只读目录中启动，或尚未安装核心。
    if root.is_dir() && std::env::set_current_dir(&root).is_ok() {
        prepend_path_to_env("PATH", venv_bin_dir());
        prepend_path_to_env("PATH", root.join(".azurpilot/tools/adb"));
    } else {
        let base = app_data_dir()
            .ok_or_else(|| anyhow!("找不到用户应用数据目录"))?
            .join("launcher");
        fs::create_dir_all(&base)?;
        std::env::set_current_dir(base)?;
    }
    Ok(())
}

/// 本地是否具备启动核心的全部文件。
pub(crate) fn validate_local() -> Result<()> {
    let root = azurpilot_repo_dir();
    for file in [root.join("gui.py"), root.join("maintain.py"),
                 root.join("local_policy.py"), venv_python(),
                 root.join("frontend/dist/index.html")] {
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

/// Only extract the signed app's bundled payload into a fresh staging directory.
/// Existing checkouts, databases and configuration are never replaced.
#[cfg(target_os = "macos")]
fn install_bundle(root: &Path, archive: &Path, cancel: &AtomicBool) -> Result<()> {
    let parent = root.parent().context("无法确定安装目录")?;
    fs::create_dir_all(parent)?;
    if root.symlink_metadata().is_ok() {
        bail!("已有核心目录不完整，已保留原文件。请备份后移走该目录再安装：{}", root.display());
    }
    let staging = tempfile::Builder::new().prefix(".install-").tempdir_in(parent)?;
    let mut unpack = Command::new("/usr/bin/tar");
    unpack.args(["-xzf"]).arg(archive).arg("-C").arg(staging.path());
    run_logged_command(&mut unpack, cancel, "解压离线核心")?;
    for name in ["gui.py", "maintain.py", "local_policy.py", "frontend/dist/index.html", ".venv/bin/python", ".git/HEAD"] {
        if !staging.path().join(name).is_file() {
            bail!("离线安装包不完整，缺少 {name}");
        }
    }
    let mut check = Command::new(staging.path().join(".venv/bin/python"));
    check.current_dir(staging.path()).args(["-I", "-B", "-c", "import sys, os; sys.path.insert(0, os.getcwd()); import cv2, numpy, uvicorn, module.device, adbutils"]);
    run_logged_command(&mut check, cancel, "检查离线 Python 环境")?;
    crate::launcher::ensure_not_cancelled(cancel)?;
    fs::rename(staging.path(), root).context("保存离线核心失败")?;
    Ok(())
}

/// 首次安装核心：下载源码 → Python/虚拟环境 → 依赖 → 前端 → ADB。
///
/// 已有完整环境时直接返回。源码只从用户自己的仓库获取。
pub fn deploy_environment(
    mut progress: impl FnMut(SplashUpdate),
    cancel: Arc<AtomicBool>,
    settings: &Settings,
) -> Result<()> {
    let root = azurpilot_repo_dir();
    crate::launcher::ensure_not_cancelled(&cancel)?;

    #[cfg(target_os = "macos")]
    {
        let exe = std::env::current_exe()?;
        let archive = exe.parent().context("无法定位应用")?.join("../Resources/core.tar.gz");
        if archive.is_file() {
            if validate_local().is_ok() {
                return Ok(());
            }
            progress(SplashUpdate::loading("安装核心", "正在解压离线核心并检查运行环境…", 30.0));
            install_bundle(&root, &archive, &cancel)?;
            setup_environment()?;
            progress(SplashUpdate::loading("安装完成", "可以直接启动", 100.0));
            return validate_local();
        }
    }

    if !core_checkout_present(&root) {
        progress(SplashUpdate::loading(
            t!("setup.downloading_core_title"),
            t!("setup.downloading_core_detail"),
            5.0,
        ));
        fetch_core_source(&root, &cancel, &mut progress)?;
    }
    crate::launcher::ensure_not_cancelled(&cancel)?;

    let uv = bootstrap_uv_path()?;
    let venv = root.join(".venv");
    let python_install_dir = venv.join("python");

    // 1. 独立 Python（uv managed Python），放在 .venv/python 内。
    if managed_python_executable(&root).is_none() {
        fs::create_dir_all(&python_install_dir)?;
        progress(SplashUpdate::loading(
            t!("setup.download_python_title"),
            t!("setup.downloading_python_action", version = PYTHON_VERSION),
            15.0,
        ));
        let mut cmd = Command::new(&uv);
        cmd.args(["python", "install", "--install-dir"])
            .arg(&python_install_dir)
            .args(["--no-bin", "--managed-python", PYTHON_VERSION]);
        configure_uv(&mut cmd, &root, &python_install_dir);
        cmd.current_dir(&root);
        run_logged_command(&mut cmd, &cancel, "下载 Python 运行时")?;
        if managed_python_executable(&root).is_none() {
            bail!("Python {PYTHON_VERSION} 安装后未找到解释器");
        }
    }
    let managed_python = managed_python_executable(&root)
        .ok_or_else(|| anyhow!("Python {PYTHON_VERSION} 安装后未找到解释器"))?;

    // 2. 创建可重定位的 .venv。
    if !venv_python_ok() {
        progress(SplashUpdate::loading(
            t!("setup.creating_venv_title"),
            t!("setup.creating_venv"),
            25.0,
        ));
        let mut cmd = Command::new(&uv);
        cmd.args(["venv", "--allow-existing", "--relocatable", "--python"])
            .arg(&managed_python)
            .arg(&venv);
        configure_uv(&mut cmd, &root, &python_install_dir);
        cmd.current_dir(&root);
        run_logged_command(&mut cmd, &cancel, "创建 Python 虚拟环境")?;
    }

    // 3. 按 uv.lock 同步项目依赖（不安装 dev 组、不安装项目本身）。
    progress(SplashUpdate::loading(
        t!("setup.installing_deps"),
        t!("setup.syncing_deps"),
        45.0,
    ));
    let mut cmd = Command::new(&uv);
    cmd.args(["sync", "--project"])
        .arg(&root)
        .arg("--python")
        .arg(venv_python())
        .args(["--frozen", "--no-dev", "--no-install-project"])
        .env("UV_PYTHON_DOWNLOADS", "never");
    configure_uv(&mut cmd, &root, &python_install_dir);
    cmd.current_dir(&root);
    run_logged_command(&mut cmd, &cancel, "同步 Python 依赖")?;

    // 4. 构建前端（已有匹配的 dist 时无需 Node.js）。
    progress(SplashUpdate::loading(
        t!("setup.building_frontend"),
        t!("setup.building_frontend_detail"),
        80.0,
    ));
    build_frontend(&root, &cancel, settings, &mut progress)?;

    // 5. ADB 缺失时尝试安装 Android platform-tools（失败不阻断核心启动）。
    if !adb_installed() {
        progress(SplashUpdate::loading(
            t!("setup.installing_adb_title"),
            t!("setup.installing_adb_detail"),
            92.0,
        ));
        if let Err(error) = install_adb(&root, &cancel, &mut progress) {
            if cancel.load(Ordering::SeqCst) {
                return Err(error);
            }
            warn!("安装 ADB 失败，核心仍可启动，可在 deploy.yaml 中手动指定 adb：{error:#}");
        }
    }

    crate::launcher::ensure_not_cancelled(&cancel)?;
    validate_local()?;
    info!("核心安装完成：{}", root.display());
    Ok(())
}

fn progress_value(value: f64) -> f64 {
    value.clamp(0.0, 100.0)
}

fn preview_uv_output(text: &str) -> String {
    text.lines()
        .filter(|line| !line.trim().is_empty())
        .rev()
        .take(12)
        .collect::<Vec<_>>()
        .into_iter()
        .rev()
        .collect::<Vec<_>>()
        .join("\n")
}

fn run_logged_command(cmd: &mut Command, cancel: &AtomicBool, label: &str) -> Result<String> {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x08000000);
    }
    cmd.stdin(Stdio::null());
    let log = tempfile::NamedTempFile::new().context("创建命令日志失败")?;
    let stdout = log.reopen()?;
    let stderr = log.reopen()?;
    cmd.stdout(Stdio::from(stdout)).stderr(Stdio::from(stderr));
    let mut child = cmd.spawn().with_context(|| format!("{label} 启动失败"))?;
    loop {
        if cancel.load(Ordering::SeqCst) {
            let _ = child.kill();
            let _ = child.wait();
            bail!(t!("launcher.cancelled"));
        }
        if let Some(status) = child.try_wait()? {
            let output = fs::read_to_string(log.path()).unwrap_or_default();
            if status.success() {
                return Ok(output);
            }
            let tail = preview_uv_output(&output);
            bail!(
                "{label} 失败（{status}）{}",
                if tail.is_empty() {
                    String::new()
                } else {
                    format!("：\n{tail}")
                }
            );
        }
        thread::sleep(Duration::from_millis(150));
    }
}

/// 供 nodejs 模块等使用的可取消状态命令（不解析输出）。
pub fn run_status_command(
    cmd: &mut Command,
    cancel_requested: &AtomicBool,
) -> Result<std::process::ExitStatus> {
    let mut child = crate::task_process::TaskChild::spawn(cmd)?;
    loop {
        if cancel_requested.load(Ordering::SeqCst) {
            let _ = child.kill();
            let _ = child.wait();
            bail!(t!("launcher.cancelled"));
        }
        if let Some(status) = child.try_wait()? {
            return Ok(status);
        }
        thread::sleep(Duration::from_millis(100));
    }
}

fn configure_uv(cmd: &mut Command, root: &Path, python_install_dir: &Path) {
    cmd.env("UV_NO_PROGRESS", "1")
        .env_remove("UV_PYTHON")
        .env_remove("UV_PROJECT_ENVIRONMENT")
        .env("UV_PYTHON_INSTALL_DIR", python_install_dir)
        .env("UV_CACHE_DIR", root.join(".uv-cache"));
    isolate_python_child_environment(cmd);
}

/// 释放内嵌 uv 到独立临时目录；本地开发构建可回退到 UV 环境变量/PATH。
fn bootstrap_uv_path() -> Result<PathBuf> {
    if !BOOTSTRAP_UV.is_empty() {
        let dir = std::env::temp_dir().join(format!("azurpilot-launcher-{}", std::process::id()));
        fs::create_dir_all(&dir)?;
        let path = dir.join(if cfg!(windows) { "uv.exe" } else { "uv" });
        if fs::metadata(&path).map(|m| m.len()).unwrap_or(0) != BOOTSTRAP_UV.len() as u64 {
            fs::write(&path, BOOTSTRAP_UV)?;
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                let mut permissions = fs::metadata(&path)?.permissions();
                permissions.set_mode(0o755);
                fs::set_permissions(&path, permissions)?;
            }
        }
        return Ok(path);
    }
    if let Some(path) = std::env::var_os("UV").map(PathBuf::from) {
        if path.is_file() {
            return Ok(path);
        }
    }
    if let Some(path) = find_on_path("uv") {
        return Ok(path);
    }
    bail!("缺少内嵌 uv，且未找到系统 uv，请使用正式打包的启动器")
}

fn find_on_path(executable: &str) -> Option<PathBuf> {
    let path = std::env::var_os("PATH")?;
    for dir in std::env::split_paths(&path) {
        let candidate = dir.join(executable);
        if candidate.is_file() {
            return Some(candidate);
        }
        #[cfg(windows)]
        {
            let candidate = dir.join(format!("{executable}.exe"));
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }
    None
}

fn managed_python_executable(root: &Path) -> Option<PathBuf> {
    let install_dir = root.join(".venv").join("python");
    let entries = fs::read_dir(install_dir).ok()?;
    for entry in entries.flatten() {
        let path = entry.path();
        let name = entry.file_name();
        let name = name.to_string_lossy();
        if !name.starts_with("cpython-3.14-") {
            continue;
        }
        let candidates = if cfg!(windows) {
            vec![path.join("python.exe")]
        } else {
            vec![path.join("bin").join("python3.14"), path.join("bin").join("python")]
        };
        for candidate in candidates {
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }
    None
}

fn venv_python_ok() -> bool {
    let python = venv_python();
    python.is_file()
        && Command::new(&python)
            .args(["-I", "-c", "import sys"])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .is_ok_and(|status| status.success())
}

fn git_available() -> bool {
    Command::new("git")
        .arg("--version")
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|status| status.success())
}

fn fetch_core_source(
    root: &Path,
    cancel: &Arc<AtomicBool>,
    _progress: &mut impl FnMut(SplashUpdate),
) -> Result<()> {
    let parent = root.parent().context("核心目录缺少父目录")?;
    fs::create_dir_all(parent)?;
    if root.exists() {
        if root.read_dir()?.next().is_some() {
            bail!(
                "目录 {} 已存在但不是有效的核心，请检查或移走后重试",
                root.display()
            );
        }
        fs::remove_dir_all(root)?;
    }
    let staging = parent.join(format!(".core-staging-{}", std::process::id()));
    if staging.exists() {
        fs::remove_dir_all(&staging)?;
    }
    let result = (|| -> Result<()> {
        let mut git_error: Option<anyhow::Error> = None;
        if git_available() {
            match clone_with_git(&staging, cancel) {
                Ok(()) if core_checkout_present(&staging) => {}
                Ok(()) => {
                    git_error = Some(anyhow!("仓库缺少核心入口文件"));
                    let _ = fs::remove_dir_all(&staging);
                }
                Err(error) => {
                    if cancel.load(Ordering::SeqCst) {
                        return Err(error);
                    }
                    warn!("Git 克隆核心失败，改用压缩包下载：{error:#}");
                    git_error = Some(error);
                    let _ = fs::remove_dir_all(&staging);
                }
            }
        }
        if !core_checkout_present(&staging) {
            if staging.exists() {
                fs::remove_dir_all(&staging)?;
            }
            download_core_zip(&staging, cancel)?;
            if !core_checkout_present(&staging) {
                bail!(
                    "下载的核心不完整{}",
                    git_error
                        .map(|error| format!("（Git：{error:#}）"))
                        .unwrap_or_default()
                );
            }
        }
        exclude_launcher_dirs(&staging);
        fs::rename(&staging, root)?;
        Ok(())
    })();
    if result.is_err() {
        let _ = fs::remove_dir_all(&staging);
    }
    result
}

/// 启动器会在核心目录写入 `.azurpilot/` 工具缓存；写入本地 git 排除规则，
/// 避免未跟踪文件阻塞基于工作区检查的更新与回退。
fn exclude_launcher_dirs(root: &Path) {
    let info = root.join(".git").join("info");
    if !info.is_dir() {
        return;
    }
    let exclude = info.join("exclude");
    let mut content = fs::read_to_string(&exclude).unwrap_or_default();
    for entry in [".azurpilot/"] {
        if !content.lines().any(|line| line.trim() == entry) {
            if !content.is_empty() && !content.ends_with('\n') {
                content.push('\n');
            }
            content.push_str(entry);
            content.push('\n');
        }
    }
    if let Err(error) = fs::write(&exclude, content) {
        warn!("写入核心 git 排除规则失败：{error:#}");
    }
}

fn clone_with_git(staging: &Path, cancel: &AtomicBool) -> Result<()> {
    let mut cmd = Command::new("git");
    cmd.args(["-c", "submodule.recurse=false"])
    .args([
        "clone",
        "--depth",
        "1",
        "--branch",
        CORE_BRANCH,
        "--single-branch",
        CORE_URL,
    ])
    .arg(staging)
    .env("GIT_TERMINAL_PROMPT", "0")
    .env("GIT_LFS_SKIP_SMUDGE", "1");
    run_logged_command(&mut cmd, cancel, "下载核心源码")?;
    Ok(())
}

fn http_client(timeout: Duration) -> Result<crate::http_client::Client> {
    Ok(crate::http_client::Client::builder()
        .connect_timeout(Duration::from_secs(15))
        .timeout(timeout)
        .user_agent(concat!("AzurPilotLauncher/", env!("CARGO_PKG_VERSION")))
        .redirect_limit(10)
        .build()?)
}

/// 下载到临时文件；返回的文件保持打开且在结束时会 sync。
fn download_to_temp(
    url: &str,
    timeout: Duration,
    max_bytes: u64,
    cancel: &Arc<AtomicBool>,
    mut on_progress: impl FnMut(u64, Option<u64>),
) -> Result<tempfile::NamedTempFile> {
    let client = http_client(timeout)?;
    let response = crate::cancel::request(client.get(url), cancel)?.error_for_status()?;
    let total = response.content_length();
    if total.is_some_and(|size| size > max_bytes) {
        bail!("下载文件超过大小限制");
    }
    let mut temp = tempfile::NamedTempFile::new()?;
    let mut body = crate::cancel::body(response, cancel.clone());
    let mut buffer = vec![0u8; 128 * 1024];
    let mut received = 0u64;
    let mut last = Instant::now();
    loop {
        crate::launcher::ensure_not_cancelled(cancel)?;
        let read = body.read(&mut buffer)?;
        if read == 0 {
            break;
        }
        received += read as u64;
        if received > max_bytes {
            bail!("下载文件超过大小限制");
        }
        temp.as_file_mut().write_all(&buffer[..read])?;
        if last.elapsed() >= Duration::from_millis(200) {
            on_progress(received, total);
            last = Instant::now();
        }
    }
    temp.as_file().sync_all()?;
    on_progress(received, total);
    Ok(temp)
}

fn download_core_zip(staging: &Path, cancel: &Arc<AtomicBool>) -> Result<()> {
    let temp = download_to_temp(
        CORE_ARCHIVE_URL,
        Duration::from_secs(30 * 60),
        2 * 1024 * 1024 * 1024,
        cancel,
        |_, _| {},
    )?;
    let mut zip = zip::ZipArchive::new(temp.reopen()?)?;
    extract_zip(&mut zip, staging, true)?;
    Ok(())
}

fn extract_zip(
    zip: &mut zip::ZipArchive<std::fs::File>,
    destination: &Path,
    strip_first_component: bool,
) -> Result<()> {
    fs::create_dir_all(destination)?;
    for index in 0..zip.len() {
        let mut entry = zip.by_index(index)?;
        let Some(name) = entry.enclosed_name() else {
            continue;
        };
        let relative: PathBuf = if strip_first_component {
            name.components().skip(1).collect()
        } else {
            name.to_path_buf()
        };
        if relative.as_os_str().is_empty() {
            continue;
        }
        let out = destination.join(&relative);
        if entry.is_dir() {
            fs::create_dir_all(&out)?;
            continue;
        }
        if let Some(parent) = out.parent() {
            fs::create_dir_all(parent)?;
        }
        let mut target = fs::File::create(&out)?;
        std::io::copy(&mut entry, &mut target)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = entry.unix_mode().unwrap_or(0o644);
            fs::set_permissions(&out, fs::Permissions::from_mode(mode & 0o777))?;
        }
    }
    Ok(())
}

fn adb_exe_name() -> &'static str {
    if cfg!(windows) {
        "adb.exe"
    } else {
        "adb"
    }
}

fn adb_installed() -> bool {
    let dir = venv_bin_dir();
    dir.join(adb_exe_name()).is_file()
        && (!cfg!(windows) || (dir.join("AdbWinApi.dll").is_file()
            && dir.join("AdbWinUsbApi.dll").is_file()))
}

fn install_adb(
    _root: &Path,
    cancel: &Arc<AtomicBool>,
    progress: &mut impl FnMut(SplashUpdate),
) -> Result<()> {
    let exe = adb_exe_name();
    if adb_installed() {
        return Ok(());
    }
    let url = if cfg!(target_os = "macos") {
        "https://dl.google.com/android/repository/platform-tools-latest-darwin.zip"
    } else if cfg!(windows) {
        "https://dl.google.com/android/repository/platform-tools-latest-windows.zip"
    } else {
        "https://dl.google.com/android/repository/platform-tools-latest-linux.zip"
    };
    let temp = download_to_temp(
        url,
        Duration::from_secs(10 * 60),
        256 * 1024 * 1024,
        cancel,
        |received, total| {
            let fraction = total
                .filter(|total| *total > 0)
                .map(|total| (received as f64 / total as f64).clamp(0.0, 1.0))
                .unwrap_or(0.0);
            progress(SplashUpdate::loading(
                t!("setup.installing_adb_title"),
                format!("{:.1} MiB", received as f64 / 1048576.0),
                progress_value(92.0 + fraction * 6.0),
            ));
        },
    )?;
    let mut zip = zip::ZipArchive::new(temp.reopen()?)?;
    let mut found = false;
    for index in 0..zip.len() {
        crate::launcher::ensure_not_cancelled(cancel)?;
        let mut entry = zip.by_index(index)?;
        if entry.is_dir() {
            continue;
        }
        let name = entry.name().rsplit('/').next().unwrap_or_default();
        let file_name = if name == exe {
            found = true;
            exe
        } else if cfg!(windows) && name.eq_ignore_ascii_case("AdbWinApi.dll") {
            "AdbWinApi.dll"
        } else if cfg!(windows) && name.eq_ignore_ascii_case("AdbWinUsbApi.dll") {
            "AdbWinUsbApi.dll"
        } else {
            continue;
        };
        let target = venv_bin_dir().join(file_name);
        if let Some(parent) = target.parent() {
            fs::create_dir_all(parent)?;
        }
        let mut file = fs::File::create(&target)?;
        std::io::copy(&mut entry, &mut file)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&target, fs::Permissions::from_mode(0o755))?;
        }
    }
    if !found || !adb_installed() {
        bail!("platform-tools 压缩包中缺少 {exe} 或配套动态库");
    }
    Ok(())
}

fn build_frontend(
    root: &Path,
    cancel: &Arc<AtomicBool>,
    settings: &Settings,
    progress: &mut impl FnMut(SplashUpdate),
) -> Result<()> {
    #[cfg(not(windows))]
    let script = "from deploy.frontend import ensure_frontend; ensure_frontend()";
    // The core's normal runtime uses npm --offline. Only the explicit installer
    // may populate an empty cache. Keep the core's lock and fingerprint checks.
    #[cfg(windows)]
    let script = r#"
import subprocess
from deploy import frontend

def install_locked(command, directory, flags, method, registries=None):
    subprocess.run([*command, 'ci', '--include=dev', '--include=optional',
                    '--no-audit', '--no-fund', '--prefer-offline', '--offline=false',
                    '--registry=https://registry.npmjs.org'],
                   cwd=directory, check=True, timeout=600, **flags)

frontend._install_dependencies = install_locked
frontend.ensure_frontend()
"#;
    let make_command = || {
        let mut cmd = Command::new(venv_python());
        cmd.args(["-u", "-c", script]).current_dir(root);
        #[cfg(windows)]
        cmd.env("npm_config_cache", root.join("cache/npm"));
        isolate_python_child_environment(&mut cmd);
        cmd
    };
    // 已有匹配指纹的 dist 时直接返回，不需要 Node.js。
    if run_logged_command(&mut make_command(), cancel, "构建前端").is_ok() {
        return Ok(());
    }
    crate::launcher::ensure_not_cancelled(cancel)?;
    let node_bin = crate::nodejs::ensure(
        root,
        &venv_python(),
        cancel.clone(),
        &settings.sources,
        |update| progress(update),
    )?;
    let mut cmd = make_command();
    crate::nodejs::configure_command(&mut cmd, &node_bin)?;
    run_logged_command(&mut cmd, cancel, "构建前端")?;
    if !root.join("frontend/dist/index.html").is_file() {
        bail!("前端构建完成但未找到 frontend/dist/index.html");
    }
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

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(target_os = "macos")]
    #[test]
    #[ignore = "requires a built offline payload"]
    fn offline_install() {
        let parent = tempfile::tempdir().unwrap();
        let root = parent.path().join("Application Support/core");
        let archive = PathBuf::from(std::env::var_os("AP_TEST_ARCHIVE").unwrap());
        let cancel = AtomicBool::new(false);
        install_bundle(&root, &archive, &cancel).unwrap();
        fs::write(root.join("sentinel"), "keep").unwrap();
        assert!(install_bundle(&root, &archive, &cancel).is_err());
        assert_eq!(fs::read_to_string(root.join("sentinel")).unwrap(), "keep");
    }

    #[test]
    #[ignore = "network: downloads the core and installs its full environment"]
    fn deploy_into_empty_directory() {
        let dir = PathBuf::from(
            std::env::var("AZURPILOT_DEPLOY_TEST_DIR").expect("set AZURPILOT_DEPLOY_TEST_DIR"),
        );
        assert!(dir.is_absolute());
        std::env::set_var("AZURPILOT_REPO_DIR", &dir);
        let cancel = Arc::new(AtomicBool::new(false));
        deploy_environment(
            |update| eprintln!("deploy: {:.0}% {}", update.progress, update.title),
            cancel,
            &Settings::default(),
        )
        .unwrap();
        assert!(dir.join("gui.py").is_file());
        assert!(dir.join("frontend/dist/index.html").is_file());
        assert!(venv_python().is_file());
    }
}
