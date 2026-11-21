//! Kyubi's own output while it runs as a service, in size-limited files.
//!
//! `kyubi.log` takes new output; when the next write would pass `file_bytes` it becomes
//! `kyubi.log.1`, the older ones move up by one and the oldest past `files` is removed, so the
//! folder never holds more than `files` files of about `file_bytes` each.

use std::fs::{File, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use super::Logs;

/// Size-limited log files in one folder.
pub struct RotatingLog {
    folder: PathBuf,
    name: String,
    file_bytes: u64,
    files: usize,
    current: File,
    written: u64,
}

impl RotatingLog {
    /// Open (or create) the log in `folder`, continuing the current file.
    ///
    /// # Errors
    /// The folder cannot be created or the file cannot be opened.
    pub fn open(folder: &Path, settings: &Logs) -> io::Result<Self> {
        std::fs::create_dir_all(folder)?;
        let path = folder.join(&settings.file_name);
        let current = OpenOptions::new().create(true).append(true).open(&path)?;
        let written = current.metadata()?.len();
        Ok(Self {
            folder: folder.to_owned(),
            name: settings.file_name.clone(),
            file_bytes: settings.file_bytes,
            files: settings.files,
            current,
            written,
        })
    }

    fn numbered(&self, number: usize) -> PathBuf {
        if number == 0 {
            self.folder.join(&self.name)
        } else {
            self.folder.join(format!("{}.{number}", self.name))
        }
    }

    fn rotate(&mut self) -> io::Result<()> {
        self.current.flush()?;
        let oldest = self.numbered(self.files - 1);
        if oldest.exists() {
            std::fs::remove_file(oldest)?;
        }
        for number in (0..self.files - 1).rev() {
            let from = self.numbered(number);
            if from.exists() {
                std::fs::rename(&from, self.numbered(number + 1))?;
            }
        }
        self.current = OpenOptions::new()
            .create(true)
            .write(true)
            .truncate(true)
            .open(self.numbered(0))?;
        self.written = 0;
        Ok(())
    }

    /// Write one line of the host's own (start, stop, failure), with a newline.
    ///
    /// # Errors
    /// The file cannot be written.
    pub fn line(&mut self, text: &str) -> io::Result<()> {
        self.write_all(format!("kyubi service: {text}\n").as_bytes())?;
        self.flush()
    }
}

impl Write for RotatingLog {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        let room = self.file_bytes.saturating_sub(self.written);
        if self.written > 0 && buf.len() as u64 > room {
            self.rotate()?;
        }
        // A single write is never larger than one file: the rest goes to the next one.
        let take = buf
            .len()
            .min(usize::try_from(self.file_bytes).unwrap_or(usize::MAX));
        let written = self.current.write(&buf[..take])?;
        self.written += written as u64;
        Ok(written)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.current.flush()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn settings(file_bytes: u64, files: usize) -> Logs {
        Logs {
            file_name: "kyubi.log".into(),
            file_bytes,
            files,
        }
    }

    fn sizes(folder: &Path) -> Vec<(String, u64)> {
        let mut found: Vec<_> = std::fs::read_dir(folder)
            .unwrap()
            .map(|entry| {
                let entry = entry.unwrap();
                (
                    entry.file_name().into_string().unwrap(),
                    entry.metadata().unwrap().len(),
                )
            })
            .collect();
        found.sort();
        found
    }

    #[test]
    fn a_month_of_output_stays_within_the_files_and_bytes_set() {
        let folder = tempfile::tempdir().unwrap();
        let mut log = RotatingLog::open(folder.path(), &settings(1000, 3)).unwrap();
        for line in 0..10_000 {
            writeln!(log, "reading {line:06} sealed").unwrap();
        }
        log.flush().unwrap();
        let found = sizes(folder.path());
        assert_eq!(
            found
                .iter()
                .map(|(name, _)| name.as_str())
                .collect::<Vec<_>>(),
            ["kyubi.log", "kyubi.log.1", "kyubi.log.2"]
        );
        assert!(found.iter().all(|(_, bytes)| *bytes <= 1000), "{found:?}");
        // The newest output is in the current file, whole lines in order.
        let newest = std::fs::read_to_string(folder.path().join("kyubi.log")).unwrap();
        assert!(newest.ends_with("reading 009999 sealed\n"), "{newest}");
    }

    #[test]
    fn a_write_larger_than_a_file_is_split_never_grows_one_file() {
        let folder = tempfile::tempdir().unwrap();
        let mut log = RotatingLog::open(folder.path(), &settings(100, 2)).unwrap();
        log.write_all(&[b'x'; 250]).unwrap();
        log.flush().unwrap();
        let found = sizes(folder.path());
        assert!(found.iter().all(|(_, bytes)| *bytes <= 100), "{found:?}");
        assert!(found.len() <= 2, "{found:?}");
    }

    #[test]
    fn reopening_continues_the_current_file_and_its_limit() {
        let folder = tempfile::tempdir().unwrap();
        {
            let mut log = RotatingLog::open(folder.path(), &settings(100, 2)).unwrap();
            log.line("started").unwrap();
        }
        let mut log = RotatingLog::open(folder.path(), &settings(100, 2)).unwrap();
        log.line("started again").unwrap();
        for _ in 0..10 {
            log.line("a line of output").unwrap();
        }
        let found = sizes(folder.path());
        assert!(found.iter().all(|(_, bytes)| *bytes <= 100), "{found:?}");
    }
}
