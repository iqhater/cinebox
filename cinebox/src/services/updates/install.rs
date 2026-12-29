//! Preparing, verifying and applying update payloads on each platform.
//!
//! Downloads go to a staging folder, are checked against the release's SHA-256
//! digest and only then become a [`Payload`]. Applying the payload is the last
//! step and is separated from downloading, so the viewer decides when the app
//! restarts.

use std::path::{Path, PathBuf};
use std::time::Duration;

use cinebox_net::{NetConfig, send_resilient};
use futures_util::StreamExt;
use sha2::{Digest, Sha256};
use tokio::io::AsyncWriteExt;

use super::UpdateError;
use super::release::is_sha256_hex;
use super::state::{Payload, ReadyUpdate, ReleaseAsset, UpdateMethod, UpdateOffer};

const CONNECT_TIMEOUT: Duration = Duration::from_secs(15);
const REQUEST_TIMEOUT: Duration = Duration::from_secs(20);
const DOWNLOAD_TIMEOUT: Duration = Duration::from_mins(30);

/// How this build can apply an update, from the OS and the running packaging.
pub(crate) fn current_target(ctx: &egui::Context) -> UpdateMethod {
    let staging = crate::platform::device(ctx).update_staging_dir();
    detect_target(staging)
}

#[cfg(all(target_os = "windows", not(debug_assertions)))]
fn detect_target(_staging: Option<PathBuf>) -> UpdateMethod {
    UpdateMethod::WindowsZip
}

#[cfg(all(target_os = "linux", not(debug_assertions)))]
fn detect_target(_staging: Option<PathBuf>) -> UpdateMethod {
    if !cfg!(target_arch = "x86_64") {
        return UpdateMethod::ReleasePage;
    }

    match std::env::var_os("APPIMAGE") {
        Some(path) if !path.is_empty() => UpdateMethod::AppImage { path: PathBuf::from(path) },
        _ => UpdateMethod::ReleasePage,
    }
}

#[cfg(all(target_os = "android", not(debug_assertions)))]
fn detect_target(staging: Option<PathBuf>) -> UpdateMethod {
    match staging {
        Some(staging_dir) => UpdateMethod::Android { staging_dir },
        None => UpdateMethod::ReleasePage,
    }
}

#[cfg(any(debug_assertions, not(any(target_os = "windows", target_os = "linux", target_os = "android"))))]
fn detect_target(_staging: Option<PathBuf>) -> UpdateMethod {
    UpdateMethod::ReleasePage
}

/// Removes staging folders left by an earlier update or a failed attempt.
pub(crate) fn cleanup_stale() {
    #[cfg(any(target_os = "windows", target_os = "linux"))]
    {
        drop(std::fs::remove_dir_all(updates_root()));
    }
}

fn updates_root() -> PathBuf {
    #[cfg(target_os = "linux")]
    {
        cinebox_core::paths::AppDirs::system()
            .map(|dirs| dirs.data.join("updates"))
            .unwrap_or_else(|_| std::env::temp_dir().join("cinebox-update"))
    }
    #[cfg(not(target_os = "linux"))]
    {
        std::env::temp_dir().join("cinebox-update")
    }
}

/// Downloads `offer`'s asset, checks its SHA-256 and prepares the platform payload.
pub(crate) async fn download(
    net: &NetConfig,
    offer: &UpdateOffer,
    mut on_progress: impl FnMut(u64, Option<u64>),
) -> Result<Payload, UpdateError> {
    let asset =
        offer.asset.as_ref().ok_or_else(|| UpdateError::Other("this release has no downloadable asset".to_owned()))?;
    let expected = resolve_checksum(net, asset).await?;
    let path = download_destination(&offer.method, &offer.version, &asset.name)?;
    drop(tokio::fs::remove_file(&path).await);

    let response =
        send_resilient(net, CONNECT_TIMEOUT, None, |client| client.get(&asset.url).timeout(DOWNLOAD_TIMEOUT))
            .await
            .map_err(|error| UpdateError::Network(error.to_string()))?;

    let status = response.status();
    if !status.is_success() {
        return Err(UpdateError::Http(status.as_u16()));
    }

    let total = response.content_length().or(asset.size);
    let mut file = tokio::fs::File::create(&path).await?;
    let mut hasher = Sha256::new();
    let mut received = 0_u64;
    let mut stream = response.bytes_stream();

    while let Some(chunk) = stream.next().await {
        let chunk = chunk.map_err(|error| UpdateError::Download(error.to_string()))?;
        hasher.update(&chunk);
        file.write_all(&chunk).await?;
        received = received.saturating_add(u64::try_from(chunk.len()).unwrap_or(u64::MAX));
        on_progress(received, total);
    }

    file.flush().await?;
    drop(file);

    let actual = to_hex(&hasher.finalize());
    if actual != expected {
        drop(tokio::fs::remove_file(&path).await);
        return Err(UpdateError::ChecksumMismatch(asset.name.clone()));
    }

    prepare_payload(&offer.method, path).await
}

fn download_destination(method: &UpdateMethod, version: &str, asset_name: &str) -> Result<PathBuf, UpdateError> {
    let dir = match method {
        UpdateMethod::WindowsZip | UpdateMethod::AppImage { .. } => updates_root().join(version),
        UpdateMethod::Android { staging_dir } => staging_dir.clone(),
        UpdateMethod::ReleasePage => {
            return Err(UpdateError::Other("this release has no downloadable asset".to_owned()));
        }
    };

    std::fs::create_dir_all(&dir)?;
    if matches!(method, UpdateMethod::Android { .. }) {
        return Ok(dir.join("cinebox-update.apk"));
    }

    Ok(dir.join(asset_name))
}

async fn resolve_checksum(net: &NetConfig, asset: &ReleaseAsset) -> Result<String, UpdateError> {
    if let Some(digest) = &asset.digest
        && is_sha256_hex(digest)
    {
        return Ok(digest.to_ascii_lowercase());
    }

    let Some(url) = &asset.checksum_url else {
        return Err(UpdateError::NoChecksum(asset.name.clone()));
    };

    let response = send_resilient(net, CONNECT_TIMEOUT, None, |client| client.get(url).timeout(REQUEST_TIMEOUT))
        .await
        .map_err(|error| UpdateError::Network(error.to_string()))?;

    let status = response.status();
    if !status.is_success() {
        return Err(UpdateError::Http(status.as_u16()));
    }

    let text = response.text().await.map_err(|error| UpdateError::Network(error.to_string()))?;
    parse_checksum(&text).ok_or_else(|| UpdateError::Response(format!("no SHA-256 checksum for {}", asset.name)))
}

/// The first token of the first non-empty line of a `sha256sum` file.
pub(crate) fn parse_checksum(text: &str) -> Option<String> {
    let token = text.lines().map(str::trim).find(|line| !line.is_empty())?.split_whitespace().next()?;
    is_sha256_hex(token).then(|| token.to_ascii_lowercase())
}

fn to_hex(bytes: &[u8]) -> String {
    const DIGITS: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for &byte in bytes {
        out.push(char::from(DIGITS[usize::from(byte >> 4)]));
        out.push(char::from(DIGITS[usize::from(byte & 0x0f)]));
    }

    out
}

async fn prepare_payload(method: &UpdateMethod, path: PathBuf) -> Result<Payload, UpdateError> {
    match method {
        UpdateMethod::WindowsZip => prepare_windows_zip(path).await,
        UpdateMethod::AppImage { .. } | UpdateMethod::Android { .. } => Ok(Payload::File { path }),
        UpdateMethod::ReleasePage => Err(UpdateError::Other("no payload for a release page update".to_owned())),
    }
}

#[cfg(target_os = "windows")]
async fn prepare_windows_zip(zip: PathBuf) -> Result<Payload, UpdateError> {
    let extract_dir = zip
        .parent()
        .map(|dir| dir.join("extracted"))
        .ok_or_else(|| UpdateError::Other("the update archive has no folder".to_owned()))?;
    let folder = tokio::task::spawn_blocking(move || windows_helper::extract_zip(&zip, &extract_dir))
        .await
        .map_err(|error| UpdateError::Other(format!("extraction task failed: {error}")))??;

    Ok(Payload::Extracted { folder })
}

#[cfg(not(target_os = "windows"))]
async fn prepare_windows_zip(_zip: PathBuf) -> Result<Payload, UpdateError> {
    Err(UpdateError::Other("Windows updates can be unpacked only on Windows".to_owned()))
}

/// Applies a verified desktop payload. On success the caller closes the window.
pub(crate) fn install_desktop(ready: &ReadyUpdate) -> Result<(), UpdateError> {
    match &ready.offer.method {
        UpdateMethod::WindowsZip => match &ready.payload {
            Payload::Extracted { folder } => spawn_windows_helper(folder),
            Payload::File { .. } => Err(UpdateError::Other("the Windows update was not unpacked".to_owned())),
        },
        UpdateMethod::AppImage { path } => match &ready.payload {
            Payload::File { path: payload } => install_appimage(payload, path),
            Payload::Extracted { .. } => {
                Err(UpdateError::Other("the AppImage update has the wrong payload".to_owned()))
            }
        },
        UpdateMethod::Android { .. } | UpdateMethod::ReleasePage => {
            Err(UpdateError::Other("the desktop updater cannot install this release".to_owned()))
        }
    }
}

#[cfg(target_os = "windows")]
fn spawn_windows_helper(folder: &Path) -> Result<(), UpdateError> {
    windows_helper::spawn(folder)
}

#[cfg(not(target_os = "windows"))]
fn spawn_windows_helper(_folder: &Path) -> Result<(), UpdateError> {
    Err(UpdateError::Other("Windows updates can be installed only on Windows".to_owned()))
}

#[cfg(target_os = "linux")]
fn install_appimage(payload: &Path, target: &Path) -> Result<(), UpdateError> {
    use std::os::unix::fs::PermissionsExt;
    use std::process::{Command, Stdio};

    let parent = target.parent().ok_or_else(|| UpdateError::Other("the AppImage has no folder".to_owned()))?;
    let temp = parent.join(format!(".cinebox-update-{}.tmp", std::process::id()));
    drop(std::fs::remove_file(&temp));

    let result = (|| -> Result<(), UpdateError> {
        if std::fs::rename(payload, &temp).is_err() {
            std::fs::copy(payload, &temp)?;
        }

        let mut permissions = std::fs::metadata(&temp)?.permissions();
        permissions.set_mode(0o755);
        std::fs::set_permissions(&temp, permissions)?;
        std::fs::rename(&temp, target)?;
        Command::new(target)
            .current_dir(parent)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()?;

        Ok(())
    })();

    if result.is_err() {
        drop(std::fs::remove_file(&temp));
    }

    result
}

#[cfg(not(target_os = "linux"))]
fn install_appimage(_payload: &Path, _target: &Path) -> Result<(), UpdateError> {
    Err(UpdateError::Other("AppImage updates can be installed only on Linux".to_owned()))
}

/// Runs as a short-lived copy of Cinebox after the window closes on Windows.
/// Returns `None` when this process was not started as the update helper.
pub(crate) fn run_helper_from_args() -> Option<i32> {
    #[cfg(target_os = "windows")]
    {
        windows_helper::run_from_args()
    }
    #[cfg(not(target_os = "windows"))]
    {
        None
    }
}

#[cfg(target_os = "windows")]
mod windows_helper {
    use std::ffi::OsString;
    use std::fs;
    use std::io;
    use std::os::windows::process::CommandExt;
    use std::path::{Path, PathBuf};
    use std::process::{Command, Stdio};
    use std::time::Duration;

    use tracing::error;
    use windows_sys::Win32::Foundation::{CloseHandle, WAIT_OBJECT_0};
    use windows_sys::Win32::System::Threading::{
        CREATE_NO_WINDOW, INFINITE, OpenProcess, PROCESS_SYNCHRONIZE, WaitForSingleObject,
    };

    use super::{UpdateError, updates_root};

    const HELPER_FLAG: &str = "--apply-update";
    const WAIT_LIMIT: Duration = Duration::from_secs(60);

    /// Unpacks the release zip and returns the folder that holds `cinebox.exe`.
    pub(super) fn extract_zip(zip: &Path, into: &Path) -> Result<PathBuf, UpdateError> {
        drop(fs::remove_dir_all(into));
        fs::create_dir_all(into)?;

        let extracted = run_tar(zip, into).is_ok() && find_cinebox_exe(into).is_some();
        if !extracted {
            drop(fs::remove_dir_all(into));
            fs::create_dir_all(into)?;
            run_expand_archive(zip, into)?;
        }

        find_cinebox_exe(into).ok_or_else(|| UpdateError::Other("the update archive has no cinebox.exe".to_owned()))
    }

    /// Copies this executable to the staging folder and starts it to swap the files once this process exits.
    pub(super) fn spawn(folder: &Path) -> Result<(), UpdateError> {
        let apply_dir = updates_root().join("apply");
        fs::create_dir_all(&apply_dir)?;

        let pid = std::process::id();
        let current = std::env::current_exe()?;
        let target =
            current.parent().ok_or_else(|| UpdateError::Other("Cinebox has no folder".to_owned()))?.to_path_buf();
        let probe = target.join(format!(".cinebox-update-probe-{pid}"));
        fs::write(&probe, [])
            .map_err(|error| UpdateError::Other(format!("the Cinebox folder is not writable: {error}")))?;
        drop(fs::remove_file(&probe));

        let helper = apply_dir.join(format!("cinebox-updater-{pid}.exe"));
        fs::copy(&current, &helper)?;

        Command::new(&helper)
            .arg(HELPER_FLAG)
            .arg(folder)
            .arg(&target)
            .arg(pid.to_string())
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .creation_flags(CREATE_NO_WINDOW)
            .spawn()?;

        Ok(())
    }

    pub(super) fn run_from_args() -> Option<i32> {
        let mut args = std::env::args_os().skip(1);
        let first = args.next()?;
        if first.to_string_lossy() != HELPER_FLAG {
            return None;
        }

        Some(apply_from_args(args).unwrap_or(2))
    }

    fn apply_from_args(mut args: impl Iterator<Item = OsString>) -> Option<i32> {
        let source = PathBuf::from(args.next()?);
        let target = PathBuf::from(args.next()?);
        let pid = args.next()?.to_string_lossy().parse::<u32>().ok()?;
        Some(apply(&source, &target, pid))
    }

    fn apply(source: &Path, target: &Path, parent_pid: u32) -> i32 {
        match run_apply(source, target, parent_pid) {
            Ok(()) => 0,
            Err(message) => {
                error!(%message, "update helper failed");
                let root = updates_root();
                drop(fs::create_dir_all(&root));
                drop(fs::write(root.join("helper-error.txt"), &message));
                1
            }
        }
    }

    fn run_apply(source: &Path, target: &Path, parent_pid: u32) -> Result<(), String> {
        wait_for_exit(parent_pid, WAIT_LIMIT).map_err(|error| format!("waiting for Cinebox to exit: {error}"))?;
        let exe = target.join("cinebox.exe");

        if let Err(error) = replace_files(source, target) {
            // Rollback restored the old files; bring the previous version back
            // instead of leaving the viewer without a running app.
            if let Err(relaunch) = Command::new(&exe)
                .current_dir(target)
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn()
            {
                return Err(format!("replacing files: {error}; starting the previous version: {relaunch}"));
            }

            return Err(format!("replacing files: {error}"));
        }

        Command::new(&exe)
            .current_dir(target)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|error| format!("starting {}: {error}", exe.display()))?;

        Ok(())
    }

    fn find_cinebox_exe(dir: &Path) -> Option<PathBuf> {
        if dir.join("cinebox.exe").is_file() {
            return Some(dir.to_path_buf());
        }

        let entries = fs::read_dir(dir).ok()?;
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir()
                && let Some(found) = find_cinebox_exe(&path)
            {
                return Some(found);
            }
        }

        None
    }

    fn run_tar(zip: &Path, into: &Path) -> io::Result<()> {
        let status = Command::new("tar")
            .args(["-xf"])
            .arg(zip)
            .arg("-C")
            .arg(into)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .creation_flags(CREATE_NO_WINDOW)
            .status()?;

        if status.success() { Ok(()) } else { Err(io::Error::other("tar failed to unpack the update")) }
    }

    fn run_expand_archive(zip: &Path, into: &Path) -> io::Result<()> {
        let script = format!(
            "Expand-Archive -LiteralPath '{}' -DestinationPath '{}' -Force",
            quote_powershell(zip),
            quote_powershell(into)
        );
        let status = Command::new("powershell.exe")
            .args(["-NoLogo", "-NoProfile", "-NonInteractive", "-Command"])
            .arg(&script)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .creation_flags(CREATE_NO_WINDOW)
            .status()?;

        if status.success() { Ok(()) } else { Err(io::Error::other("Expand-Archive failed to unpack the update")) }
    }

    fn quote_powershell(path: &Path) -> String {
        path.to_string_lossy().replace('\'', "''")
    }

    fn replace_files(source: &Path, target: &Path) -> io::Result<()> {
        if !source.join("cinebox.exe").is_file() {
            return Err(io::Error::other("the update has no cinebox.exe"));
        }

        let mut files = Vec::new();
        collect_files(source, source, &mut files)?;

        let mut backups: Vec<(PathBuf, PathBuf)> = Vec::new();
        let mut created: Vec<PathBuf> = Vec::new();

        for relative in &files {
            let from = source.join(relative);
            let to = target.join(relative);
            if let Some(parent) = to.parent() {
                fs::create_dir_all(parent)?;
            }

            let backup = backup_path(&to);
            if to.exists() {
                drop(fs::remove_file(&backup));
                if let Err(error) = fs::rename(&to, &backup) {
                    rollback(&created, &backups);
                    return Err(error);
                }

                backups.push((to.clone(), backup));
            }

            if let Err(error) = fs::copy(&from, &to) {
                rollback(&created, &backups);
                return Err(error);
            }

            created.push(to);
        }

        for (_, backup) in backups {
            drop(fs::remove_file(backup));
        }

        Ok(())
    }

    fn collect_files(root: &Path, dir: &Path, out: &mut Vec<PathBuf>) -> io::Result<()> {
        for entry in fs::read_dir(dir)? {
            let entry = entry?;
            let path = entry.path();
            if path.is_dir() {
                collect_files(root, &path, out)?;
                continue;
            }

            if path.is_file()
                && let Ok(relative) = path.strip_prefix(root)
            {
                out.push(relative.to_path_buf());
            }
        }

        Ok(())
    }

    fn backup_path(path: &Path) -> PathBuf {
        let mut name = path.as_os_str().to_os_string();
        name.push(".old");
        PathBuf::from(name)
    }

    fn rollback(created: &[PathBuf], backups: &[(PathBuf, PathBuf)]) {
        for path in created {
            drop(fs::remove_file(path));
        }

        for (original, backup) in backups.iter().rev() {
            drop(fs::rename(backup, original));
        }
    }

    #[expect(unsafe_code, reason = "wraps Win32 OpenProcess, WaitForSingleObject and CloseHandle behind a safe wait")]
    fn wait_for_exit(pid: u32, timeout: Duration) -> io::Result<()> {
        // SAFETY: pid is the parent's process id; OpenProcess returns a kernel handle or null.
        let handle = unsafe { OpenProcess(PROCESS_SYNCHRONIZE, 0, pid) };
        if handle.is_null() {
            return Ok(());
        }

        let timeout_ms = u32::try_from(timeout.as_millis()).unwrap_or(INFINITE - 1).min(INFINITE - 1);
        // SAFETY: `handle` is a live process handle owned by this function.
        let status = unsafe { WaitForSingleObject(handle, timeout_ms) };
        // SAFETY: `handle` is live and closed exactly once here.
        let _ = unsafe { CloseHandle(handle) };

        if status == WAIT_OBJECT_0 {
            return Ok(());
        }

        Err(io::Error::new(io::ErrorKind::TimedOut, "the app did not exit in time"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn checksum_uses_the_first_token_of_the_first_line() {
        let hex = "A1b2C3d4E5f60718A1b2C3d4E5f60718A1b2C3d4E5f60718A1b2C3d4E5f60718";
        let text = format!("\n  {hex}  cinebox-0.16.0-windows-x64.zip\n");

        assert_eq!(parse_checksum(&text), Some(hex.to_ascii_lowercase()));
        assert_eq!(parse_checksum("not a checksum"), None);
        assert_eq!(parse_checksum(""), None);
    }

    #[test]
    fn hex_encodes_lowercase() {
        assert_eq!(to_hex(&[0x00, 0x0f, 0xa5, 0xff]), "000fa5ff");
    }
}
