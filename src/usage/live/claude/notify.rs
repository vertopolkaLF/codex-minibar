//! Directory notifications are only a hint that we can skip enumeration.
//! The reader still stats and tails recent transcripts on every tick.
use super::*;
use std::os::windows::{
    ffi::OsStrExt,
    fs::{MetadataExt, OpenOptionsExt},
    io::AsRawHandle,
};
use std::path::{Component, Prefix};
use std::ptr::null_mut;
use windows_sys::Win32::{
    Foundation::{HANDLE, INVALID_HANDLE_VALUE, WAIT_OBJECT_0, WAIT_TIMEOUT},
    Storage::FileSystem::*,
    System::Threading::WaitForSingleObject,
};

pub(super) type DirectoryId = (u32, u32, u32);

fn plain_directory(path: &Path) -> bool {
    path.symlink_metadata().is_ok_and(|meta| {
        meta.is_dir() && meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT == 0
    })
}

pub(super) struct Watch {
    change: Change,
    scanned: Instant,
    last_tick: SystemTime,
    paths: BTreeSet<PathBuf>,
}

impl Reader {
    pub(super) fn discover(
        &mut self,
        configured: &Path,
        root: &Path,
        now: SystemTime,
        paths: &mut BTreeSet<PathBuf>,
    ) {
        let previous = self.watches.remove(root);
        // An explicitly linked projects root may be retargeted. Walk its
        // canonical target on every tick, just as before notifications.
        if !plain_directory(configured) {
            self.root_ids.remove(root);
            discover(root, now, paths);
            return;
        }
        // A subtree notification does not cover renaming the root itself.
        let Some((dir, id)) = directory(root) else {
            collect(root, now, paths);
            return;
        };
        // An incomplete walk drops the watch, but previously parsed tails
        // survive. Match them to the directory even on the unarmed path.
        let previous_id = self.root_ids.get(root).copied();
        if previous_id != Some(id) {
            self.root_ids.insert(root.to_owned(), id);
            if previous_id.is_some() {
                self.files.retain(|path, _| !path.starts_with(root));
            }
        }
        let change = match previous {
            Some(mut watch) if previous_id == Some(id) => {
                let Some(changed) = watch.change.poll() else {
                    collect(root, now, paths);
                    return;
                };
                if !changed && watch.scanned.elapsed() < REDISCOVER && now >= watch.last_tick {
                    watch.last_tick = now;
                    paths.extend(watch.paths.iter().cloned());
                    self.watches.insert(root.to_owned(), watch);
                    return;
                }
                watch.change
            }
            _ => {
                let Some(change) = Change::open(root, &dir) else {
                    collect(root, now, paths);
                    return;
                };
                change
            }
        };
        // Arm before walking so changes during the walk wake the next tick.
        let mut watch = Watch {
            change,
            scanned: Instant::now(),
            last_tick: now,
            paths: BTreeSet::new(),
        };
        // The path can be replaced between opening the notification handle
        // and enumerating the tree. Never cache that walk under the old ID.
        let complete = collect(root, now, &mut watch.paths);
        let current_id = directory(root).map(|(_, current)| current);
        if current_id != Some(id) {
            self.files.retain(|path, _| !path.starts_with(root));
            if let Some(current) = current_id {
                self.root_ids.insert(root.to_owned(), current);
            }
            if plain_directory(root) {
                collect(root, now, paths);
            }
        } else if complete {
            paths.extend(watch.paths.iter().cloned());
            self.watches.insert(root.to_owned(), watch);
        } else {
            paths.append(&mut watch.paths);
        }
    }
}

// Like live::discover, but never cache a partial enumeration or a tree
// containing links: changes to their targets may not signal this watch.
fn collect(dir: &Path, now: SystemTime, paths: &mut BTreeSet<PathBuf>) -> bool {
    let Ok(entries) = fs::read_dir(dir) else {
        return false;
    };
    let mut complete = true;
    for entry in entries {
        let Ok(entry) = entry else {
            complete = false;
            continue;
        };
        let Ok(meta) = entry.metadata() else {
            complete = false;
            continue;
        };
        if meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
            complete = false;
            continue;
        }
        if meta.is_dir() {
            complete &= collect(&entry.path(), now, paths);
        } else if meta.is_file()
            && recent(&meta, now)
            && entry.path().extension().is_some_and(|ext| ext == "jsonl")
        {
            paths.insert(entry.path());
        }
    }
    complete
}

fn directory(root: &Path) -> Option<(File, DirectoryId)> {
    let Some(Component::Prefix(prefix)) = root.components().next() else {
        return None;
    };
    let Prefix::VerbatimDisk(letter) = prefix.kind() else {
        return None;
    };
    let drive = [letter as u16, b':' as u16, b'\\' as u16, 0];
    const DRIVE_FIXED: u32 = 3;
    // SAFETY: drive is a NUL-terminated drive root. Exclude mapped drives and UNC.
    if unsafe { GetDriveTypeW(drive.as_ptr()) } != DRIVE_FIXED {
        return None;
    }
    let dir = File::options()
        .access_mode(FILE_READ_ATTRIBUTES)
        .custom_flags(FILE_FLAG_BACKUP_SEMANTICS)
        .open(root)
        .ok()?;
    let mut info = std::mem::MaybeUninit::uninit();
    // SAFETY: dir is open and the output is read only on success.
    let info = unsafe {
        if GetFileInformationByHandle(dir.as_raw_handle(), info.as_mut_ptr()) == 0 {
            return None;
        }
        info.assume_init()
    };
    Some((
        dir,
        (
            info.dwVolumeSerialNumber,
            info.nFileIndexHigh,
            info.nFileIndexLow,
        ),
    ))
}

struct Change(HANDLE);

// SAFETY: this process handle has no thread affinity. The scanner moves between
// workers, but only its sole owner can wait, rearm or close; no user I/O buffers.
unsafe impl Send for Change {}

impl Change {
    fn open(root: &Path, dir: &File) -> Option<Self> {
        let mut name = [0u16; 32];
        // SAFETY: dir is live, name has the supplied capacity, all other outputs are optional.
        let ok = unsafe {
            GetVolumeInformationByHandleW(
                dir.as_raw_handle(),
                null_mut(),
                0,
                null_mut(),
                null_mut(),
                null_mut(),
                name.as_mut_ptr(),
                name.len() as u32,
            )
        };
        if ok == 0 || !name[..5].iter().copied().eq("NTFS\0".encode_utf16()) {
            return None;
        }
        let wide: Vec<_> = root.as_os_str().encode_wide().chain([0]).collect();
        let filter = FILE_NOTIFY_CHANGE_FILE_NAME
            | FILE_NOTIFY_CHANGE_DIR_NAME
            | FILE_NOTIFY_CHANGE_SIZE
            | FILE_NOTIFY_CHANGE_LAST_WRITE
            | FILE_NOTIFY_CHANGE_ATTRIBUTES
            | FILE_NOTIFY_CHANGE_SECURITY;
        // SAFETY: canonical absolute path, NUL terminated for the duration of the call.
        let handle = unsafe { FindFirstChangeNotificationW(wide.as_ptr(), 1, filter) };
        if handle == INVALID_HANDLE_VALUE {
            None
        } else {
            Some(Self(handle))
        }
    }

    fn poll(&mut self) -> Option<bool> {
        // A different pool worker may have armed the notification. Give it
        // a chance to deliver pending I/O even on a single logical CPU.
        std::thread::yield_now();
        // SAFETY: the handle is exclusively owned and rearmed only after a signal.
        unsafe {
            match WaitForSingleObject(self.0, 0) {
                WAIT_TIMEOUT => Some(false),
                WAIT_OBJECT_0 if FindNextChangeNotification(self.0) != 0 => Some(true),
                _ => None,
            }
        }
    }
}

impl Drop for Change {
    fn drop(&mut self) {
        // SAFETY: unique successful FindFirstChangeNotificationW, no concurrent waits.
        unsafe {
            FindCloseChangeNotification(self.0);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::source;
    use super::*;
    use std::io::Write;

    fn scan(reader: &mut Reader, sources: &[Source], now: SystemTime) -> Snapshot {
        let mut out = Snapshot::new();
        reader.scan(sources, now, &mut out);
        out
    }

    fn start(path: &Path, id: &str) {
        let mut file = File::options()
            .create(true)
            .append(true)
            .open(path)
            .unwrap();
        write_start(&mut file, id);
    }

    fn write_start(file: &mut File, id: &str) {
        writeln!(
            file,
            r#"{{"type":"user","sessionId":"{id}","timestamp":"{}"}}"#,
            Utc::now().to_rfc3339()
        )
        .unwrap();
    }

    // Delivery is asynchronous, particularly when the worker that armed the
    // watch is off CPU. Bound retries well below both a UI tick and REDISCOVER.
    fn expect_ids(reader: &mut Reader, sources: &[Source], expected: &[&str]) {
        let deadline = Instant::now() + Duration::from_secs(1);
        loop {
            let ids = scan(reader, sources, SystemTime::now())
                .into_values()
                .flatten()
                .map(|s| s.id)
                .collect::<Vec<_>>();
            if ids == expected || Instant::now() >= deadline {
                assert_eq!(ids, expected);
                return;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    #[test]
    fn another_worker_discovers_a_new_log_while_its_writer_is_open() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().join("projects");
        fs::create_dir(&root).unwrap();
        let sources = [source(tmp.path())];
        let mut reader = Reader::default();
        expect_ids(&mut reader, &sources, &[]);
        let mut writer = File::create(root.join("s.jsonl")).unwrap();
        write_start(&mut writer, "open");
        std::thread::scope(|scope| {
            scope.spawn(|| expect_ids(&mut reader, &sources, &["open"]));
        });
        write_start(&mut writer, "updated");
        expect_ids(&mut reader, &sources, &["updated"]);
    }

    #[test]
    fn discovers_nested_moves_resumes_and_replaced_roots() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().join("projects");
        let sources = [source(tmp.path())];
        let mut reader = Reader::default();
        let mut expect = |ids: &[&str]| expect_ids(&mut reader, &sources, ids);
        expect(&[]);
        fs::create_dir(&root).unwrap();
        expect(&[]);
        let nested = root.join("repo/s/subagents");
        fs::create_dir_all(&nested).unwrap();
        let agent = nested.join("agent-a.jsonl");
        start(&agent, "s");
        expect(&["s/a"]);
        let staged = tmp.path().join("staged");
        fs::create_dir(&staged).unwrap();
        start(&staged.join("moved.jsonl"), "moved");
        fs::rename(staged, root.join("other")).unwrap();
        expect(&["moved", "s/a"]);
        fs::remove_file(agent).unwrap();
        let old = root.join("old.jsonl");
        File::create(&old)
            .unwrap()
            .set_modified(SystemTime::now() - IDLE)
            .unwrap();
        expect(&["moved"]);
        start(&old, "resumed");
        expect(&["resumed", "moved"]);
        fs::rename(&root, tmp.path().join("archived")).unwrap();
        fs::create_dir(&root).unwrap();
        start(&root.join("other.jsonl"), "new");
        expect(&["new"]);
        fs::remove_dir_all(&root).unwrap();
        expect(&[]);
        assert!(reader.watches.is_empty());
        assert!(reader.root_ids.is_empty());
        assert!(reader.files.is_empty());
    }

    #[test]
    fn quiet_ticks_restat_paths_and_deadline_repairs_a_missed_signal() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().join("projects");
        fs::create_dir(&root).unwrap();
        let file = root.join("s.jsonl");
        start(&file, "s");
        let sources = [source(tmp.path())];
        let mut reader = Reader::default();
        let now = file.metadata().unwrap().modified().unwrap();
        assert!(!scan(&mut reader, &sources, now).is_empty());
        let root = root.canonicalize().unwrap();
        let Some(watch) = reader.watches.get(&root) else {
            // Temporary storage need not be local NTFS.
            return;
        };
        let initial = watch.scanned;
        scan(&mut reader, &sources, now + IDLE - Duration::from_millis(1));
        assert_eq!(reader.files.len(), 1);
        scan(&mut reader, &sources, now + IDLE);
        assert!(reader.files.is_empty());
        assert_eq!(reader.watches[&root].scanned, initial);
        assert!(!scan(&mut reader, &sources, now).is_empty());
        let watch = reader.watches.get_mut(&root).unwrap();
        watch.paths.clear();
        watch.scanned -= REDISCOVER;
        assert!(!scan(&mut reader, &sources, now).is_empty());
    }

    #[test]
    fn profiles_retry_locked_files_and_drop_unused_watches() {
        let tmp = tempfile::tempdir().unwrap();
        let other = tmp.path().join("other");
        let mut work = source(&other);
        work.provider = ProviderId::new(ProviderKind::Claude, "claude-work");
        let sources = [source(tmp.path()), source(tmp.path()), work];
        let mut reader = Reader::default();
        for home in [tmp.path(), &other] {
            fs::create_dir_all(home.join("projects")).unwrap();
        }
        let path = other.join("projects/s.jsonl");
        start(&path, "work");
        let locked = File::options()
            .read(true)
            .share_mode(0)
            .open(&path)
            .unwrap();
        assert!(scan(&mut reader, &sources, SystemTime::now()).is_empty());
        drop(locked);
        let rows = scan(&mut reader, &sources, SystemTime::now());
        assert_eq!(rows[&sources[2].provider][0].id, "work");
        assert!(scan(&mut reader, &sources[..2], SystemTime::now()).is_empty());
        let removed = other.join("projects").canonicalize().unwrap();
        assert!(!reader.watches.contains_key(&removed));
        assert!(!reader.root_ids.contains_key(&removed));
        assert!(reader.files.is_empty());
        scan(&mut reader, &[], SystemTime::now());
        assert!(reader.watches.is_empty());
        assert!(reader.root_ids.is_empty());
    }

    #[test]
    fn nested_links_do_not_import_sessions_or_leave_a_cached_tree() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().join("projects");
        let external = tmp.path().join("external");
        fs::create_dir(&root).unwrap();
        fs::create_dir(&external).unwrap();
        start(&external.join("outside.jsonl"), "outside");
        let sources = [source(tmp.path())];
        let mut reader = Reader::default();
        assert!(scan(&mut reader, &sources, SystemTime::now()).is_empty());
        if let Err(err) = std::os::windows::fs::symlink_dir(&external, root.join("linked")) {
            // Creating symlinks requires developer mode or the corresponding privilege.
            assert_eq!(err.raw_os_error(), Some(1314));
            return;
        }
        start(&root.join("inside.jsonl"), "inside");
        expect_ids(&mut reader, &sources, &["inside"]);
        assert!(reader.watches.is_empty());
        let root = root.canonicalize().unwrap();
        if let Some((_, id)) = directory(&root) {
            assert_eq!(reader.root_ids.get(&root), Some(&id));
        }
    }

    #[test]
    fn replacing_an_unwatched_root_invalidates_matching_file_stamps() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().join("projects");
        fs::create_dir(&root).unwrap();
        let Some((_, id)) = directory(&root.canonicalize().unwrap()) else {
            return;
        };
        let mut reader = Reader::default();
        let sources = [source(tmp.path())];
        let path = root.join("inside.jsonl");
        start(&path, "inside");
        expect_ids(&mut reader, &sources, &["inside"]);
        // Simulate losing the watch without needing symlink privileges.
        reader.watches.clear();
        let modified = path.metadata().unwrap().modified().unwrap();
        let replacement = fs::read_to_string(&path)
            .unwrap()
            .replace("inside", "second");
        fs::rename(&root, tmp.path().join("archived")).unwrap();
        fs::create_dir(&root).unwrap();
        fs::write(&path, replacement).unwrap();
        File::options()
            .write(true)
            .open(&path)
            .unwrap()
            .set_modified(modified)
            .unwrap();
        let rows = scan(&mut reader, &sources, SystemTime::now());
        assert_eq!(rows[&sources[0].provider][0].id, "second");
        let root = root.canonicalize().unwrap();
        assert_ne!(reader.root_ids[&root], id);
        assert_eq!(reader.root_ids[&root], directory(&root).unwrap().1);
    }

    #[test]
    fn linked_projects_root_tracks_its_target_without_a_watch() {
        use std::os::windows::fs::symlink_dir;

        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().join("projects");
        let shared = tmp.path().join("shared/projects");
        fs::create_dir_all(&shared).unwrap();
        start(&shared.join("s.jsonl"), "shared");
        if let Err(err) = symlink_dir(&shared, &root) {
            assert_eq!(err.raw_os_error(), Some(1314));
            return;
        }
        let mut reader = Reader::default();
        // The same canonical path may previously have been watched directly.
        expect_ids(
            &mut reader,
            &[source(&tmp.path().join("shared"))],
            &["shared"],
        );
        let sources = [source(tmp.path())];
        expect_ids(&mut reader, &sources, &["shared"]);
        assert!(reader.watches.is_empty());
        assert!(reader.root_ids.is_empty());
        symlink_dir(&shared, shared.join("cycle")).unwrap();
        start(&shared.join("t.jsonl"), "new");
        expect_ids(&mut reader, &sources, &["shared", "new"]);
        fs::remove_dir(&root).unwrap();
        let other = tmp.path().join("other");
        fs::create_dir(&other).unwrap();
        start(&other.join("s.jsonl"), "other");
        symlink_dir(other, root).unwrap();
        expect_ids(&mut reader, &sources, &["other"]);
        assert!(reader.watches.is_empty());
        assert!(reader.root_ids.is_empty());
    }
}
