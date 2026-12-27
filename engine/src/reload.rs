//! Text projects are small. Reopening the path also sees atomic saves, and
//! comparing contents catches edits that preserve both size and timestamp.
use crate::i18n::tr;
use std::{
    fs::File,
    io::{self, Read},
    path::{Path, PathBuf},
    sync::{Arc, Mutex, mpsc},
    thread::{self, JoinHandle},
    time::Duration,
};

const INTERVAL: Duration = Duration::from_millis(100);
const MAX_BYTES: u64 = 4 * 1024 * 1024;
type Update = Result<String, String>;

fn too_large() -> &'static str {
    tr("工程文件超过 4 MiB", "Project file exceeds 4 MiB")
}

enum Control {
    Saved(String),
    Reset,
    Stop,
}

pub struct Watcher {
    latest: Arc<Mutex<Option<Update>>>,
    control: mpsc::Sender<Control>,
    worker: Option<JoinHandle<()>>,
}

impl Watcher {
    pub fn start(path: PathBuf) -> Self {
        let latest = Arc::new(Mutex::new(None));
        let inbox = Arc::clone(&latest);
        let (control, commands) = mpsc::channel();
        let worker = thread::spawn(move || {
            let mut sample = Ok(String::new());
            let mut published = None;
            let mut candidate = None;
            loop {
                sample = read_text(&path, sample.unwrap_or_default());
                // Both successes and errors must survive a second observation.
                // A short-lived missing file during a rename is invisible.
                if published.as_ref() == Some(&sample) {
                    candidate = None;
                } else if candidate.as_ref() == Some(&sample) {
                    published = candidate.take();
                    let update = sample.clone();
                    *inbox.lock().unwrap() = Some(update);
                } else {
                    candidate = Some(sample.clone());
                }
                match commands.recv_timeout(INTERVAL) {
                    Ok(Control::Saved(source)) => {
                        published = Some(Ok(source));
                        candidate = None;
                    }
                    Ok(Control::Reset) => {
                        published = None;
                        candidate = None;
                    }
                    Err(mpsc::RecvTimeoutError::Timeout) => (),
                    _ => break,
                }
            }
        });
        Self {
            latest,
            control,
            worker: Some(worker),
        }
    }

    /// Take only the newest stable result. No disk access on the UI thread.
    pub fn poll(&self) -> Option<Result<String, String>> {
        self.latest.try_lock().ok()?.take()
    }

    // A text editor may immediately restore the pre-save bytes between two polls.
    pub fn saved(&self, source: &str) {
        let _ = self.control.send(Control::Saved(source.into()));
    }

    pub fn reset(&self) {
        let _ = self.control.send(Control::Reset);
    }
}

impl Drop for Watcher {
    fn drop(&mut self) {
        let _ = self.control.send(Control::Stop);
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

pub(crate) fn read_text(path: &Path, mut text: String) -> Update {
    text.clear(); // Keep the allocation across unchanged polls.
    let file = File::open(path).map_err(|e| {
        format!(
            "{} ({e})",
            tr("无法打开工程文件", "Could not open project file")
        )
    })?;
    let metadata = file.metadata().map_err(|e| {
        format!(
            "{} ({e})",
            tr("无法读取文件信息", "Could not read file metadata")
        )
    })?;
    if !metadata.is_file() {
        return Err(tr(
            "请指定普通文件",
            "The project path must point to a regular file",
        )
        .into());
    }
    if metadata.len() > MAX_BYTES {
        return Err(too_large().into());
    }
    // A writer can grow the file after metadata() returns.
    file.take(MAX_BYTES + 1)
        .read_to_string(&mut text)
        .map_err(|e| {
            if e.kind() == io::ErrorKind::InvalidData {
                tr(
                    "工程文件应为 UTF-8 文本",
                    "Project file must contain valid UTF-8 text",
                )
                .to_string()
            } else {
                format!(
                    "{} ({e})",
                    tr("无法读取工程文件", "Could not read project file")
                )
            }
        })?;
    if text.len() as u64 > MAX_BYTES {
        return Err(too_large().into());
    }
    if text.starts_with('\u{feff}') {
        text.remove(0);
    }
    Ok(text)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{env, fs, process, time::Instant};

    fn wait(watcher: &Watcher) -> Update {
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            if let Some(update) = watcher.poll() {
                return update;
            }
            assert!(Instant::now() < deadline, "no stable update arrived");
            thread::sleep(Duration::from_millis(10));
        }
    }

    #[test]
    fn observes_rewrites_replacement_and_recovery() {
        let dir = env::temp_dir().join(format!("velto-watch-{}", process::id()));
        fs::create_dir(&dir).unwrap();
        let file = dir.join("demo.txt");
        let tmp = dir.join("new.txt");
        fs::write(&file, "\u{feff}tempo 110").unwrap();
        let modified = fs::metadata(&file).unwrap().modified().unwrap();
        let watcher = Watcher::start(file.clone());
        assert_eq!(wait(&watcher).unwrap(), "tempo 110");
        fs::write(&file, "\u{feff}tempo 120").unwrap();
        File::options()
            .write(true)
            .open(&file)
            .unwrap()
            .set_modified(modified)
            .unwrap();
        assert_eq!(wait(&watcher).unwrap(), "tempo 120");

        fs::write(&tmp, "tempo 130").unwrap();
        fs::rename(&tmp, &file).unwrap();
        assert_eq!(wait(&watcher).unwrap(), "tempo 130");
        fs::remove_file(&file).unwrap();
        assert!(wait(&watcher).is_err());
        fs::write(&file, [0xff]).unwrap();
        assert!(wait(&watcher).unwrap_err().contains("UTF-8"));
        File::create(&file).unwrap().set_len(MAX_BYTES + 1).unwrap();
        assert_eq!(wait(&watcher).unwrap_err(), too_large());
        fs::write(&file, "tempo 130").unwrap();
        assert_eq!(wait(&watcher).unwrap(), "tempo 130");
        thread::sleep(INTERVAL * 3);
        assert!(watcher.poll().is_none());
        drop(watcher);
        fs::remove_file(&file).unwrap();
        fs::remove_dir(dir).unwrap();
    }
}
