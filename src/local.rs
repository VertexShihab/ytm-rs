//! Music files on this computer, as a library of their own: folders the listener
//! added, scanned for audio files, their tags read into an index kept in the data
//! folder (`local.json`) so the next launch shows them at once. A local song is a
//! [`Track`] whose id is `local:<hash of its path>`; playback, covers and lyrics
//! resolve that id back to the file here, so the rest of the app plays it like any
//! other song.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, RwLock};

use serde::{Deserialize, Serialize};

use crate::lyrics::{Lyrics, LyricsSet};
use crate::model::{Link, Thumb, Track};
use crate::stream::Shared;

/// A local song's id starts with this, so nothing asks YouTube Music about it.
pub const PREFIX: &str = "local:";

pub fn is_local(id: &str) -> bool {
    id.starts_with(PREFIX)
}

/// The file formats the library takes: what the decoder can play.
pub const EXTS: [&str; 9] = ["mp3", "m4a", "aac", "flac", "wav", "ogg", "opus", "oga", "webm"];

pub(crate) fn is_audio(path: &Path) -> bool {
    path.extension().and_then(|e| e.to_str()).is_some_and(|e| EXTS.iter().any(|x| e.eq_ignore_ascii_case(x)))
}

/// One song file, as the index keeps it.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Song {
    pub path: PathBuf,
    pub title: String,
    pub artist: String,
    pub album_artist: String,
    pub album: String,
    pub track_nr: Option<u16>,
    pub disc_nr: Option<u16>,
    pub year: Option<u16>,
    pub genre: String,
    pub duration_ms: u64,
    /// The file has a cover in its tags (the picture itself stays in the file).
    pub cover: bool,
    /// When the library first saw it (unix seconds): Recently added's order.
    pub added: u64,
    /// The file's size and modified time when last read, so a rescan only re-reads
    /// what changed.
    size: u64,
    modified: u64,
}

impl Song {
    pub fn id(&self) -> String {
        id_for(&self.path)
    }

    /// The artist an album is filed under.
    pub fn album_artist(&self) -> &str {
        if self.album_artist.is_empty() { &self.artist } else { &self.album_artist }
    }

    pub fn track(&self) -> Track {
        let link = |name: &str| Link { name: name.to_owned(), id: None };
        Track {
            id: self.id(),
            title: self.title.clone(),
            artists: vec![link(if self.artist.is_empty() { crate::tr!("local-unknown-artist") } else { &self.artist })],
            album: (!self.album.is_empty()).then(|| link(&self.album)),
            duration: (self.duration_ms > 0).then_some((self.duration_ms / 1000) as u32),
            thumbs: self
                .cover
                .then(|| Thumb { url: format!("{}{}", crate::images::FILE_COVER, self.id()), width: 544, height: 544 })
                .into_iter()
                .collect(),
            track_nr: self.track_nr,
            ..Default::default()
        }
    }
}

/// A song's id: its path, hashed, so it stays the same across scans and launches.
fn id_for(path: &Path) -> String {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    path.hash(&mut h);
    format!("{PREFIX}{:016x}", h.finish())
}

#[derive(Default, Serialize, Deserialize)]
struct Index {
    folders: Vec<PathBuf>,
    songs: Vec<Song>,
}

struct State {
    /// `local.json` in the data folder.
    file: PathBuf,
    index: Index,
    /// A scan is running: how many files it has read so far.
    scanning: Option<Arc<AtomicUsize>>,
    /// Bumped when the index changes, so the page knows to show the new songs.
    version: u64,
}

static STATE: RwLock<Option<State>> = RwLock::new(None);
/// One scan at a time; a folder added meanwhile scans after it.
static SCAN_LOCK: Mutex<()> = Mutex::new(());

/// Load the index (if any) from the data folder. Called once at startup.
pub fn init(data_dir: &Path) {
    let file = data_dir.join("local.json");
    let index: Index = std::fs::read(&file).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
    log::info!("local library: {} folder(s), {} song(s)", index.folders.len(), index.songs.len());
    *STATE.write().unwrap() = Some(State { file, index, scanning: None, version: 0 });
}

fn write_index(st: &State) {
    let tmp = st.file.with_extension("json.part");
    if let Ok(bytes) = serde_json::to_vec(&st.index)
        && std::fs::write(&tmp, bytes).is_ok()
    {
        let _ = std::fs::rename(&tmp, &st.file);
    }
}

/// The folders in the library, in the order they were added.
pub fn folders() -> Vec<PathBuf> {
    STATE.read().unwrap().as_ref().map(|st| st.index.folders.clone()).unwrap_or_default()
}

/// Every song, most recently added first (the Songs list's own order).
pub fn songs() -> Vec<Song> {
    let mut songs = STATE.read().unwrap().as_ref().map(|st| st.index.songs.clone()).unwrap_or_default();
    songs.sort_by(|a, b| b.added.cmp(&a.added).then_with(|| a.title.to_lowercase().cmp(&b.title.to_lowercase())));
    songs
}

/// Changes whenever the index does.
pub fn version() -> u64 {
    STATE.read().unwrap().as_ref().map_or(0, |st| st.version)
}

/// How many files the running scan has read, while one runs.
pub fn scanning() -> Option<usize> {
    STATE.read().unwrap().as_ref().and_then(|st| st.scanning.as_ref().map(|n| n.load(Ordering::Relaxed)))
}

/// Songs opened from outside the library (a file manager's Open with, a drop on
/// the window): known for this run only, never written to the index, so opening
/// a file doesn't add its folder to the library.
static OPENED: RwLock<Vec<Song>> = RwLock::new(Vec::new());

fn song_by_id(id: &str) -> Option<Song> {
    if let Some(song) = STATE.read().unwrap().as_ref().and_then(|st| st.index.songs.iter().find(|s| s.id() == id).cloned()) {
        return Some(song);
    }
    OPENED.read().unwrap().iter().find(|s| s.id() == id).cloned()
}

/// Play files opened from outside the app: their tags are read on the spot and
/// the queue is returned with where to start. One file queues its whole folder
/// (by name, starting at it) so next/previous walk the folder; several files
/// queue exactly those, in the order given; a folder queues its audio files.
/// `None` when nothing given is a playable file.
pub fn open_paths(paths: &[PathBuf]) -> Option<(Vec<Track>, usize)> {
    let (files, start) = queue_files(paths);
    if files.is_empty() {
        return None;
    }
    log::info!("opening {} local file(s), starting at {}", files.len(), files[start].display());
    let songs = read_songs(&files);
    {
        let mut opened = OPENED.write().unwrap();
        let ids: HashSet<String> = songs.iter().map(Song::id).collect();
        opened.retain(|s| !ids.contains(&s.id()));
        opened.extend(songs.iter().cloned());
        // Only this run's queues need them; don't grow without bound.
        if opened.len() > 5000 {
            let excess = opened.len() - 5000;
            opened.drain(..excess);
        }
    }
    Some((songs.iter().map(Song::track).collect(), start))
}

/// The files an open request queues, and where playback starts in them.
fn queue_files(paths: &[PathBuf]) -> (Vec<PathBuf>, usize) {
    let given: Vec<&PathBuf> = paths.iter().filter(|p| p.is_dir() || (p.is_file() && is_audio(p))).collect();
    // One file: its folder is the queue, as other players do.
    if let [only] = given[..]
        && only.is_file()
        && let Some(parent) = only.parent()
    {
        let mut siblings: Vec<PathBuf> = std::fs::read_dir(parent)
            .map(|rd| rd.flatten().map(|e| e.path()).filter(|p| p.is_file() && is_audio(p)).collect())
            .unwrap_or_default();
        siblings.sort_by_cached_key(|p| p.file_name().map(|n| n.to_string_lossy().to_lowercase()).unwrap_or_default());
        if let Some(start) = siblings.iter().position(|p| p == only) {
            return (siblings, start);
        }
    }
    let mut files: Vec<PathBuf> = Vec::new();
    let mut seen = HashSet::new();
    for path in given {
        if path.is_dir() {
            let mut found = Vec::new();
            walk(path, &mut |p| found.push(p.to_path_buf()));
            found.sort_by_cached_key(|p| p.to_string_lossy().to_lowercase());
            for p in found {
                if seen.insert(p.clone()) {
                    files.push(p);
                }
            }
        } else if seen.insert(path.clone()) {
            files.push(path.clone());
        }
    }
    (files, 0)
}

/// Read every file's tags, a few at a time: a folder queue can be hundreds of
/// files, and playback shouldn't wait on reading them one by one.
fn read_songs(files: &[PathBuf]) -> Vec<Song> {
    let now = crate::unix_secs();
    let read = |path: &PathBuf| {
        let (size, modified) = stamp(path);
        read_song(path, size, modified, now)
    };
    if files.len() < 8 {
        return files.iter().map(read).collect();
    }
    let workers = std::thread::available_parallelism().map_or(4, |n| n.get()).min(8);
    let chunk = files.len().div_ceil(workers);
    std::thread::scope(|scope| {
        let handles: Vec<_> = files.chunks(chunk).map(|part| scope.spawn(move || part.iter().map(read).collect::<Vec<_>>())).collect();
        handles.into_iter().flat_map(|h| h.join().unwrap_or_default()).collect()
    })
}

/// The file a local song plays from, if it's still there.
pub fn path(id: &str) -> Option<PathBuf> {
    song_by_id(id).map(|s| s.path).filter(|p| p.is_file())
}

/// Add a folder and scan it (and everything already in, for files that changed).
/// The scan runs on its own thread; `wake` is called when it lands.
pub fn add_folder(folder: PathBuf, wake: Arc<dyn Fn() + Send + Sync>) {
    {
        let mut guard = STATE.write().unwrap();
        let Some(st) = guard.as_mut() else { return };
        if st.index.folders.contains(&folder) {
            return;
        }
        st.index.folders.push(folder);
        st.version += 1;
        write_index(st);
    }
    rescan(wake);
}

/// Take a folder (and its songs) out of the library. The files stay where they are.
pub fn remove_folder(folder: &Path) {
    let mut guard = STATE.write().unwrap();
    let Some(st) = guard.as_mut() else { return };
    st.index.folders.retain(|f| f != folder);
    let folders = st.index.folders.clone();
    st.index.songs.retain(|s| folders.iter().any(|f| s.path.starts_with(f)));
    st.version += 1;
    write_index(st);
}

/// Scan every folder again, off the UI thread.
pub fn rescan(wake: Arc<dyn Fn() + Send + Sync>) {
    let progress = Arc::new(AtomicUsize::new(0));
    {
        let mut guard = STATE.write().unwrap();
        let Some(st) = guard.as_mut() else { return };
        if st.scanning.is_some() {
            // One is running; it reads the folder list when it starts, and a scan
            // queued behind it picks up anything added since.
        }
        st.scanning = Some(progress.clone());
    }
    std::thread::spawn(move || {
        let _one = SCAN_LOCK.lock().unwrap();
        let (folders, known) = {
            let guard = STATE.read().unwrap();
            match guard.as_ref() {
                Some(st) => (st.index.folders.clone(), st.index.songs.clone()),
                None => return,
            }
        };
        let songs = scan(&folders, &known, &progress);
        log::info!("local library: scanned {} song(s)", songs.len());
        {
            let mut guard = STATE.write().unwrap();
            if let Some(st) = guard.as_mut() {
                // A folder removed while scanning stays removed.
                let folders = st.index.folders.clone();
                st.index.songs = songs.into_iter().filter(|s| folders.iter().any(|f| s.path.starts_with(f))).collect();
                if st.scanning.as_ref().is_some_and(|n| Arc::ptr_eq(n, &progress)) {
                    st.scanning = None;
                }
                st.version += 1;
                write_index(st);
            }
        }
        wake();
    });
}

/// Walk the folders, reading the tags of files that are new or changed since the
/// index last saw them. Songs whose files are gone drop out.
fn scan(folders: &[PathBuf], known: &[Song], progress: &AtomicUsize) -> Vec<Song> {
    let known: HashMap<&Path, &Song> = known.iter().map(|s| (s.path.as_path(), s)).collect();
    let now = crate::unix_secs();
    let mut out = Vec::new();
    let mut seen = HashSet::new();
    for folder in folders {
        walk(folder, &mut |path| {
            if !seen.insert(path.to_path_buf()) {
                return;
            }
            progress.fetch_add(1, Ordering::Relaxed);
            let (size, modified) = stamp(path);
            if let Some(old) = known.get(path)
                && old.size == size
                && old.modified == modified
            {
                out.push((*old).clone());
                return;
            }
            let added = known.get(path).map_or(now, |old| old.added);
            out.push(read_song(path, size, modified, added));
        });
    }
    out
}

fn stamp(path: &Path) -> (u64, u64) {
    let Ok(m) = std::fs::metadata(path) else { return (0, 0) };
    let modified = m.modified().ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map_or(0, |d| d.as_secs());
    (m.len(), modified)
}

/// Every audio file under `dir`, folders first by name so a scan reads in a steady
/// order. Hidden folders are skipped.
fn walk(dir: &Path, each: &mut impl FnMut(&Path)) {
    let Ok(rd) = std::fs::read_dir(dir) else { return };
    let mut entries: Vec<PathBuf> = rd.flatten().map(|e| e.path()).collect();
    entries.sort();
    for path in entries {
        if path.is_dir() {
            let hidden = path.file_name().and_then(|n| n.to_str()).is_some_and(|n| n.starts_with('.'));
            if !hidden {
                walk(&path, each);
            }
        } else if is_audio(&path) {
            each(&path);
        }
    }
}

/// A song from its file's tags, falling back to the file and folder names.
fn read_song(path: &Path, size: u64, modified: u64, added: u64) -> Song {
    let tags = read_tags(path);
    let stem = path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    // "03 - Title" with no title tag: the number is the track, the rest the title.
    let (stem_nr, stem_title) = split_number(&stem);
    let parent = path.parent().and_then(|p| p.file_name()).map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    Song {
        path: path.to_path_buf(),
        title: tags.title.filter(|t| !t.trim().is_empty()).unwrap_or(stem_title),
        artist: tags.artist,
        album_artist: tags.album_artist,
        album: if tags.album.trim().is_empty() { parent } else { tags.album },
        track_nr: tags.track_nr.or(stem_nr),
        disc_nr: tags.disc_nr,
        year: tags.year,
        genre: tags.genre,
        duration_ms: tags.duration_ms,
        cover: tags.cover,
        added,
        size,
        modified,
    }
}

fn split_number(stem: &str) -> (Option<u16>, String) {
    let digits: String = stem.chars().take_while(char::is_ascii_digit).collect();
    if let Ok(n) = digits.parse::<u16>()
        && (1..=3).contains(&digits.len())
    {
        let rest = stem[digits.len()..].trim_start_matches([' ', '-', '.', '_']);
        if !rest.is_empty() {
            return (Some(n), rest.to_owned());
        }
    }
    (None, stem.to_owned())
}

#[derive(Default)]
struct Tags {
    title: Option<String>,
    artist: String,
    album_artist: String,
    album: String,
    track_nr: Option<u16>,
    disc_nr: Option<u16>,
    year: Option<u16>,
    genre: String,
    duration_ms: u64,
    cover: bool,
}

fn read_tags(path: &Path) -> Tags {
    use lofty::prelude::*;
    let Ok(file) = lofty::probe::Probe::open(path).and_then(|p| p.read()) else {
        return Tags::default();
    };
    let mut tags = Tags { duration_ms: file.properties().duration().as_millis() as u64, ..Default::default() };
    let Some(tag) = file.primary_tag().or_else(|| file.first_tag()) else { return tags };
    let text = |v: Option<std::borrow::Cow<'_, str>>| v.map(|s| s.trim().to_owned()).unwrap_or_default();
    tags.title = tag.title().map(|s| s.trim().to_owned());
    tags.artist = text(tag.artist());
    tags.album = text(tag.album());
    tags.genre = text(tag.genre());
    tags.album_artist = tag.get_string(ItemKey::AlbumArtist).map(|s| s.trim().to_owned()).unwrap_or_default();
    tags.track_nr = tag.track().and_then(|n| u16::try_from(n).ok());
    tags.disc_nr = tag.disk().and_then(|n| u16::try_from(n).ok());
    tags.year = tag.date().map(|d| d.year).filter(|y| *y > 0);
    tags.cover = !tag.pictures().is_empty();
    tags
}

/// The cover in a local song's file. Disk work.
pub fn cover(id: &str) -> Option<Vec<u8>> {
    use lofty::prelude::*;
    let path = path(id)?;
    let file = lofty::probe::Probe::open(&path).ok()?.read().ok()?;
    let tag = file.primary_tag().or_else(|| file.first_tag())?;
    let front = tag.pictures().iter().find(|p| p.pic_type() == lofty::picture::PictureType::CoverFront);
    front.or_else(|| tag.pictures().first()).map(|p| p.data().to_vec())
}

/// A local song's audio, as a complete stream buffer for playback.
pub fn open(id: &str) -> Option<Arc<Shared>> {
    let song = song_by_id(id)?;
    let data = std::fs::read(&song.path).ok()?;
    log::info!("{id}: playing the local file {}", song.path.display());
    Some(Shared::from_local_bytes(data, song.duration_ms))
}

/// A local song's lyrics: the `.lrc` beside the file first, then the lyrics tag.
/// `None` when it has neither (the caller then asks the usual sources by name).
pub fn lyrics(id: &str) -> Option<LyricsSet> {
    let song = song_by_id(id)?;
    let dur_ms = song.duration_ms as i32;
    let sidecar = song.path.with_extension("lrc");
    if let Ok(text) = std::fs::read_to_string(&sidecar)
        && let Some(set) = lyrics_set(&text, dur_ms)
    {
        return Some(set);
    }
    let text = embedded_lyrics(&song.path)?;
    lyrics_set(&text, dur_ms)
}

fn lyrics_set(text: &str, dur_ms: i32) -> Option<LyricsSet> {
    let timed = text.lines().any(|l| l.trim_start().starts_with('[') && l.contains(':'));
    let lines = if timed { crate::lyrics::parse_lrc(text, dur_ms) } else { crate::lyrics::parse_plain(text) };
    let lyrics = Lyrics::local(lines)?;
    crate::lyrics::usable(&lyrics).then(|| LyricsSet { sources: vec![lyrics] })
}

fn embedded_lyrics(path: &Path) -> Option<String> {
    use lofty::prelude::*;
    let file = lofty::probe::Probe::open(path).ok()?.read().ok()?;
    let tag = file.primary_tag().or_else(|| file.first_tag())?;
    tag.get_string(ItemKey::Lyrics).or_else(|| tag.get_string(ItemKey::UnsyncLyrics)).map(str::to_owned).filter(|t| !t.trim().is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ids_are_local_and_stable() {
        let a = id_for(Path::new("/music/a.mp3"));
        assert!(is_local(&a));
        assert_eq!(a, id_for(Path::new("/music/a.mp3")));
        assert_ne!(a, id_for(Path::new("/music/b.mp3")));
        assert!(!is_local("dQw4w9WgXcQ"));
    }

    #[test]
    fn numbered_file_names_split() {
        assert_eq!(split_number("03 - Blue Sky"), (Some(3), "Blue Sky".into()));
        assert_eq!(split_number("Blue Sky"), (None, "Blue Sky".into()));
        assert_eq!(split_number("2024 Remix"), (None, "2024 Remix".into()));
    }

    #[test]
    fn audio_extensions_only() {
        assert!(is_audio(Path::new("a.MP3")));
        assert!(is_audio(Path::new("a.flac")));
        assert!(!is_audio(Path::new("a.jpg")));
        assert!(!is_audio(Path::new("a.lrc")));
    }

    /// With `YTM_LOCAL_TEST_DIR` pointing at real music files: every file scans,
    /// tags read, and its decoder produces samples. (The sample library made for
    /// screenshots; not part of the repo.)
    #[test]
    fn real_files_scan_and_decode() {
        let Ok(dir) = std::env::var("YTM_LOCAL_TEST_DIR") else { return };
        let progress = AtomicUsize::new(0);
        let songs = scan(&[PathBuf::from(&dir)], &[], &progress);
        assert!(!songs.is_empty(), "no songs in {dir}");
        for song in &songs {
            assert!(song.duration_ms > 0, "{}: no duration", song.path.display());
            let data = std::fs::read(&song.path).unwrap();
            let shared = Shared::from_local_bytes(data, song.duration_ms);
            let mut dec = crate::stream::decoder(shared, true)
                .unwrap_or_else(|e| panic!("{}: decoder failed: {e}", song.path.display()));
            use rodio::Source;
            let rate = dec.sample_rate().get() as usize;
            let samples: Vec<_> = dec.by_ref().take(rate / 2).collect();
            assert!(samples.len() > rate / 4, "{}: only {} samples", song.path.display(), samples.len());
            assert!(samples.iter().any(|s| s.abs() > 0.01), "{}: silence", song.path.display());
            // Seeking into it works too.
            dec.try_seek(std::time::Duration::from_secs(5)).unwrap_or_else(|e| panic!("{}: seek failed: {e}", song.path.display()));
            println!("ok {} {:?} {}ms cover={}", song.path.display(), song.title, song.duration_ms, song.cover);
        }
    }

    #[test]
    fn opened_files_queue_their_folder() {
        let dir = std::env::temp_dir().join(format!("ytm-open-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("Sub")).unwrap();
        for name in ["b Song.mp3", "A song.flac", "cover.jpg", "Sub/c song.wav"] {
            std::fs::write(dir.join(name), b"not audio").unwrap();
        }
        let names = |files: &[PathBuf]| files.iter().map(|p| p.file_name().unwrap().to_string_lossy().into_owned()).collect::<Vec<_>>();
        // One file: the folder's audio by name, starting at it (subfolders not in).
        let (files, start) = queue_files(&[dir.join("b Song.mp3")]);
        assert_eq!(names(&files), ["A song.flac", "b Song.mp3"]);
        assert_eq!(start, 1);
        // Several files: exactly those, in the order given.
        let (files, start) = queue_files(&[dir.join("b Song.mp3"), dir.join("A song.flac"), dir.join("b Song.mp3")]);
        assert_eq!(names(&files), ["b Song.mp3", "A song.flac"]);
        assert_eq!(start, 0);
        // A folder: its audio, subfolders included.
        let (files, start) = queue_files(std::slice::from_ref(&dir));
        assert_eq!(names(&files), ["A song.flac", "b Song.mp3", "c song.wav"]);
        assert_eq!(start, 0);
        // Nothing playable: no queue, and a normal launch.
        assert!(queue_files(&[dir.join("cover.jpg"), dir.join("gone.mp3")]).0.is_empty());
        assert!(open_paths(&[dir.join("cover.jpg")]).is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn scan_reads_a_folder_and_keeps_added_times() {
        let dir = std::env::temp_dir().join(format!("ytm-local-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("Album")).unwrap();
        // Not real audio: tags fall back to the names, which is what's checked.
        std::fs::write(dir.join("Album/01 - First.mp3"), b"not audio").unwrap();
        std::fs::write(dir.join("Album/02 - Second.flac"), b"not audio").unwrap();
        std::fs::write(dir.join("Album/cover.jpg"), b"not audio").unwrap();
        std::fs::write(dir.join("loose.wav"), b"not audio").unwrap();
        let progress = AtomicUsize::new(0);
        let songs = scan(std::slice::from_ref(&dir), &[], &progress);
        assert_eq!(songs.len(), 3);
        let first = songs.iter().find(|s| s.title == "First").unwrap();
        assert_eq!(first.track_nr, Some(1));
        assert_eq!(first.album, "Album");
        // A rescan keeps what it knows (added times included).
        let again = scan(std::slice::from_ref(&dir), &songs, &progress);
        assert_eq!(again.len(), 3);
        assert!(again.iter().all(|s| songs.iter().any(|o| o.path == s.path && o.added == s.added)));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
