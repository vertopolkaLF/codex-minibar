//! Small, dependency-free application log used by the in-app Log tab.

use std::{
    collections::VecDeque,
    fs::{self, OpenOptions},
    io::{self, BufRead, BufReader, Read, Seek, SeekFrom, Write},
    path::{Path, PathBuf},
    sync::OnceLock,
};

use anyhow::{Context, Result};
use chrono::{Local, NaiveDateTime};

const ARCHIVE_FORMAT: &str = "%Y-%m-%d_%H-%M-%S";

static LOG_PATH: OnceLock<PathBuf> = OnceLock::new();
const MAX_ARCHIVED_LOGS: usize = 10;
const INITIAL_TAIL_CHUNK_BYTES: usize = 16 * 1024;
const MAX_TAIL_CHUNK_BYTES: usize = 64 * 1024;
const MAX_TRUNCATION_RETRIES: usize = 4;

/// Archives the preceding log at `path`, creates a clean one, and starts a new session.
pub fn initialize(path: &Path) -> Result<PathBuf> {
    let path = path.to_path_buf();
    // Logging starts before Settings::load_or_create on a fresh install.
    // Rotation enumerates the directory, so it must already exist here.
    if let Some(directory) = path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
    {
        fs::create_dir_all(directory)
            .with_context(|| format!("create log directory {}", directory.display()))?;
    }
    rotate_log(&path)?;
    OpenOptions::new()
        .create(true)
        .write(true)
        .truncate(true)
        .open(&path)
        .with_context(|| format!("open {}", path.display()))?;
    let _ = LOG_PATH.set(path.clone());
    info("Codex Minibar started");
    info(format!("Log file: {}", path.display()));
    Ok(path)
}

fn rotate_log(path: &Path) -> Result<()> {
    let directory = path.parent().context("log path has no parent")?;
    let mut archives = fs::read_dir(directory)
        .with_context(|| format!("list {}", directory.display()))?
        .filter_map(Result::ok)
        .filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_file()))
        .filter_map(|entry| Some((archive_key(entry.file_name().to_str()?)?, entry.path())))
        .collect::<Vec<_>>();

    if path.exists() {
        use chrono::Timelike;
        let now = Local::now().naive_local().with_nanosecond(0).unwrap();
        let timestamp = now.format(ARCHIVE_FORMAT);
        // Pruning can leave gaps in a burst of rotations within one second.
        let mut last = archives
            .iter()
            .filter_map(|((time, n), _)| (*time == now).then_some(*n))
            .max();
        loop {
            let suffix = match last {
                None => 0,
                Some(n) => n.checked_add(1).context("log archive index overflow")?,
            };
            let name = if suffix == 0 {
                format!("{timestamp}-log.txt")
            } else {
                format!("{timestamp}-{suffix}-log.txt")
            };
            let archive = directory.join(name);
            match archive.symlink_metadata() {
                Ok(_) => {
                    last = Some(suffix);
                    continue;
                }
                Err(e) if e.kind() == io::ErrorKind::NotFound => {}
                Err(e) => return Err(e.into()),
            }
            fs::rename(path, &archive)
                .with_context(|| format!("archive {} as {}", path.display(), archive.display()))?;
            archives.push(((now, suffix), archive));
            break;
        }
    }
    archives.sort_unstable_by_key(|(key, _)| *key);
    let excess = archives.len().saturating_sub(MAX_ARCHIVED_LOGS);
    for (_, archive) in archives.into_iter().take(excess) {
        fs::remove_file(&archive)
            .with_context(|| format!("remove old log archive {}", archive.display()))?;
    }
    Ok(())
}

fn archive_key(name: &str) -> Option<(NaiveDateTime, usize)> {
    let stem = name.strip_suffix("-log.txt")?;
    let (timestamp, suffix) = stem.split_at_checked("0000-00-00_00-00-00".len())?;
    let time = NaiveDateTime::parse_from_str(timestamp, ARCHIVE_FORMAT).ok()?;
    if time.format(ARCHIVE_FORMAT).to_string() != timestamp {
        return None;
    }
    let index = if suffix.is_empty() {
        0
    } else {
        let digits = suffix.strip_prefix('-')?;
        if digits.starts_with('0') || !digits.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        digits.parse().ok()?
    };
    Some((time, index))
}

pub(crate) fn is_archive_name(name: &str) -> bool {
    archive_key(name).is_some()
}

pub fn path() -> Option<&'static Path> {
    LOG_PATH.get().map(PathBuf::as_path)
}

/// Appends one timestamped event. Logging must never disrupt provider polling.
pub fn info(message: impl AsRef<str>) {
    let Some(path) = path() else {
        return;
    };
    let line = format!(
        "[{}] {}\n",
        Local::now().format("%Y-%m-%d %H:%M:%S"),
        message.as_ref()
    );
    if let Err(error) = OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
        .and_then(|mut file| file.write_all(line.as_bytes()))
    {
        eprintln!("failed to write {}: {error}", path.display());
    }
}

/// Reads only the requested tail, keeping the UI responsive even after a long run.
pub fn tail_lines(max_lines: usize) -> Result<String> {
    let Some(path) = path() else {
        return Ok("Log is not initialized yet.".into());
    };
    tail_lines_from_path(path, max_lines)
}

fn tail_lines_from_path(path: &Path, max_lines: usize) -> Result<String> {
    tail_lines_from_path_with_chunk_size(
        path,
        max_lines,
        INITIAL_TAIL_CHUNK_BYTES,
        MAX_TAIL_CHUNK_BYTES,
    )
}

fn tail_lines_from_path_with_chunk_size(
    path: &Path,
    max_lines: usize,
    initial_chunk_size: usize,
    max_chunk_size: usize,
) -> Result<String> {
    if max_lines == 0 {
        return Ok(String::new());
    }
    let mut file = match fs::File::open(path) {
        Ok(file) => file,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(String::new()),
        Err(error) => return Err(error).with_context(|| format!("read {}", path.display())),
    };
    tail_lines_from_source(&mut file, max_lines, initial_chunk_size, max_chunk_size)
        .with_context(|| format!("read {}", path.display()))
}

trait TailSource: Read + Seek {
    fn byte_len(&self) -> io::Result<u64>;
}

impl TailSource for fs::File {
    fn byte_len(&self) -> io::Result<u64> {
        Ok(self.metadata()?.len())
    }
}

fn tail_lines_from_source<S: TailSource>(
    source: &mut S,
    max_lines: usize,
    initial_chunk_size: usize,
    max_chunk_size: usize,
) -> io::Result<String> {
    debug_assert!(max_lines > 0);
    let initial_chunk_size = initial_chunk_size.max(1);
    let max_chunk_size = max_chunk_size.max(initial_chunk_size);

    for attempt in 0..=MAX_TRUNCATION_RETRIES {
        let file_len = source.byte_len()?;
        if file_len == 0 {
            return Ok(String::new());
        }

        let mut cursor = file_len;
        let mut chunk_size = initial_chunk_size;
        let mut newlines_found = 0usize;
        let mut is_last_chunk = true;
        let mut chunks: Vec<Vec<u8>> = Vec::new();
        let mut truncated = false;

        while cursor > 0 {
            let to_read = cursor.min(chunk_size as u64) as usize;
            let read_start = cursor - to_read as u64;

            if read_start > 0 || !is_last_chunk || attempt > 0 {
                source.seek(SeekFrom::Start(read_start))?;
            }

            let mut chunk = vec![0u8; to_read];
            let filled = read_exact_or_eof(source, &mut chunk)?;
            if filled < to_read {
                if read_start == 0 && chunks.is_empty() {
                    if filled == 0 {
                        return Ok(String::new());
                    }
                    chunk.truncate(filled);
                } else {
                    truncated = true;
                    break;
                }
            }

            // A trailing LF terminates the last line rather than starting an empty one.
            let scan_end = if is_last_chunk && chunk.last() == Some(&b'\n') {
                chunk.len() - 1
            } else {
                chunk.len()
            };
            is_last_chunk = false;

            // `0x0A` never appears inside multi-byte UTF-8 sequences, so scanning raw bytes
            // backwards is UTF-8 safe even when a code point is split across chunk boundaries.
            let mut start_in_chunk = None;
            for (idx, &byte) in chunk[..scan_end].iter().enumerate().rev() {
                if byte == b'\n' {
                    newlines_found += 1;
                    if newlines_found == max_lines {
                        start_in_chunk = Some(idx + 1);
                        break;
                    }
                }
            }

            if let Some(start) = start_in_chunk {
                let tail_bytes = assemble_tail(chunk, start, chunks);
                return decode_tail_bytes(tail_bytes);
            }

            chunks.push(chunk);
            cursor = read_start;
            chunk_size = chunk_size.saturating_mul(2).min(max_chunk_size);
        }

        if truncated {
            continue;
        }

        let earliest = chunks.pop().unwrap_or_default();
        let tail_bytes = assemble_tail(earliest, 0, chunks);
        return decode_tail_bytes(tail_bytes);
    }

    source.seek(SeekFrom::Start(0))?;
    tail_lines_forward(source, max_lines)
}

fn read_exact_or_eof<R: Read>(reader: &mut R, buf: &mut [u8]) -> io::Result<usize> {
    let mut filled = 0;
    while filled < buf.len() {
        match reader.read(&mut buf[filled..]) {
            Ok(0) => break,
            Ok(count) => filled += count,
            Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
            Err(error) => return Err(error),
        }
    }
    Ok(filled)
}

fn assemble_tail(mut earliest: Vec<u8>, start: usize, later_chunks: Vec<Vec<u8>>) -> Vec<u8> {
    if later_chunks.is_empty() {
        if start > 0 {
            let len = earliest.len() - start;
            earliest.copy_within(start.., 0);
            earliest.truncate(len);
        }
        return earliest;
    }

    let total_len = (earliest.len() - start) + later_chunks.iter().map(Vec::len).sum::<usize>();
    let mut out = Vec::with_capacity(total_len);
    out.extend_from_slice(&earliest[start..]);
    for chunk in later_chunks.into_iter().rev() {
        out.extend_from_slice(&chunk);
    }
    out
}

fn decode_tail_bytes(tail_bytes: Vec<u8>) -> io::Result<String> {
    let mut text = String::from_utf8(tail_bytes)
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
    if text.ends_with('\n') {
        text.pop();
        if text.ends_with('\r') {
            text.pop();
        }
    }
    if text.contains("\r\n") {
        text = text.replace("\r\n", "\n");
    }
    Ok(text)
}

fn tail_lines_forward<R: Read>(reader: &mut R, max_lines: usize) -> io::Result<String> {
    let mut lines = VecDeque::new();
    for line in BufReader::new(reader).lines() {
        let line = line?;
        if lines.len() == max_lines {
            lines.pop_front();
        }
        lines.push_back(line);
    }
    Ok(lines.into_iter().collect::<Vec<_>>().join("\n"))
}

pub fn open() -> Result<()> {
    let path = path().context("log path is not initialized")?;
    crate::platform::shell::open_path(path)
}

/// Opens the directory that contains the current and archived application logs.
pub fn open_folder() -> Result<()> {
    let path = path().context("log path is not initialized")?;
    let directory = path.parent().context("log path has no parent")?;
    crate::platform::shell::open_path(directory)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fresh_install_creates_log_directory_before_settings_exist() {
        let directory = tempfile::tempdir().unwrap();
        let settings = directory
            .path()
            .join("nested")
            .join("config")
            .join("settings.toml");
        assert!(!settings.parent().unwrap().exists());

        let log = initialize(&settings.with_file_name("log.txt")).unwrap();

        assert!(log.is_file());
        assert!(!settings.exists());
        assert!(
            fs::read_to_string(&log)
                .unwrap()
                .contains("Codex Minibar started")
        );
        // A subsequent launch still archives its predecessor and preserves settings.
        fs::write(&settings, "version = 36\n").unwrap();
        initialize(&settings.with_file_name("log.txt")).unwrap();
        assert_eq!(fs::read_to_string(&settings).unwrap(), "version = 36\n");
        let archives = fs::read_dir(log.parent().unwrap())
            .unwrap()
            .filter_map(Result::ok)
            .filter(|entry| is_archive_name(&entry.file_name().to_string_lossy()))
            .count();
        assert_eq!(archives, 1);
    }

    #[test]
    fn startup_reports_an_unusable_log_directory() {
        let directory = tempfile::tempdir().unwrap();
        let blocked = directory.path().join("config");
        fs::write(&blocked, "existing file").unwrap();
        assert!(initialize(&blocked.join("log.txt")).is_err());
        assert_eq!(fs::read_to_string(blocked).unwrap(), "existing file");
    }

    #[test]
    fn startup_archives_the_previous_log_and_keeps_ten_archives() {
        let directory = tempfile::tempdir().unwrap();
        let log = directory.path().join("log.txt");
        fs::write(&log, "previous session").unwrap();
        for second in 0..10 {
            fs::write(
                directory
                    .path()
                    .join(format!("2026-07-28_23-00-{second:02}-log.txt")),
                "old",
            )
            .unwrap();
        }

        rotate_log(&log).unwrap();

        assert!(!log.exists());
        let archives = fs::read_dir(directory.path())
            .unwrap()
            .filter_map(Result::ok)
            .filter(|entry| is_archive_name(&entry.file_name().to_string_lossy()))
            .count();
        assert_eq!(archives, MAX_ARCHIVED_LOGS);
    }

    #[test]
    fn rotation_ignores_lookalikes_and_prunes_by_numeric_suffix() {
        let dir = tempfile::tempdir().unwrap();
        let base = "2026-07-28_23-00-00";
        let foreign = [
            "0000-my-important-notes-log.txt",
            "2026-07-28_23-00-00-01-log.txt",
            "2026-07-28_23-00-00-0-log.txt",
            "2026-07-28_23-00-00-copy-log.txt",
            "2026-02-30_23-00-00-log.txt",
        ];
        for name in foreign {
            assert!(!is_archive_name(name));
            fs::write(dir.path().join(name), "keep").unwrap();
        }
        let oldest = dir.path().join(format!("{base}-log.txt"));
        fs::write(&oldest, "old").unwrap();
        for n in 1..=11 {
            fs::write(dir.path().join(format!("{base}-{n}-log.txt")), "archive").unwrap();
        }
        rotate_log(&dir.path().join("log.txt")).unwrap();
        assert!(!oldest.exists());
        assert!(!dir.path().join(format!("{base}-1-log.txt")).exists());
        for n in 2..=11 {
            assert!(dir.path().join(format!("{base}-{n}-log.txt")).exists());
        }
        for name in foreign {
            assert_eq!(fs::read_to_string(dir.path().join(name)).unwrap(), "keep");
        }
    }

    fn legacy_tail_lines_from_path(path: &Path, max_lines: usize) -> Result<String> {
        let file = match fs::File::open(path) {
            Ok(file) => file,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(String::new()),
            Err(error) => return Err(error).with_context(|| format!("read {}", path.display())),
        };
        let mut lines = VecDeque::with_capacity(max_lines);
        for line in BufReader::new(file).lines() {
            let line = line.with_context(|| format!("read {}", path.display()))?;
            if lines.len() == max_lines {
                lines.pop_front();
            }
            lines.push_back(line);
        }
        Ok(lines.into_iter().collect::<Vec<_>>().join("\n"))
    }

    #[test]
    fn tail_lines_matches_legacy_across_edge_cases_and_chunk_boundaries() {
        let directory = tempfile::tempdir().unwrap();
        let log = directory.path().join("edge.log");

        let cases: &[(&str, &[u8])] = &[
            ("empty", b""),
            ("single_lf", b"\n"),
            ("double_lf", b"\n\n"),
            ("triple_lf", b"\n\n\n"),
            ("single_crlf", b"\r\n"),
            ("double_crlf", b"\r\n\r\n"),
            ("mixed_empty", b"\r\n\n\r\n\n"),
            ("one_line_no_lf", b"hello"),
            ("one_line_lf", b"hello\n"),
            ("one_line_crlf", b"hello\r\n"),
            ("trailing_bare_cr", b"alpha\r\nbeta\r"),
            ("only_bare_cr", b"only-cr\r"),
            ("embedded_cr", b"a\rb\nc\rd\n"),
            ("double_cr_lf", b"a\r\r\nb\r\r\n"),
            ("mixed_endings_no_eof_lf", b"one\r\ntwo\nthree\r\nfour"),
            ("mixed_endings_eof_lf", b"one\r\ntwo\nthree\r\nfour\n"),
            ("leading_and_trailing_empty", b"\na\n\nb\n\n"),
            ("leading_and_trailing_empty_crlf", b"\r\na\r\n\r\nb\r\n\r\n"),
            (
                "multibyte_utf8_lf",
                "Привет мир\n日本語テスト\n🦀🔥🚀 emoji line\nпосле 🦀 границы\n".as_bytes(),
            ),
            (
                "multibyte_utf8_crlf_no_eof_lf",
                "αβγδ\r\nПривет─мир\r\n日本語🦀\r\nпоследняя строка 🚀".as_bytes(),
            ),
            (
                "nul_and_bom",
                "\u{feff}first\0line\nsecond\0line\n".as_bytes(),
            ),
        ];
        let chunk_sizes = [1usize, 2, 3, 4, 5, 7, 16, 64, INITIAL_TAIL_CHUNK_BYTES];
        let max_lines_set = [1usize, 2, 3, 4, 5, 10, 100];

        for &(name, bytes) in cases {
            fs::write(&log, bytes).unwrap();
            for &max_lines in &max_lines_set {
                let expected = legacy_tail_lines_from_path(&log, max_lines).unwrap();
                for &chunk_size in &chunk_sizes {
                    let actual = tail_lines_from_path_with_chunk_size(
                        &log, max_lines, chunk_size, chunk_size,
                    )
                    .unwrap();
                    assert_eq!(
                        actual, expected,
                        "mismatch for case={name} max_lines={max_lines} chunk_size={chunk_size}"
                    );
                }
            }
        }
    }

    #[test]
    fn tail_lines_handles_missing_file_zero_and_huge_max_lines() {
        let directory = tempfile::tempdir().unwrap();
        let missing = directory.path().join("missing.log");
        assert_eq!(tail_lines_from_path(&missing, 100).unwrap(), "");
        assert_eq!(tail_lines_from_path(&missing, 0).unwrap(), "");

        let log = directory.path().join("present.log");
        fs::write(&log, "line 1\nline 2\nline 3\n").unwrap();
        assert_eq!(tail_lines_from_path(&log, 0).unwrap(), "");
        assert_eq!(
            tail_lines_from_path(&log, usize::MAX).unwrap(),
            "line 1\nline 2\nline 3"
        );
    }

    #[test]
    fn tail_lines_handles_large_lines_and_large_files() {
        let directory = tempfile::tempdir().unwrap();

        // Single huge line spanning multiple 16 KiB / 32 KiB / 64 KiB chunks with 4-byte UTF-8.
        let huge_single = directory.path().join("huge-single.log");
        let big_body = "🦀Жa".repeat(30_000); // ~210 KiB
        fs::write(&huge_single, format!("prefix\n{big_body}\n")).unwrap();
        assert_eq!(
            tail_lines_from_path(&huge_single, 1).unwrap(),
            legacy_tail_lines_from_path(&huge_single, 1).unwrap()
        );
        assert_eq!(
            tail_lines_from_path(&huge_single, 2).unwrap(),
            legacy_tail_lines_from_path(&huge_single, 2).unwrap()
        );

        // Several large lines with CRLF and no trailing LF.
        let huge_multi = directory.path().join("huge-multi.log");
        let mut content = String::new();
        for idx in 0..6 {
            content.push_str(&format!("[line-{idx}] "));
            content.push_str(&"é─🦀".repeat(5_000));
            if idx < 5 {
                content.push_str("\r\n");
            }
        }
        fs::write(&huge_multi, &content).unwrap();
        assert_eq!(
            tail_lines_from_path(&huge_multi, 3).unwrap(),
            legacy_tail_lines_from_path(&huge_multi, 3).unwrap()
        );

        // Large multi-thousand-line file matching production log format.
        let many_lines = directory.path().join("many-lines.log");
        let mut big_log = String::with_capacity(20_000 * 128);
        for idx in 0..20_000 {
            big_log.push_str(&format!(
                "[2026-12-29 00:00:00] event #{idx:06} payload={} end\n",
                "x".repeat(82)
            ));
        }
        fs::write(&many_lines, &big_log).unwrap();
        for max_lines in [1, 10, 100, 500] {
            assert_eq!(
                tail_lines_from_path(&many_lines, max_lines).unwrap(),
                legacy_tail_lines_from_path(&many_lines, max_lines).unwrap()
            );
        }
    }

    #[test]
    fn tail_lines_utf8_error_in_tail_fails_but_invalid_prefix_is_skipped() {
        let directory = tempfile::tempdir().unwrap();
        let log = directory.path().join("invalid-utf8.log");

        // Invalid UTF-8 in the tail itself must still fail.
        let mut tail_bad = b"ok line 1\nok line 2\n".to_vec();
        tail_bad.extend_from_slice(&[0xff, 0xfe, b'\n']);
        fs::write(&log, &tail_bad).unwrap();
        assert!(tail_lines_from_path(&log, 2).is_err());

        // Invalid UTF-8 only in lines before the requested tail is intentionally not read.
        let mut prefix_bad = vec![0xff, 0xfe, b'\n'];
        for idx in 0..500 {
            prefix_bad.extend_from_slice(
                format!("[2026-12-29 00:00:00] valid line {idx:04} paddingxxxxxxxxxxxx\n")
                    .as_bytes(),
            );
        }
        fs::write(&log, &prefix_bad).unwrap();
        let tail = tail_lines_from_path(&log, 3).unwrap();
        assert_eq!(tail.lines().count(), 3);
        assert!(tail.ends_with("valid line 0499 paddingxxxxxxxxxxxx"));
    }

    #[test]
    fn tail_lines_handles_file_truncation_between_reads() {
        let directory = tempfile::tempdir().unwrap();
        let log = directory.path().join("truncated.log");

        let mut initial = String::new();
        for idx in 0..500 {
            initial.push_str(&format!("line-{idx:03}\n"));
        }
        fs::write(&log, &initial).unwrap();
        assert_eq!(tail_lines_from_path(&log, 2).unwrap(), "line-498\nline-499");

        // Truncate to a shorter file.
        fs::write(&log, "after-truncate-1\nafter-truncate-2\n").unwrap();
        assert_eq!(
            tail_lines_from_path(&log, 10).unwrap(),
            "after-truncate-1\nafter-truncate-2"
        );

        // Truncate to zero bytes.
        fs::write(&log, "").unwrap();
        assert_eq!(tail_lines_from_path(&log, 10).unwrap(), "");

        // Rewrite without trailing LF.
        fs::write(&log, "fresh").unwrap();
        assert_eq!(tail_lines_from_path(&log, 10).unwrap(), "fresh");
    }

    struct ScriptedSource {
        data: Vec<u8>,
        pos: usize,
        max_read_bytes: usize,
        interrupt_once: bool,
        truncations: VecDeque<Vec<u8>>,
    }

    impl ScriptedSource {
        fn new(initial: Vec<u8>) -> Self {
            Self {
                data: initial,
                pos: 0,
                max_read_bytes: usize::MAX,
                interrupt_once: false,
                truncations: VecDeque::new(),
            }
        }
    }

    impl Read for ScriptedSource {
        fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
            if self.interrupt_once {
                self.interrupt_once = false;
                return Err(io::Error::new(
                    io::ErrorKind::Interrupted,
                    "simulated eintr",
                ));
            }
            if let Some(next) = self.truncations.pop_front() {
                self.data = next;
            }
            if self.pos >= self.data.len() {
                return Ok(0);
            }
            let available = self.data.len() - self.pos;
            let count = available.min(buf.len()).min(self.max_read_bytes);
            buf[..count].copy_from_slice(&self.data[self.pos..self.pos + count]);
            self.pos += count;
            Ok(count)
        }
    }

    impl Seek for ScriptedSource {
        fn seek(&mut self, pos: SeekFrom) -> io::Result<u64> {
            let next = match pos {
                SeekFrom::Start(offset) => offset as i64,
                SeekFrom::End(delta) => self.data.len() as i64 + delta,
                SeekFrom::Current(delta) => self.pos as i64 + delta,
            };
            if next < 0 {
                return Err(io::Error::new(io::ErrorKind::InvalidInput, "negative seek"));
            }
            self.pos = next as usize;
            Ok(self.pos as u64)
        }
    }

    impl TailSource for ScriptedSource {
        fn byte_len(&self) -> io::Result<u64> {
            Ok(self.data.len() as u64)
        }
    }

    #[test]
    fn tail_lines_recovers_from_mid_read_truncation_short_reads_and_eintr() {
        // 1. Large file shrinks mid-read to a short file -> retries from new EOF.
        let mut source = ScriptedSource::new(b"x\n".repeat(500));
        source.truncations.push_back(b"short-1\nshort-2\n".to_vec());
        assert_eq!(
            tail_lines_from_source(&mut source, 5, 64, 64).unwrap(),
            "short-1\nshort-2"
        );

        // 2. Large file shrinks mid-read to 0 bytes -> retries and returns empty string.
        let mut source = ScriptedSource::new(b"x\n".repeat(500));
        source.truncations.push_back(Vec::new());
        assert_eq!(tail_lines_from_source(&mut source, 5, 64, 64).unwrap(), "");

        // 3. Small file (read_start == 0) shrinks mid-read -> single-pass recovery.
        let mut source = ScriptedSource::new(b"old-1\nold-2\nold-3\nold-4\n".to_vec());
        source.truncations.push_back(b"new-1\nnew-2\n".to_vec());
        assert_eq!(
            tail_lines_from_source(&mut source, 1, 64, 64).unwrap(),
            "new-2"
        );

        // 4. Repeated truncations exhausting MAX_TRUNCATION_RETRIES -> falls back cleanly.
        let mut source = ScriptedSource::new(b"0123456789\n".repeat(40));
        for remaining in (1..=MAX_TRUNCATION_RETRIES + 1).rev() {
            source.truncations.push_back(
                format!("step-{remaining}\n")
                    .repeat(remaining * 5)
                    .into_bytes(),
            );
        }
        assert_eq!(
            tail_lines_from_source(&mut source, 2, 16, 16).unwrap(),
            "step-1\nstep-1"
        );

        // 5. Partial reads + EINTR across UTF-8 and CRLF.
        let mut source = ScriptedSource::new("первая\r\nвторая 🦀\r\nтретья\r\n".into());
        source.max_read_bytes = 2;
        source.interrupt_once = true;
        assert_eq!(
            tail_lines_from_source(&mut source, 2, 5, 5).unwrap(),
            "вторая 🦀\nтретья"
        );
    }

    #[test]
    #[ignore = "synthetic performance measurement; run with --release --ignored --nocapture"]
    fn bench_tail_lines_before_after() {
        use std::time::Instant;

        fn median_ms(mut samples_ns: Vec<u128>) -> f64 {
            samples_ns.sort_unstable();
            samples_ns[samples_ns.len() / 2] as f64 / 1_000_000.0
        }

        fn measure(path: &Path, max_lines: usize) -> (f64, f64) {
            let expected = legacy_tail_lines_from_path(path, max_lines).unwrap();
            let actual = tail_lines_from_path(path, max_lines).unwrap();
            assert_eq!(actual, expected, "output mismatch on {}", path.display());

            for _ in 0..2 {
                std::hint::black_box(legacy_tail_lines_from_path(path, max_lines).unwrap());
                std::hint::black_box(tail_lines_from_path(path, max_lines).unwrap());
            }

            let mut legacy_ns = Vec::with_capacity(9);
            let mut fast_ns = Vec::with_capacity(9);
            for _ in 0..9 {
                let start = Instant::now();
                std::hint::black_box(legacy_tail_lines_from_path(path, max_lines).unwrap());
                legacy_ns.push(start.elapsed().as_nanos());

                let start = Instant::now();
                std::hint::black_box(tail_lines_from_path(path, max_lines).unwrap());
                fast_ns.push(start.elapsed().as_nanos());
            }
            (median_ms(legacy_ns), median_ms(fast_ns))
        }

        let directory = tempfile::tempdir().unwrap();
        let pad_ascii = "a".repeat(88);

        for &line_count in &[100usize, 1_000, 10_000, 100_000, 500_000] {
            let path = directory.path().join(format!("ascii-{line_count}.log"));
            let mut file = fs::File::create(&path).unwrap();
            let mut writer = io::BufWriter::new(&mut file);
            for idx in 0..line_count {
                writeln!(writer, "[2026-12-29 00:00:00] line {idx:08} {pad_ascii} ok").unwrap();
            }
            writer.flush().unwrap();
            let size = fs::metadata(&path).unwrap().len();
            let (before, after) = measure(&path, 100);
            println!(
                "ascii_128B lines={line_count:<7} size={size:<10} before={before:.4}ms after={after:.4}ms speedup={:.1}x",
                before / after.max(1e-9)
            );
        }

        // Small file (10 lines)
        let small = directory.path().join("small-10.log");
        fs::write(
            &small,
            (0..10)
                .map(|i| format!("[2026-12-29 00:00:00] short event {i}\n"))
                .collect::<String>(),
        )
        .unwrap();
        let (before, after) = measure(&small, 100);
        println!(
            "small_10_lines            before={before:.4}ms after={after:.4}ms speedup={:.1}x",
            before / after.max(1e-9)
        );

        // CRLF 100k lines
        let crlf = directory.path().join("crlf-100k.log");
        {
            let mut file = fs::File::create(&crlf).unwrap();
            let mut writer = io::BufWriter::new(&mut file);
            for idx in 0..100_000 {
                write!(
                    writer,
                    "[2026-12-29 00:00:00] line {idx:08} {} ok\r\n",
                    "b".repeat(87)
                )
                .unwrap();
            }
            writer.flush().unwrap();
        }
        let (before, after) = measure(&crlf, 100);
        println!(
            "crlf_100k_128B            before={before:.4}ms after={after:.4}ms speedup={:.1}x",
            before / after.max(1e-9)
        );

        // Multi-byte UTF-8 100k lines
        let utf8 = directory.path().join("utf8-100k.log");
        {
            let mut file = fs::File::create(&utf8).unwrap();
            let mut writer = io::BufWriter::new(&mut file);
            let payload = "Привет🦀日本".repeat(5); // 5 * 22 = 110 bytes
            for idx in 0..100_000 {
                writeln!(writer, "[00:00:00] {idx:06} {payload}").unwrap();
            }
            writer.flush().unwrap();
        }
        let (before, after) = measure(&utf8, 100);
        println!(
            "utf8_100k_128B            before={before:.4}ms after={after:.4}ms speedup={:.1}x",
            before / after.max(1e-9)
        );

        // Huge lines: 500 lines x 4 KiB (~2 MB), tail(100)
        let huge_lines = directory.path().join("huge-lines.log");
        {
            let mut file = fs::File::create(&huge_lines).unwrap();
            let mut writer = io::BufWriter::new(&mut file);
            let payload = "Z".repeat(4080);
            for idx in 0..500 {
                writeln!(writer, "line-{idx:04} {payload}").unwrap();
            }
            writer.flush().unwrap();
        }
        let (before, after) = measure(&huge_lines, 100);
        println!(
            "huge_lines_500x4KiB       before={before:.4}ms after={after:.4}ms speedup={:.1}x",
            before / after.max(1e-9)
        );

        // Single huge 1 MiB line, tail(100)
        let single_1m = directory.path().join("single-1mib.log");
        fs::write(&single_1m, format!("{}\n", "W".repeat(1024 * 1024))).unwrap();
        let (before, after) = measure(&single_1m, 100);
        println!(
            "single_1MiB_line          before={before:.4}ms after={after:.4}ms speedup={:.1}x",
            before / after.max(1e-9)
        );
    }
}
