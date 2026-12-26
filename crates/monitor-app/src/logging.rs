use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};
use tracing_subscriber::fmt::MakeWriter;

const MAX_LOG_BYTES: u64 = 2 * 1024 * 1024;
const MAX_ROTATED_FILES: usize = 2;

struct RotatingState {
    path: PathBuf,
    file: Option<File>,
    bytes_written: u64,
    max_bytes: u64,
    max_backups: usize,
}

impl RotatingState {
    fn open(path: PathBuf, max_bytes: u64, max_backups: usize) -> io::Result<Self> {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        let file = OpenOptions::new().create(true).append(true).open(&path)?;
        let bytes_written = file.metadata().map(|m| m.len()).unwrap_or(0);
        Ok(Self {
            path,
            file: Some(file),
            bytes_written,
            max_bytes: max_bytes.max(1024),
            max_backups,
        })
    }

    fn rotate_if_needed(&mut self, incoming: usize) {
        if self.bytes_written.saturating_add(incoming as u64) <= self.max_bytes {
            return;
        }
        let _ = self.file.take();
        for idx in (1..=self.max_backups).rev() {
            let dst = backup_path(&self.path, idx);
            if idx == self.max_backups {
                let _ = fs::remove_file(&dst);
            }
            if idx == 1 {
                if self.path.exists() {
                    let _ = fs::rename(&self.path, &dst);
                }
            } else {
                let src = backup_path(&self.path, idx - 1);
                if src.exists() {
                    let _ = fs::rename(&src, &dst);
                }
            }
        }
        if let Ok(file) = OpenOptions::new().create(true).write(true).truncate(true).open(&self.path)
        {
            self.file = Some(file);
            self.bytes_written = 0;
        }
    }

    fn write_bytes(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.rotate_if_needed(buf.len());
        if let Some(file) = self.file.as_mut() {
            let written = file.write(buf)?;
            self.bytes_written = self.bytes_written.saturating_add(written as u64);
            Ok(written)
        } else {
            Ok(buf.len())
        }
    }

    fn flush_file(&mut self) -> io::Result<()> {
        if let Some(file) = self.file.as_mut() {
            file.flush()?;
        }
        Ok(())
    }
}

fn backup_path(base: &Path, idx: usize) -> PathBuf {
    let stem = base
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("sansihud");
    let ext = base.extension().and_then(|s| s.to_str()).unwrap_or("log");
    base.with_file_name(format!("{stem}.{idx}.{ext}"))
}

#[derive(Clone)]
struct RotatingLogWriterFactory {
    state: Arc<Mutex<RotatingState>>,
    mirror_stderr: bool,
}

struct RotatingLogGuard {
    state: Arc<Mutex<RotatingState>>,
    mirror_stderr: bool,
}

impl Write for RotatingLogGuard {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        if self.mirror_stderr {
            let _ = io::stderr().write_all(buf);
        }
        if let Ok(mut st) = self.state.lock() {
            let _ = st.write_bytes(buf);
        }
        Ok(buf.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        if self.mirror_stderr {
            let _ = io::stderr().flush();
        }
        if let Ok(mut st) = self.state.lock() {
            let _ = st.flush_file();
        }
        Ok(())
    }
}

impl<'a> MakeWriter<'a> for RotatingLogWriterFactory {
    type Writer = RotatingLogGuard;

    fn make_writer(&'a self) -> Self::Writer {
        RotatingLogGuard {
            state: Arc::clone(&self.state),
            mirror_stderr: self.mirror_stderr,
        }
    }
}

pub fn default_log_path() -> PathBuf {
    if let Ok(local) = std::env::var("LOCALAPPDATA") {
        PathBuf::from(local)
            .join("SansiHUD")
            .join("logs")
            .join("sansihud.log")
    } else {
        PathBuf::from("logs").join("sansihud.log")
    }
}

/// Inicializa logs rotativos en `%LOCALAPPDATA%\SansiHUD\logs\sansihud.log` y un hook de pánico
/// que vuelca el error a disco antes de abortar (compatible con `panic = "abort"` en release).
pub fn init_logging(headless: bool) -> Option<PathBuf> {
    let log_path = default_log_path();
    let mirror_stderr = cfg!(debug_assertions) || headless;

    let env_filter = tracing_subscriber::EnvFilter::try_from_default_env()
        .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info"));

    match RotatingState::open(log_path.clone(), MAX_LOG_BYTES, MAX_ROTATED_FILES) {
        Ok(state) => {
            let shared = Arc::new(Mutex::new(state));
            let factory = RotatingLogWriterFactory {
                state: Arc::clone(&shared),
                mirror_stderr,
            };
            let _ = tracing_subscriber::fmt()
                .with_env_filter(env_filter)
                .with_ansi(false)
                .with_writer(factory)
                .compact()
                .try_init();
            install_panic_hook(Some(shared), log_path.clone(), headless);
            Some(log_path)
        }
        Err(_) => {
            let _ = tracing_subscriber::fmt()
                .with_env_filter(env_filter)
                .compact()
                .try_init();
            install_panic_hook(None, log_path, headless);
            None
        }
    }
}

fn install_panic_hook(
    shared: Option<Arc<Mutex<RotatingState>>>,
    log_path: PathBuf,
    headless: bool,
) {
    let prev = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let ts = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        let msg = format!("[PANIC ts={ts}] {info}\n");
        if let Some(state) = &shared {
            if let Ok(mut st) = state.lock() {
                let _ = st.write_bytes(msg.as_bytes());
                let _ = st.flush_file();
            }
        } else {
            let _ = OpenOptions::new()
                .create(true)
                .append(true)
                .open(&log_path)
                .and_then(|mut f| {
                    f.write_all(msg.as_bytes())?;
                    f.flush()
                });
        }
        prev(info);
        if !headless && !cfg!(test) {
            let body = format!(
                "SansiHUD encontró un error inesperado y debe cerrarse.\n\n\
                 Detalle: {info}\n\n\
                 Puedes revisar el registro en:\n{}",
                log_path.display()
            );
            crate::tray::show_error_message("SansiHUD — Error inesperado", &body);
        }
    }));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rotates_log_files_when_max_size_is_exceeded() {
        let dir = std::env::temp_dir().join(format!(
            "sansihud-log-test-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let log_path = dir.join("sansihud.log");
        let mut st = RotatingState::open(log_path.clone(), 1024, 2).unwrap();
        let chunk = vec![b'A'; 600];

        st.write_bytes(&chunk).unwrap();
        st.write_bytes(&chunk).unwrap(); // Fuerza rotación -> .1.log
        st.write_bytes(&chunk).unwrap(); // Fuerza segunda rotación -> .2.log
        st.flush_file().unwrap();

        assert!(log_path.exists());
        assert!(backup_path(&log_path, 1).exists());
        assert!(backup_path(&log_path, 2).exists());
        assert!(!backup_path(&log_path, 3).exists());

        let _ = fs::remove_dir_all(&dir);
    }
}
