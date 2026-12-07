use crate::locale::{localized, tr};
use cpui::Ui;
use semver::Version;
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::fs::File;
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tempfile::NamedTempFile;

mod source;
pub use source::{mirror_prefix, Source};

pub const REPOSITORY: &str = "Autsunset/Quireloft";
const VERSION: &str = env!("CARGO_PKG_VERSION");
const MAX_RELEASE: u64 = 512 * 1024;
const MAX_PACKAGE: u64 = 256 * 1024 * 1024;
const CHECK_INTERVAL: Duration = Duration::from_secs(6 * 60 * 60);
const UPDATE_ERROR_FILE: &str = ".quireloft-update-error";

#[derive(Clone, Copy, PartialEq, Eq)]
enum Delivery {
    WinInstaller,
    WinPortable,
    LinuxPortable,
}

impl Delivery {
    fn detect(executable: &Path) -> Option<Self> {
        let folder = executable.parent()?;
        let marker = std::fs::read_to_string(folder.join(".quireloft-delivery")).ok()?;
        match marker.trim() {
            "windows-installer" if cfg!(all(windows, target_arch = "x86_64")) => {
                Some(Self::WinInstaller)
            }
            "windows-portable" if cfg!(all(windows, target_arch = "x86_64")) => {
                Some(Self::WinPortable)
            }
            "linux-portable" if cfg!(all(target_os = "linux", target_arch = "x86_64")) => {
                Some(Self::LinuxPortable)
            }
            _ => None,
        }
    }

    fn suffix(self) -> &'static str {
        match self {
            Self::WinInstaller => "windows-x64-setup.exe",
            Self::WinPortable => "windows-x64-app.exe",
            Self::LinuxPortable => "linux-x64-app",
        }
    }
}

#[derive(Deserialize)]
struct Release {
    tag_name: String,
    draft: bool,
    prerelease: bool,
    assets: Vec<Asset>,
}

#[derive(Deserialize)]
struct Asset {
    name: String,
    size: u64,
    digest: Option<String>,
}

#[derive(Clone)]
struct Available {
    version: Version,
    url: String,
    length: u64,
    digest: [u8; 32],
}

fn available(
    release: Release,
    current: &Version,
    delivery: Delivery,
) -> Result<Option<Available>, String> {
    let Some(tag) = release.tag_name.strip_prefix('v') else {
        return Err(tr("GitHub 发行标签格式无效。").into());
    };
    let version = Version::parse(tag).map_err(|error| error.to_string())?;
    if release.draft || release.prerelease || !version.pre.is_empty() || version <= *current {
        return Ok(None);
    }
    if release.tag_name != format!("v{version}") || !version.build.is_empty() {
        return Err(tr("GitHub 发行标签格式无效。").into());
    }
    let name = format!("Quireloft-{version}-{}", delivery.suffix());
    let legacy = format!("Quireloft-{version}-native-{}", delivery.suffix());
    let asset = release
        .assets
        .into_iter()
        .filter(|asset| asset.name == name || asset.name == legacy)
        .max_by_key(|asset| asset.name == name)
        .ok_or(tr("该版本缺少当前平台的更新文件。"))?;
    let hex = asset
        .digest
        .as_deref()
        .and_then(|value| value.strip_prefix("sha256:"))
        .ok_or(tr("GitHub 未提供更新文件的 SHA-256。"))?;
    if hex.len() != 64
        || !hex.bytes().all(|byte| byte.is_ascii_hexdigit())
        || !(1..=MAX_PACKAGE).contains(&asset.size)
    {
        return Err(tr("更新文件的大小或 SHA-256 无效。").into());
    }
    let mut digest = [0; 32];
    for (index, byte) in digest.iter_mut().enumerate() {
        *byte = u8::from_str_radix(&hex[index * 2..index * 2 + 2], 16)
            .map_err(|_| tr("GitHub 提供的 SHA-256 无效。"))?;
    }
    Ok(Some(Available {
        version,
        url: format!(
            "https://github.com/{REPOSITORY}/releases/download/{}/{}",
            release.tag_name, asset.name
        ),
        length: asset.size,
        digest,
    }))
}

fn curl() -> Command {
    #[cfg(windows)]
    let mut command = {
        use std::os::windows::process::CommandExt;
        let system = std::env::var_os("SystemRoot").unwrap_or_else(|| "C:\\Windows".into());
        let mut command = Command::new(PathBuf::from(system).join("System32/curl.exe"));
        command.creation_flags(0x0800_0000);
        command
    };
    #[cfg(not(windows))]
    let mut command = Command::new("curl");
    command.args([
        "--disable",
        "--globoff",
        "--fail",
        "--silent",
        "--show-error",
        "--proto",
        "=https",
        "--proto-redir",
        "=https",
        "--connect-timeout",
        "8",
    ]);
    command.stdin(Stdio::null());
    command
}

fn lookup(delivery: Delivery) -> Result<Option<Available>, String> {
    let mut request = curl()
        .args([
            "--max-time",
            "20",
            "--max-filesize",
            &MAX_RELEASE.to_string(),
            "--header",
            "Accept: application/vnd.github+json",
            "--user-agent",
            concat!("Quireloft/", env!("CARGO_PKG_VERSION")),
            &format!("https://api.github.com/repos/{REPOSITORY}/releases/latest"),
        ])
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|error| {
            localized!(
                "无法请求 GitHub · {error}",
                "Could not reach GitHub · {error}",
                "無法請求 GitHub · {error}"
            )
        })?;
    let mut bytes = Vec::new();
    let mut stream = request.stdout.take().expect("piped curl output");
    let read = (&mut stream).take(MAX_RELEASE + 1).read_to_end(&mut bytes);
    drop(stream);
    if read.is_err() || bytes.len() as u64 > MAX_RELEASE {
        let _ = request.kill();
    }
    let status = request.wait().map_err(|error| {
        localized!(
            "无法读取 GitHub 发行信息 · {error}",
            "Could not read GitHub release information · {error}",
            "無法讀取 GitHub 發行信息 · {error}"
        )
    })?;
    if !status.success() || read.is_err() || bytes.len() as u64 > MAX_RELEASE {
        return Err(tr("暂时无法读取 GitHub 发行信息。").into());
    }
    let release = serde_json::from_slice(&bytes).map_err(|error| error.to_string())?;
    available(
        release,
        &Version::parse(VERSION).expect("Cargo package version"),
        delivery,
    )
}

fn update_error_path(executable: &Path) -> PathBuf {
    executable.with_file_name(UPDATE_ERROR_FILE)
}

pub fn take_error() -> Option<String> {
    let executable = std::env::current_exe().ok()?;
    let path = update_error_path(&executable);
    let mut error = String::new();
    File::open(&path)
        .ok()?
        .take(4097)
        .read_to_string(&mut error)
        .ok()?;
    let _ = std::fs::remove_file(path);
    (!error.is_empty() && error.len() <= 4096).then_some(error)
}

fn verify(path: &Path, length: u64, digest: &[u8; 32]) -> Result<(), String> {
    let mut file = File::open(path).map_err(|error| error.to_string())?;
    if file.metadata().map_err(|error| error.to_string())?.len() != length {
        return Err(tr("更新文件大小不匹配。").into());
    }
    let mut hash = Sha256::new();
    let mut stream = (&mut file).take(length + 1);
    let mut buffer = [0; 64 * 1024];
    let mut size = 0;
    loop {
        let read = stream
            .read(&mut buffer)
            .map_err(|error| error.to_string())?;
        if read == 0 {
            break;
        }
        hash.update(&buffer[..read]);
        size += read as u64;
    }
    if size != length || hash.finalize().as_slice() != digest {
        return Err(tr("更新文件的 SHA-256 不匹配。").into());
    }
    Ok(())
}

struct Staged {
    file: NamedTempFile,
    version: Version,
    length: u64,
    digest: [u8; 32],
}

fn download(
    candidate: &Available,
    directory: &Path,
    url: &str,
    cancelled: &AtomicBool,
) -> Result<Staged, String> {
    let mut file = tempfile::Builder::new()
        .prefix(".quireloft-update-")
        .tempfile_in(directory)
        .map_err(|error| {
            localized!(
                "无法写入更新目录，请确认有写入权限 · {error}",
                "Could not write to the update folder. Check your permissions · {error}",
                "無法寫入更新目錄，請確認有寫入權限 · {error}"
            )
        })?;
    let mut request = source::asset_request()
        .args([
            "--max-time",
            "600",
            "--speed-limit",
            "1024",
            "--speed-time",
            "10",
            "--max-filesize",
            &candidate.length.to_string(),
            "--",
            url,
        ])
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|error| {
            localized!(
                "无法下载更新 · {error}",
                "Could not download update · {error}",
                "無法下載更新 · {error}"
            )
        })?;
    let stream = request.stdout.take().expect("piped curl output");
    let mut stream = stream.take(candidate.length + 1);
    let copied = (|| -> io::Result<u64> {
        use std::io::Write;
        let mut buffer = [0; 64 * 1024];
        let mut size = 0;
        while !cancelled.load(Ordering::Relaxed) {
            let read = stream.read(&mut buffer)?;
            if read == 0 {
                return Ok(size);
            }
            file.write_all(&buffer[..read])?;
            size += read as u64;
        }
        Err(io::Error::from(io::ErrorKind::Interrupted))
    })();
    drop(stream);
    if !matches!(copied, Ok(bytes) if bytes == candidate.length) {
        let _ = request.kill();
    }
    let status = request.wait().map_err(|error| {
        localized!(
            "无法下载更新 · {error}",
            "Could not download update · {error}",
            "無法下載更新 · {error}"
        )
    })?;
    if !status.success() || !matches!(copied, Ok(bytes) if bytes == candidate.length) {
        return Err(tr("从所选来源下载更新失败。").into());
    }
    verify(file.path(), candidate.length, &candidate.digest)?;
    file.as_file()
        .sync_all()
        .map_err(|error| error.to_string())?;
    Ok(Staged {
        file,
        version: candidate.version.clone(),
        length: candidate.length,
        digest: candidate.digest,
    })
}

fn download_from_source(
    candidate: &Available,
    directory: &Path,
    source: Source,
    custom: &str,
    cancelled: &AtomicBool,
) -> Result<Staged, String> {
    let mut result = Err(tr("从所选来源下载更新失败。").into());
    for url in source.ranked_urls(&candidate.url, custom)? {
        if cancelled.load(Ordering::Relaxed) {
            break;
        }
        result = download(candidate, directory, &url, cancelled);
        if result.is_ok() {
            break;
        }
    }
    result
}

type Background<T> = Receiver<Result<T, String>>;

fn background<T: Send + 'static>(
    ui: &Ui<'_>,
    work: impl FnOnce() -> Result<T, String> + Send + 'static,
) -> Background<T> {
    let (send, receive) = mpsc::channel();
    let wake = ui.waker();
    std::thread::spawn(move || {
        if send.send(work()).is_ok() {
            wake.wake();
        }
    });
    receive
}

fn ready<T>(task: &Background<T>) -> Option<Result<T, String>> {
    match task.try_recv() {
        Ok(result) => Some(result),
        Err(TryRecvError::Empty) => None,
        Err(TryRecvError::Disconnected) => Some(Err(tr("更新任务已中断。").into())),
    }
}

#[derive(Default)]
enum State {
    #[default]
    Start,
    Checking(Background<Option<Available>>, bool),
    Current,
    UpToDate,
    Offered(Available),
    Downloading {
        task: Background<Staged>,
        candidate: Available,
        cancelled: Arc<AtomicBool>,
        automatic: bool,
    },
    Ready(Staged),
    Failed(String, Option<Available>),
}

#[derive(Default)]
pub struct Updater {
    delivery: Option<Delivery>,
    executable: PathBuf,
    state: State,
    next_check: Duration,
}

impl Updater {
    pub fn detect() -> Self {
        let executable = std::env::current_exe().unwrap_or_default();
        Self {
            delivery: Delivery::detect(&executable),
            executable,
            ..Self::default()
        }
    }

    pub fn supported(&self) -> bool {
        self.delivery.is_some()
    }

    pub fn available(&self) -> bool {
        matches!(self.state, State::Offered(_) | State::Ready(_))
    }

    pub fn needs_attention(&self) -> bool {
        self.available() || matches!(self.state, State::Failed(..))
    }

    pub fn receive(&mut self, ui: &Ui<'_>) {
        self.state = match std::mem::take(&mut self.state) {
            State::Checking(task, manual) => match ready(&task) {
                Some(Ok(Some(candidate))) => State::Offered(candidate),
                Some(Ok(None)) if manual => State::UpToDate,
                Some(Err(error)) if manual => State::Failed(error, None),
                Some(Ok(None) | Err(_)) => State::Current,
                None => State::Checking(task, manual),
            },
            State::Downloading {
                task,
                candidate,
                cancelled,
                automatic,
            } => match ready(&task) {
                Some(Ok(staged)) => State::Ready(staged),
                Some(Err(error)) => {
                    self.next_check = ui.elapsed() + CHECK_INTERVAL;
                    State::Failed(error, Some(candidate))
                }
                None => State::Downloading {
                    task,
                    candidate,
                    cancelled,
                    automatic,
                },
            },
            state => state,
        };
    }

    pub fn poll(&mut self, ui: &mut Ui<'_>, automatic: bool, source: Source, custom: &str) {
        let Some(delivery) = self.delivery else {
            return;
        };
        self.state = match std::mem::take(&mut self.state) {
            State::Checking(_, false) if !automatic => State::Current,
            State::Downloading {
                candidate,
                cancelled,
                automatic: true,
                ..
            } if !automatic => {
                cancelled.store(true, Ordering::Relaxed);
                State::Offered(candidate)
            }
            state => state,
        };
        match self.state {
            State::Start if automatic => {
                self.check(ui, false, delivery);
                ui.request_repaint();
            }
            State::Offered(_) if automatic => {
                self.start_download(ui, true, source, custom);
                ui.request_repaint();
            }
            State::Current | State::UpToDate | State::Failed(..) if automatic => {
                let delay = self.next_check.saturating_sub(ui.elapsed());
                if delay.is_zero() {
                    self.check(ui, false, delivery);
                    ui.request_repaint();
                } else {
                    ui.request_repaint_after(delay);
                }
            }
            _ => {}
        }
    }

    pub fn source_changed(&mut self) {
        match std::mem::take(&mut self.state) {
            State::Downloading {
                candidate,
                cancelled,
                ..
            } => {
                cancelled.store(true, Ordering::Relaxed);
                self.state = State::Offered(candidate);
            }
            State::Failed(_, Some(candidate)) => self.state = State::Offered(candidate),
            state => self.state = state,
        }
    }

    fn start_download(&mut self, ui: &Ui<'_>, automatic: bool, source: Source, custom: &str) {
        let candidate = match std::mem::take(&mut self.state) {
            State::Offered(candidate) | State::Failed(_, Some(candidate)) => candidate,
            state => {
                self.state = state;
                return;
            }
        };
        let directory = self
            .executable
            .parent()
            .expect("delivery directory")
            .to_path_buf();
        let requested = candidate.clone();
        let custom = custom.to_owned();
        let cancelled = Arc::new(AtomicBool::new(false));
        let cancel = Arc::clone(&cancelled);
        let task = background(ui, move || {
            download_from_source(&requested, &directory, source, &custom, &cancel)
        });
        self.state = State::Downloading {
            task,
            candidate,
            cancelled,
            automatic,
        };
    }

    pub fn show(
        &mut self,
        ui: &mut Ui<'_>,
        automatic: bool,
        source: Source,
        custom: &str,
    ) -> Option<Pending> {
        let Some(delivery) = self.delivery else {
            ui.text(tr("当前构建未启用应用内更新。")).muted();
            return None;
        };
        match &self.state {
            State::Offered(candidate) => {
                if ui
                    .button(localized!(
                        "下载更新 {}",
                        "Download update {}",
                        "下載更新 {}",
                        candidate.version
                    ))
                    .outline()
                    .clicked()
                {
                    self.start_download(ui, false, source, custom);
                }
            }
            State::Downloading { candidate, .. } => {
                let version = &candidate.version;
                ui.text(localized!(
                    "正在下载 {version}",
                    "Downloading {version}",
                    "正在下載 {version}"
                ))
                .muted();
            }
            State::Ready(staged) => {
                let version = &staged.version;
                if ui
                    .button(localized!(
                        "重启更新 {version}",
                        "Restart to update to {version}",
                        "重新啟動以更新至 {version}"
                    ))
                    .outline()
                    .clicked()
                {
                    return self.take_ready();
                }
                if automatic {
                    ui.text(tr("也可在退出时安装。")).text_sm().muted();
                }
            }
            State::Failed(error, candidate) => {
                ui.text(error).muted();
                if ui.button(tr("重试更新")).ghost().clicked() {
                    if candidate.is_some() {
                        self.start_download(ui, false, source, custom);
                    } else {
                        self.check(ui, true, delivery);
                    }
                }
            }
            State::Start | State::Current | State::UpToDate => {
                if matches!(self.state, State::UpToDate) {
                    ui.text(localized!(
                        "已是最新版 {VERSION}",
                        "Up to date · {VERSION}",
                        "已是最新版 {VERSION}"
                    ))
                    .muted();
                }
                if ui.button(tr("检查更新")).ghost().clicked() {
                    self.check(ui, true, delivery);
                }
            }
            State::Checking(..) => {
                ui.text(tr("正在检查更新…")).muted();
            }
        }
        None
    }

    fn check(&mut self, ui: &Ui<'_>, manual: bool, delivery: Delivery) {
        self.next_check = ui.elapsed() + CHECK_INTERVAL;
        self.state = State::Checking(background(ui, move || lookup(delivery)), manual);
    }

    fn take_ready(&mut self) -> Option<Pending> {
        let delivery = self.delivery?;
        match std::mem::take(&mut self.state) {
            State::Ready(staged) => Some(Pending {
                delivery,
                executable: self.executable.clone(),
                staged,
                relaunch: true,
            }),
            state => {
                self.state = state;
                None
            }
        }
    }

    pub fn take_for_exit(&mut self) -> Option<Pending> {
        if let State::Downloading { task, .. } = &self.state {
            if let Some(Ok(staged)) = ready(task) {
                self.state = State::Ready(staged);
            }
        }
        self.take_ready().map(Pending::on_exit)
    }

    pub fn restore(&mut self, pending: Pending) {
        self.state = State::Ready(pending.staged);
    }

    pub fn report(&mut self, error: String) {
        self.next_check = CHECK_INTERVAL;
        self.state = State::Failed(
            localized!(
                "更新失败 · {error}",
                "Update failed · {error}",
                "更新失敗 · {error}"
            ),
            None,
        );
    }
}

pub struct Pending {
    delivery: Delivery,
    executable: PathBuf,
    staged: Staged,
    relaunch: bool,
}

pub type Restart = Arc<Mutex<Option<Pending>>>;

pub fn restart_after_exit(restart: Restart) {
    let pending = restart.lock().ok().and_then(|mut pending| pending.take());
    if let Some(pending) = pending {
        let executable = pending.executable.clone();
        let mut launch = Command::new(&executable);
        let relaunch = pending.relaunch;
        match pending.apply() {
            Err(error) if relaunch => {
                let _ = launch.env("QUIRELOFT_UPDATE_ERROR", error).spawn();
            }
            Err(error) => {
                let _ = std::fs::write(update_error_path(&executable), error);
            }
            Ok(()) if relaunch && !cfg!(windows) => {
                let _ = launch.spawn();
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn release(tag: &str, delivery: Delivery, digest: Option<String>) -> Release {
        Release {
            tag_name: tag.into(),
            draft: false,
            prerelease: false,
            assets: vec![Asset {
                name: format!("Quireloft-{}-native-{}", &tag[1..], delivery.suffix()),
                size: 3,
                digest,
            }],
        }
    }

    #[test]
    fn stable_release_uses_only_the_asset_for_this_delivery() {
        let checksum = Some(format!("sha256:{}", "a3".repeat(32)));
        let current = Version::parse("0.1.9").unwrap();
        let release = release("v0.1.16", Delivery::WinInstaller, checksum);
        let update = available(release, &current, Delivery::WinInstaller)
            .unwrap()
            .unwrap();
        assert_eq!(update.version, Version::parse("0.1.16").unwrap());
        assert_eq!(update.digest, [0xa3; 32]);
        assert_eq!(
            update.url,
            "https://github.com/Autsunset/Quireloft/releases/download/v0.1.16/Quireloft-0.1.16-native-windows-x64-setup.exe"
        );
        assert!(available(
            self::release("v0.1.16", Delivery::WinInstaller, None),
            &current,
            Delivery::WinPortable
        )
        .is_err());
        assert!(available(
            self::release("v0.1.16", Delivery::WinInstaller, None),
            &current,
            Delivery::WinInstaller
        )
        .is_err());
    }

    #[test]
    fn prefers_the_quireloft_asset_over_the_legacy_name() {
        let hash = Some(format!("sha256:{}", "cb".repeat(32)));
        let mut release = release("v0.1.26", Delivery::WinInstaller, hash.clone());
        release.assets.push(Asset {
            name: "Quireloft-0.1.26-windows-x64-setup.exe".into(),
            size: 5,
            digest: hash,
        });
        let update = available(
            release,
            &Version::parse("0.1.25").unwrap(),
            Delivery::WinInstaller,
        )
        .unwrap()
        .unwrap();
        assert_eq!(update.length, 5);
        assert!(update
            .url
            .ends_with("/Quireloft-0.1.26-windows-x64-setup.exe"));
    }

    #[test]
    fn ignores_downgrades_and_prereleases_and_rejects_invalid_digest() {
        let current = Version::parse("0.1.16").unwrap();
        for version in ["v0.1.9", "v0.1.16", "v0.1.17-rc.1"] {
            assert!(available(
                release(version, Delivery::LinuxPortable, None),
                &current,
                Delivery::LinuxPortable
            )
            .unwrap()
            .is_none());
        }
        assert!(available(
            release("v0.1.17", Delivery::LinuxPortable, Some("sha256:00".into())),
            &current,
            Delivery::LinuxPortable
        )
        .is_err());
    }

    #[test]
    fn compares_downloaded_size_and_digest() {
        use std::io::Write;
        let mut file = NamedTempFile::new().unwrap();
        file.write_all(b"app").unwrap();
        let digest: [u8; 32] = Sha256::digest(b"app").into();
        assert!(verify(file.path(), 3, &digest).is_ok());
        assert!(verify(file.path(), 2, &digest).is_err());
        assert!(verify(file.path(), 3, &[0; 32]).is_err());
    }

    #[test]
    fn disabling_auto_update_cancels_auto_downloads_but_keeps_manual_downloads() {
        struct App(Updater);
        impl cpui::App for App {
            fn ui(&mut self, ui: &mut Ui<'_>) {
                self.0.poll(ui, false, Source::Auto, "");
            }
        }

        let mut surface = cpui::Offscreen::new(200.0, 100.0, 1.0).unwrap();
        let mut context = cpui::Context::new(cpui::Theme::light());
        for automatic in [true, false] {
            let (_send, task) = mpsc::channel();
            let cancelled = Arc::new(AtomicBool::new(false));
            let mut app = App(Updater {
                delivery: Some(Delivery::LinuxPortable),
                state: State::Downloading {
                    task,
                    candidate: Available {
                        version: Version::new(1, 0, 0),
                        url: String::new(),
                        length: 3,
                        digest: [0; 32],
                    },
                    cancelled: Arc::clone(&cancelled),
                    automatic,
                },
                ..Updater::default()
            });
            context.frame(&mut surface, &mut app);
            assert_eq!(cancelled.load(Ordering::Relaxed), automatic);
            assert_eq!(matches!(app.0.state, State::Offered(_)), automatic);
            assert_eq!(matches!(app.0.state, State::Downloading { .. }), !automatic);
        }
    }

    #[test]
    fn normal_exit_can_install_a_download_completed_since_the_last_frame() {
        let (send, task) = mpsc::channel();
        let candidate = Available {
            version: Version::new(1, 0, 0),
            url: String::new(),
            length: 3,
            digest: [0; 32],
        };
        let mut updater = Updater {
            delivery: Some(Delivery::LinuxPortable),
            state: State::Downloading {
                task,
                candidate: candidate.clone(),
                cancelled: Arc::new(AtomicBool::new(false)),
                automatic: true,
            },
            ..Updater::default()
        };
        assert!(updater.take_for_exit().is_none());
        send.send(Ok(Staged {
            file: NamedTempFile::new().unwrap(),
            version: candidate.version,
            length: candidate.length,
            digest: candidate.digest,
        }))
        .unwrap();
        assert!(!updater.take_for_exit().unwrap().relaunch);
        assert!(updater.take_for_exit().is_none());
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn installs_verified_binary_and_preserves_executable_mode() {
        use std::os::unix::fs::PermissionsExt;
        let directory = tempfile::tempdir().unwrap();
        let executable = directory.path().join("quireloft-native");
        std::fs::write(&executable, b"old").unwrap();
        std::fs::set_permissions(&executable, std::fs::Permissions::from_mode(0o755)).unwrap();

        for valid in [false, true] {
            let file = NamedTempFile::new_in(directory.path()).unwrap();
            std::fs::write(file.path(), b"new").unwrap();
            let update = Pending {
                delivery: Delivery::LinuxPortable,
                executable: executable.clone(),
                relaunch: true,
                staged: Staged {
                    file,
                    length: 3,
                    digest: if valid {
                        Sha256::digest(b"new").into()
                    } else {
                        [0; 32]
                    },
                    version: Version::parse("0.1.17").unwrap(),
                },
            };
            assert_eq!(update.apply().is_ok(), valid);
            assert_eq!(
                std::fs::read(&executable).unwrap(),
                if valid { b"new" } else { b"old" }
            );
            assert_eq!(
                std::fs::metadata(&executable).unwrap().permissions().mode() & 0o777,
                0o755
            );
        }
    }
}

impl Pending {
    fn on_exit(mut self) -> Self {
        self.relaunch = false;
        self
    }

    #[cfg(not(windows))]
    fn apply(self) -> Result<(), String> {
        verify(
            self.staged.file.path(),
            self.staged.length,
            &self.staged.digest,
        )?;
        debug_assert!(self.delivery == Delivery::LinuxPortable);
        self.staged
            .file
            .as_file()
            .set_permissions(
                std::fs::metadata(&self.executable)
                    .map_err(|error| error.to_string())?
                    .permissions(),
            )
            .map_err(|error| error.to_string())?;
        self.staged
            .file
            .persist(&self.executable)
            .map_err(|error| error.to_string())?;
        Ok(())
    }

    #[cfg(windows)]
    fn apply(self) -> Result<(), String> {
        use std::os::windows::process::CommandExt;
        const WORKER: &str = include_str!("update-windows.ps1");
        let (file, path) = self.staged.file.keep().map_err(|error| error.to_string())?;
        drop(file);
        let digest = self
            .staged
            .digest
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect::<String>();
        let system = std::env::var_os("SystemRoot").unwrap_or_else(|| "C:\\Windows".into());
        let result = Command::new(
            PathBuf::from(system).join("System32/WindowsPowerShell/v1.0/powershell.exe"),
        )
        .creation_flags(0x0800_0000)
        .args([
            "-NoLogo",
            "-NoProfile",
            "-NonInteractive",
            "-Command",
            WORKER,
        ])
        .env("QUIRELOFT_OLD_PROCESS", std::process::id().to_string())
        .env("QUIRELOFT_UPDATE_STAGE", &path)
        .env("QUIRELOFT_UPDATE_TARGET", &self.executable)
        .env("QUIRELOFT_UPDATE_SIZE", self.staged.length.to_string())
        .env("QUIRELOFT_UPDATE_DIGEST", digest)
        .env(
            "QUIRELOFT_UPDATE_RELAUNCH",
            if self.relaunch { "1" } else { "0" },
        )
        .env(
            "QUIRELOFT_UPDATE_ERROR_FILE",
            update_error_path(&self.executable),
        )
        .env(
            "QUIRELOFT_UPDATE_INSTALLER",
            if self.delivery == Delivery::WinInstaller {
                "1"
            } else {
                "0"
            },
        )
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|error| error.to_string());
        if result.is_err() {
            let _ = std::fs::remove_file(path);
        }
        result.map(|_| ())
    }
}
