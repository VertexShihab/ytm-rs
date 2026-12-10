//! Library › Local: music files in folders on this computer. Songs, Albums,
//! Artists and Folders over the index in `local.rs`; playing goes through the
//! usual queue, so the player bar, shuffle and repeat are the app's own.

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::Arc;

use egui::{Rect, RichText, Sense, Ui, pos2, vec2};

use super::pages::Rows;
use super::widgets::{self, chip, icon_at, named, paint_cover, pill, track_row};
use super::{Action, App};
use crate::local::{self, Song};
use crate::model::{Thumb, Track};
use crate::theme::{self, icon};

#[derive(Clone, Copy, PartialEq, Default)]
enum View {
    #[default]
    Songs,
    Albums,
    Artists,
    Folders,
}

#[derive(Clone, Copy, PartialEq, Default)]
enum Sort {
    #[default]
    Added,
    Title,
    Artist,
    Album,
    Duration,
}

impl Sort {
    const ALL: [Self; 5] = [Self::Added, Self::Title, Self::Artist, Self::Album, Self::Duration];

    fn label(self) -> &'static str {
        match self {
            Self::Added => crate::tr!("ui-recently-added"),
            Self::Title => crate::tr!("ui-title"),
            Self::Artist => crate::tr!("ui-artist"),
            Self::Album => crate::tr!("ui-album"),
            Self::Duration => crate::tr!("ui-duration"),
        }
    }
}

/// An album as the library files it: its name and the artist it's under.
#[derive(Clone, PartialEq)]
struct AlbumKey {
    album: String,
    artist: String,
}

/// An album's card, as the grid draws it.
struct AlbumCard {
    key: AlbumKey,
    cover: Vec<Thumb>,
    subtitle: String,
}

/// An artist's row, as the list draws it.
struct ArtistRow {
    name: String,
    albums: usize,
    songs: usize,
    cover: Vec<Thumb>,
}

/// Which opened list a cached detail belongs to.
#[derive(Clone, PartialEq)]
enum DetailKey {
    Album(AlbumKey),
    Artist(String),
    Folder(PathBuf),
}

/// A derived view kept with the key it was built from: library version and
/// search text, plus whatever else the view depends on.
type Cached<T> = Option<((u64, String), Arc<T>)>;
type CachedSongs = Arc<(Vec<Song>, Vec<Track>)>;

#[derive(Default)]
pub struct State {
    view: View,
    sort: Sort,
    query: String,
    /// The album, artist or folder opened from its list, if any.
    album: Option<AlbumKey>,
    artist: Option<String>,
    folder: Option<PathBuf>,
    /// The index as last read, and its version then.
    songs: Arc<Vec<Song>>,
    version: u64,
    loaded: bool,
    // Derived views, each kept until what it depends on changes: the page
    // redraws every frame while scrolling, and re-filtering, re-sorting and
    // re-grouping the whole library per frame cost more than the frame.
    shown: Cached<Vec<Song>>,
    sorted: Option<((u64, String, Sort), CachedSongs)>,
    counts: Option<(u64, usize, usize)>,
    albums: Cached<Vec<AlbumCard>>,
    artists: Cached<Vec<ArtistRow>>,
    detail: Option<((u64, String, DetailKey), CachedSongs)>,
    folder_counts: Option<(u64, Arc<Vec<usize>>)>,
}

impl State {
    fn sync(&mut self) {
        let version = local::version();
        if !self.loaded || version != self.version {
            self.songs = Arc::new(local::songs());
            self.version = version;
            self.loaded = true;
        }
    }

    /// The songs the search leaves, in index order.
    fn shown(&mut self) -> Arc<Vec<Song>> {
        let key = (self.version, self.query.clone());
        if let Some((k, shown)) = &self.shown
            && *k == key
        {
            return shown.clone();
        }
        let query = words(&self.query);
        let shown = if query.is_empty() {
            self.songs.clone()
        } else {
            Arc::new(self.songs.iter().filter(|s| matches(s, &query)).cloned().collect())
        };
        self.shown = Some((key, shown.clone()));
        shown
    }

    /// The shown songs in the picked sort, with their tracks for the rows.
    fn sorted_songs(&mut self) -> Arc<(Vec<Song>, Vec<Track>)> {
        let key = (self.version, self.query.clone(), self.sort);
        if let Some((k, sorted)) = &self.sorted
            && *k == key
        {
            return sorted.clone();
        }
        let songs = sorted((*self.shown()).clone(), self.sort);
        let sorted = Arc::new((songs.clone(), tracks(&songs)));
        self.sorted = Some((key, sorted.clone()));
        sorted
    }

    /// How many albums and artists the whole library has, for the counts line.
    fn counts(&mut self) -> (usize, usize) {
        if let Some((version, albums, artists)) = self.counts
            && version == self.version
        {
            return (albums, artists);
        }
        let counts = (album_keys(&self.songs).len(), artist_names(&self.songs).len());
        self.counts = Some((self.version, counts.0, counts.1));
        counts
    }

    fn album_cards(&mut self) -> Arc<Vec<AlbumCard>> {
        let key = (self.version, self.query.clone());
        if let Some((k, cards)) = &self.albums
            && *k == key
        {
            return cards.clone();
        }
        let shown = self.shown();
        let mut by_key: HashMap<(&str, &str), Vec<&Song>> = HashMap::new();
        for s in shown.iter() {
            by_key.entry((&s.album, s.album_artist())).or_default().push(s);
        }
        let cards: Vec<AlbumCard> = album_keys(&shown)
            .into_iter()
            .map(|key| {
                let list = by_key.get(&(key.album.as_str(), key.artist.as_str())).map(Vec::as_slice).unwrap_or_default();
                let cover = list.iter().find(|s| s.cover).map(|s| s.track().thumbs).unwrap_or_default();
                let year = list.iter().filter_map(|s| s.year).min();
                let subtitle = match year {
                    Some(y) if !key.artist.is_empty() => format!("{} · {y}", key.artist),
                    _ => key.artist.clone(),
                };
                AlbumCard { key, cover, subtitle }
            })
            .collect();
        let cards = Arc::new(cards);
        self.albums = Some((key, cards.clone()));
        cards
    }

    fn artist_rows(&mut self) -> Arc<Vec<ArtistRow>> {
        let key = (self.version, self.query.clone());
        if let Some((k, rows)) = &self.artists
            && *k == key
        {
            return rows.clone();
        }
        let shown = self.shown();
        let rows: Vec<ArtistRow> = artist_names(&shown)
            .into_iter()
            .map(|name| {
                let mine: Vec<&Song> = shown.iter().filter(|s| s.album_artist() == name || s.artist == name).collect();
                let albums: HashSet<(&str, &str)> = mine.iter().map(|s| (s.album.as_str(), s.album_artist())).collect();
                let cover = mine.iter().find(|s| s.cover).map(|s| s.track().thumbs).unwrap_or_default();
                ArtistRow { name, albums: albums.len(), songs: mine.len(), cover }
            })
            .collect();
        let rows = Arc::new(rows);
        self.artists = Some((key, rows.clone()));
        rows
    }

    /// An opened album, artist or folder's songs in playing order, with tracks.
    fn detail_songs(&mut self, which: DetailKey) -> Arc<(Vec<Song>, Vec<Track>)> {
        let key = (self.version, self.query.clone(), which);
        if let Some((k, detail)) = &self.detail
            && *k == key
        {
            return detail.clone();
        }
        let shown = self.shown();
        let songs = match &key.2 {
            DetailKey::Album(album) => album_order(shown.iter().filter(|s| s.album == album.album && s.album_artist() == album.artist).cloned().collect()),
            DetailKey::Artist(name) => album_order(shown.iter().filter(|s| &s.artist == name || s.album_artist() == name).cloned().collect()),
            DetailKey::Folder(folder) => sorted(shown.iter().filter(|s| s.path.starts_with(folder)).cloned().collect(), Sort::Album),
        };
        let detail = Arc::new((songs.clone(), tracks(&songs)));
        self.detail = Some((key, detail.clone()));
        detail
    }

    fn folder_song_counts(&mut self, folders: &[PathBuf]) -> Arc<Vec<usize>> {
        if let Some((version, counts)) = &self.folder_counts
            && *version == self.version
            && counts.len() == folders.len()
        {
            return counts.clone();
        }
        let counts: Arc<Vec<usize>> = Arc::new(folders.iter().map(|f| self.songs.iter().filter(|s| s.path.starts_with(f)).count()).collect());
        self.folder_counts = Some((self.version, counts.clone()));
        counts
    }
}

fn wake(ctx: &egui::Context) -> Arc<dyn Fn() + Send + Sync> {
    let ctx = ctx.clone();
    Arc::new(move || ctx.request_repaint())
}

fn pick_folder(ctx: &egui::Context) {
    let ctx = ctx.clone();
    std::thread::spawn(move || {
        if let Some(dir) = rfd::FileDialog::new().set_title(crate::tr!("local-add-folder")).pick_folder() {
            local::add_folder(dir, wake(&ctx));
            ctx.request_repaint();
        }
    });
}

/// Whether a song matches every word of the search, accents aside.
fn matches(song: &Song, words: &[String]) -> bool {
    if words.is_empty() {
        return true;
    }
    let hay = format!("{} {} {} {} {}", song.title, song.artist, song.album_artist(), song.album, song.genre).to_lowercase();
    words.iter().all(|w| hay.contains(w))
}

fn words(query: &str) -> Vec<String> {
    query.to_lowercase().split_whitespace().map(str::to_owned).collect()
}

fn sorted(mut songs: Vec<Song>, sort: Sort) -> Vec<Song> {
    let key = |s: &Song| s.title.to_lowercase();
    match sort {
        // The index already comes most recently added first.
        Sort::Added => {}
        Sort::Title => songs.sort_by_cached_key(key),
        Sort::Artist => songs.sort_by_cached_key(|s| (s.artist.to_lowercase(), s.album.to_lowercase(), s.disc_nr.unwrap_or(0), s.track_nr.unwrap_or(0))),
        Sort::Album => songs.sort_by_cached_key(|s| (s.album.to_lowercase(), s.disc_nr.unwrap_or(0), s.track_nr.unwrap_or(0))),
        Sort::Duration => songs.sort_by_key(|s| s.duration_ms),
    }
    songs
}

/// An album's songs in playing order.
fn album_order(mut songs: Vec<Song>) -> Vec<Song> {
    songs.sort_by_cached_key(|s| (s.disc_nr.unwrap_or(0), s.track_nr.unwrap_or(u16::MAX), s.title.to_lowercase()));
    songs
}

fn tracks(songs: &[Song]) -> Vec<Track> {
    songs.iter().map(Song::track).collect()
}

pub(super) fn draw(app: &mut App, ui: &mut Ui, rows: &Rows) {
    app.local.sync();
    let folders = local::folders();
    let scanning = local::scanning();
    if scanning.is_some() {
        ui.ctx().request_repaint_after(std::time::Duration::from_millis(250));
    }
    if folders.is_empty() {
        empty(app, ui, scanning.is_some());
        return;
    }
    let shown = app.local.shown();

    // Buttons: play the lot, add and rescan folders, and the search on the right.
    ui.horizontal(|ui| {
        if !shown.is_empty() {
            if pill(ui, crate::tr!("ui-play"), Some(icon::PLAY), true).clicked() {
                let sorted = app.local.sorted_songs();
                app.actions.push(Action::Play(sorted.1.clone(), 0));
            }
            if pill(ui, crate::tr!("ui-shuffle"), Some(icon::SHUFFLE), false).clicked() {
                app.actions.push(Action::Shuffle(tracks(&shown)));
            }
        }
        if pill(ui, crate::tr!("local-add-folder"), Some(icon::FOLDER_OPEN), shown.is_empty()).clicked() {
            pick_folder(ui.ctx());
        }
        if pill(ui, crate::tr!("local-rescan"), Some(icon::HISTORY), false).clicked() {
            local::rescan(wake(ui.ctx()));
        }
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            search_box(ui, &mut app.local.query);
            if app.local.view == View::Songs && app.local.album.is_none() && app.local.artist.is_none() && app.local.folder.is_none() {
                sort_pill(ui, &mut app.local.sort);
            }
        });
    });
    ui.add_space(6.0);
    let (albums, artists) = app.local.counts();
    let mut line = crate::tr!("local-counts", songs = app.local.songs.len(), albums = albums, artists = artists);
    if let Some(n) = scanning {
        line = format!("{line} · {}", crate::tr!("local-scanning", count = n));
    }
    ui.label(RichText::new(line).font(theme::regular(13.0)).color(theme::text_dim()));
    ui.add_space(12.0);

    // An opened album, artist or folder stands in place of the lists.
    if let Some(key) = app.local.album.clone() {
        let detail = app.local.detail_songs(DetailKey::Album(key.clone()));
        detail_page(app, ui, rows, &key.album, &key.artist, &detail, true);
        return;
    }
    if let Some(name) = app.local.artist.clone() {
        let detail = app.local.detail_songs(DetailKey::Artist(name.clone()));
        detail_page(app, ui, rows, &name, "", &detail, false);
        return;
    }
    if let Some(folder) = app.local.folder.clone() {
        let detail = app.local.detail_songs(DetailKey::Folder(folder.clone()));
        let title = folder.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| folder.display().to_string());
        detail_page(app, ui, rows, &title, &folder.display().to_string(), &detail, false);
        return;
    }

    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing.x = 10.0;
        for (view, label) in [
            (View::Songs, crate::tr!("nav-songs")),
            (View::Albums, crate::tr!("nav-albums")),
            (View::Artists, crate::tr!("nav-artists")),
            (View::Folders, crate::tr!("local-folders")),
        ] {
            if chip(ui, label, app.local.view == view).clicked() {
                app.local.view = view;
            }
        }
    });
    ui.add_space(14.0);

    match app.local.view {
        View::Songs => {
            let sorted = app.local.sorted_songs();
            if sorted.0.is_empty() {
                none_found(ui, scanning.is_some());
            } else {
                song_list(app, ui, rows, &sorted.0, &sorted.1, true, false);
            }
        }
        View::Albums => {
            let cards = app.local.album_cards();
            album_grid(app, ui, &cards);
        }
        View::Artists => {
            let artist_rows = app.local.artist_rows();
            artist_list(app, ui, &artist_rows);
        }
        View::Folders => {
            let counts = app.local.folder_song_counts(&folders);
            folder_list(app, ui, &folders, &counts);
        }
    }
}

/// Nothing in the library yet: what Local is, and the way in.
fn empty(_app: &mut App, ui: &mut Ui, scanning: bool) {
    ui.add_space(48.0);
    ui.vertical_centered(|ui| {
        let (rect, _) = ui.allocate_exact_size(vec2(56.0, 56.0), Sense::hover());
        icon_at(ui, rect.center(), icon::MUSIC, 52.0, theme::text_dim());
        ui.add_space(16.0);
        ui.label(RichText::new(crate::tr!("local-empty-title")).font(theme::bold(20.0)).color(theme::text()));
        ui.add_space(8.0);
        ui.add(egui::Label::new(RichText::new(crate::tr!("local-empty-text")).color(theme::text_dim())).wrap());
        ui.add_space(18.0);
        if pill(ui, crate::tr!("local-add-folder"), Some(icon::FOLDER_OPEN), true).clicked() {
            pick_folder(ui.ctx());
        }
        if scanning {
            ui.add_space(12.0);
            ui.label(RichText::new(crate::tr!("local-scanning", count = local::scanning().unwrap_or(0))).color(theme::text_dim()));
        }
    });
}

fn none_found(ui: &mut Ui, scanning: bool) {
    ui.add_space(20.0);
    let text = if scanning { crate::tr!("local-scanning", count = local::scanning().unwrap_or(0)) } else { crate::tr!("nav-no-results").to_owned() };
    ui.label(RichText::new(text).color(theme::text_dim()));
}

/// The search box, as the song lists' own find box looks.
fn search_box(ui: &mut Ui, query: &mut String) {
    let w = 260.0f32.min(ui.available_width());
    let (rect, field) = ui.allocate_exact_size(vec2(w, 38.0), Sense::click());
    let field = field.on_hover_cursor(egui::CursorIcon::Text);
    ui.painter().rect_filled(rect, 19.0, theme::glass(0.09));
    icon_at(ui, pos2(rect.left() + 18.0, rect.center().y), icon::SEARCH, 15.0, theme::text_dim());
    let clearable = !query.is_empty();
    let end = rect.right() - if clearable { 36.0 } else { 12.0 };
    let inner = Rect::from_min_max(pos2(rect.left() + 34.0, rect.top() + 3.0), pos2((end).max(rect.left() + 60.0), rect.bottom() - 3.0));
    let edit = ui
        .new_child(egui::UiBuilder::new().id_salt("local-search").max_rect(inner).layout(egui::Layout::left_to_right(egui::Align::Center)))
        .add(
            egui::TextEdit::singleline(query)
                .hint_text(RichText::new(crate::tr!("local-search")).color(theme::text_faint()))
                .font(theme::regular(14.0))
                .frame(egui::Frame::NONE)
                .align(egui::Align2::LEFT_CENTER)
                .desired_width(inner.width()),
        );
    if clearable {
        let x = Rect::from_center_size(pos2(rect.right() - 19.0, rect.center().y), vec2(26.0, 26.0));
        let resp = named(ui.interact(x, ui.scope_id().with("local-search-clear"), Sense::click()), crate::tr!("settings-clear")).on_hover_cursor(egui::CursorIcon::PointingHand);
        if resp.hovered() {
            ui.painter().circle_filled(x.center(), 13.0, theme::glass(0.10));
        }
        icon_at(ui, x.center(), icon::X, 14.0, theme::text_dim());
        if resp.clicked() {
            query.clear();
            edit.request_focus();
        }
    }
    if field.clicked() {
        edit.request_focus();
    }
}

fn sort_pill(ui: &mut Ui, sort: &mut Sort) {
    let label = if *sort == Sort::Added { crate::tr!("ui-sort").to_owned() } else { crate::tr!("ui-sort-by", name = sort.label()) };
    let resp = pill(ui, &label, None, false);
    widgets::menu_popup(&resp).show(|ui| {
        widgets::menu_body(ui, 190.0);
        for s in Sort::ALL {
            if widgets::menu_choice(ui, s.label(), s == *sort) {
                *sort = s;
            }
        }
    });
}

/// Song rows; clicking one plays the list from it. `numbered`: track numbers
/// instead of covers' row numbers (an album).
fn song_list(app: &mut App, ui: &mut Ui, rows: &Rows, songs: &[Song], list: &[Track], show_album: bool, numbered: bool) {
    widgets::visible_rows(ui, songs.len(), |ui, k| {
        let t = &list[k];
        ui.push_id(&t.id, |ui| {
            let number = numbered.then(|| songs[k].track_nr.map(|n| n as usize)).flatten();
            let o = rows.opts(&app.liked, t, number, show_album);
            if track_row(ui, t, &o, &mut app.actions).clicked() {
                app.actions.push(Action::Play(list.to_vec(), k));
            }
        });
    });
}

/// An opened album, artist or folder: its name, Play and Shuffle, its songs.
fn detail_page(app: &mut App, ui: &mut Ui, rows: &Rows, title: &str, subtitle: &str, detail: &(Vec<Song>, Vec<Track>), numbered: bool) {
    let (songs, list) = (&detail.0, &detail.1);
    ui.horizontal(|ui| {
        if pill(ui, crate::tr!("local-back"), Some(icon::CHEVRON_LEFT), false).clicked() {
            app.local.album = None;
            app.local.artist = None;
            app.local.folder = None;
        }
        if !songs.is_empty() {
            if pill(ui, crate::tr!("ui-play"), Some(icon::PLAY), true).clicked() {
                app.actions.push(Action::Play(list.to_vec(), 0));
            }
            if pill(ui, crate::tr!("ui-shuffle"), Some(icon::SHUFFLE), false).clicked() {
                app.actions.push(Action::Shuffle(tracks(songs)));
            }
        }
    });
    ui.add_space(14.0);
    ui.horizontal(|ui| {
        if let Some(first) = songs.iter().find(|s| s.cover) {
            let (rect, _) = ui.allocate_exact_size(vec2(120.0, 120.0), Sense::hover());
            paint_cover(ui, rect, &first.track().thumbs, 10.0, 1.0);
            ui.add_space(16.0);
        }
        ui.vertical(|ui| {
            ui.add_space(8.0);
            ui.label(RichText::new(title).font(theme::bold(26.0)).color(theme::text()));
            if !subtitle.is_empty() {
                ui.add_space(4.0);
                ui.label(RichText::new(subtitle).font(theme::regular(14.5)).color(theme::text_dim()));
            }
            ui.add_space(4.0);
            let year = songs.iter().filter_map(|s| s.year).min();
            let mut line = crate::tr!("local-song-count", count = songs.len());
            if let Some(y) = year {
                line = format!("{line} · {y}");
            }
            ui.label(RichText::new(line).font(theme::regular(13.0)).color(theme::text_dim()));
        });
    });
    ui.add_space(16.0);
    if songs.is_empty() {
        none_found(ui, false);
    } else {
        song_list(app, ui, rows, songs, list, !numbered, numbered);
    }
}

fn album_keys(songs: &[Song]) -> Vec<AlbumKey> {
    let mut seen: HashSet<(&str, &str)> = HashSet::new();
    let mut keys: Vec<AlbumKey> = Vec::new();
    for s in songs {
        if seen.insert((&s.album, s.album_artist())) {
            keys.push(AlbumKey { album: s.album.clone(), artist: s.album_artist().to_owned() });
        }
    }
    keys.sort_by_cached_key(|k| (k.album.to_lowercase(), k.artist.to_lowercase()));
    keys
}

fn artist_names(songs: &[Song]) -> Vec<String> {
    let mut names: Vec<String> = songs.iter().map(|s| s.album_artist().to_owned()).filter(|n| !n.is_empty()).collect();
    names.sort_by_cached_key(|n| n.to_lowercase());
    names.dedup();
    names
}

/// Which rows of a uniform list are on screen, as (first, last): the rest is
/// empty space of the same height, so a long grid scrolls like a short one.
fn visible_range(ui: &Ui, rows: usize, row_h: f32) -> (usize, usize) {
    let top = ui.cursor().top();
    let clip = ui.clip_rect();
    let first = (((clip.top() - top) / row_h).floor().max(0.0) as usize).min(rows);
    let last = ((((clip.bottom() - top) / row_h).ceil().max(0.0)) as usize + 1).clamp(first, rows);
    (first, last)
}

fn album_grid(app: &mut App, ui: &mut Ui, cards: &[AlbumCard]) {
    if cards.is_empty() {
        none_found(ui, local::scanning().is_some());
        return;
    }
    const W: f32 = 180.0;
    const GAP: f32 = 20.0;
    const ROW_GAP: f32 = 22.0;
    let cols = (((ui.available_width() + GAP) / (W + GAP)).floor() as usize).max(1);
    let rows = cards.len().div_ceil(cols);
    let card_h = W + 58.0;
    let (first, last) = visible_range(ui, rows, card_h + ROW_GAP);
    let spacing_y = ui.spacing().item_spacing.y;
    ui.spacing_mut().item_spacing.y = 0.0;
    ui.add_space(first as f32 * (card_h + ROW_GAP));
    for row in first..last {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = GAP;
            for card in &cards[row * cols..((row + 1) * cols).min(cards.len())] {
                if album_card(ui, W, &card.cover, &card.key.album, &card.subtitle) {
                    app.local.album = Some(card.key.clone());
                }
            }
        });
        if row + 1 < rows {
            ui.add_space(ROW_GAP);
        }
    }
    if last < rows {
        ui.add_space((rows - last) as f32 * (card_h + ROW_GAP) - ROW_GAP);
    }
    ui.spacing_mut().item_spacing.y = spacing_y;
}

/// An album's card, as the Library grids' cards look: cover, title, artist.
fn album_card(ui: &mut Ui, width: f32, thumbs: &[Thumb], title: &str, subtitle: &str) -> bool {
    let (rect, resp) = ui.allocate_exact_size(vec2(width, width + 58.0), Sense::click());
    if !ui.is_rect_visible(rect) {
        return false;
    }
    let resp = named(resp, title).on_hover_cursor(egui::CursorIcon::PointingHand);
    let cover = Rect::from_min_size(rect.min, vec2(width, width));
    if resp.hovered() {
        ui.painter().rect_filled(rect.expand(6.0), 12.0, theme::glass(0.06));
    }
    paint_cover(ui, cover, thumbs, 10.0, if resp.hovered() { 1.04 } else { 1.0 });
    let t = widgets::galley(ui, title, theme::semibold(14.5), theme::text(), width);
    ui.painter().galley(pos2(rect.left(), cover.bottom() + 10.0), t, theme::text());
    if !subtitle.is_empty() {
        let s = widgets::galley(ui, subtitle, theme::regular(13.0), theme::text_dim(), width);
        ui.painter().galley(pos2(rect.left(), cover.bottom() + 32.0), s, theme::text_dim());
    }
    resp.clicked()
}

fn artist_list(app: &mut App, ui: &mut Ui, rows: &[ArtistRow]) {
    if rows.is_empty() {
        none_found(ui, local::scanning().is_some());
        return;
    }
    let gap = ui.spacing().item_spacing.y;
    let (first, last) = visible_range(ui, rows.len(), 64.0 + gap);
    ui.spacing_mut().item_spacing.y = 0.0;
    ui.add_space(first as f32 * (64.0 + gap));
    for (i, row) in rows.iter().enumerate().take(last).skip(first) {
        let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 64.0), Sense::click());
        let resp = named(resp, &row.name).on_hover_cursor(egui::CursorIcon::PointingHand);
        if resp.hovered() {
            ui.painter().rect_filled(rect, 10.0, theme::glass(0.06));
        }
        let pic = Rect::from_center_size(pos2(rect.left() + 32.0, rect.center().y), vec2(48.0, 48.0));
        paint_cover(ui, pic, &row.cover, 24.0, 1.0);
        let t = widgets::galley(ui, &row.name, theme::semibold(15.0), theme::text(), rect.width() - 90.0);
        ui.painter().galley(pos2(rect.left() + 72.0, rect.center().y - 20.0), t, theme::text());
        let line = crate::tr!("local-artist-counts", albums = row.albums, songs = row.songs);
        let s = widgets::galley(ui, &line, theme::regular(13.0), theme::text_dim(), rect.width() - 90.0);
        ui.painter().galley(pos2(rect.left() + 72.0, rect.center().y + 4.0), s, theme::text_dim());
        if resp.clicked() {
            app.local.artist = Some(row.name.clone());
        }
        if i + 1 < rows.len() {
            ui.add_space(gap);
        }
    }
    if last < rows.len() {
        ui.add_space((rows.len() - last) as f32 * (64.0 + gap) - gap);
    }
    ui.spacing_mut().item_spacing.y = gap;
}

fn folder_list(app: &mut App, ui: &mut Ui, folders: &[PathBuf], counts: &[usize]) {
    for (folder, count) in folders.iter().zip(counts) {
        let name = folder.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| folder.display().to_string());
        ui.horizontal(|ui| {
            let (rect, resp) = ui.allocate_exact_size(vec2((ui.available_width() - 130.0).max(200.0), 64.0), Sense::click());
            let resp = named(resp, &name).on_hover_cursor(egui::CursorIcon::PointingHand);
            if resp.hovered() {
                ui.painter().rect_filled(rect, 10.0, theme::glass(0.06));
            }
            icon_at(ui, pos2(rect.left() + 28.0, rect.center().y), icon::FOLDER_OPEN, 26.0, theme::text_dim());
            let t = widgets::galley(ui, &name, theme::semibold(15.0), theme::text(), rect.width() - 80.0);
            ui.painter().galley(pos2(rect.left() + 56.0, rect.center().y - 20.0), t, theme::text());
            let line = format!("{} · {}", folder.display(), crate::tr!("local-song-count", count = count));
            let s = widgets::galley(ui, &line, theme::regular(13.0), theme::text_dim(), rect.width() - 80.0);
            ui.painter().galley(pos2(rect.left() + 56.0, rect.center().y + 4.0), s, theme::text_dim());
            if resp.clicked() {
                app.local.folder = Some(folder.clone());
            }
            if pill(ui, crate::tr!("local-remove-folder"), Some(icon::TRASH_2), false).clicked() {
                local::remove_folder(folder);
            }
        });
        ui.add_space(4.0);
    }
}

#[cfg(test)]
mod perf_bench {
    use super::*;
    use std::time::Instant;

    fn fixture() -> Vec<Song> {
        // 3000 songs, 300 albums, 150 artists: a big but ordinary library.
        // Built through JSON: Song's size/modified fields are private to local.rs.
        (0..3000)
            .map(|i| {
                serde_json::from_value(serde_json::json!({
                    "path": format!("/music/artist{:03}/album{:03}/{:02} - track {}.mp3", i / 20, i / 10, i % 10 + 1, i),
                    "title": format!("Moon River Session Number {i} (Remastered)"),
                    "artist": format!("Artist {:03} and The Long Band Name", i / 20),
                    "album_artist": "",
                    "album": format!("Album {:03} - The Complete Recordings", i / 10),
                    "track_nr": i % 10 + 1,
                    "disc_nr": 1,
                    "year": 1990 + (i % 35),
                    "genre": "Alternative Rock",
                    "duration_ms": 180_000 + (i % 240) * 1000,
                    "cover": true,
                    "added": 1_700_000_000u64 + i as u64,
                    "size": 0,
                    "modified": 0,
                }))
                .unwrap()
            })
            .collect()
    }

    fn bench(name: &str, iters: u32, mut f: impl FnMut()) {
        f();
        let mut times: Vec<f64> = (0..iters)
            .map(|_| {
                let t = Instant::now();
                f();
                t.elapsed().as_secs_f64() * 1000.0
            })
            .collect();
        times.sort_by(|a, b| a.total_cmp(b));
        println!("PERF {name}: median {:.3} ms  min {:.3} ms", times[times.len() / 2], times[0]);
    }

    #[test]
    #[ignore]
    fn perf_local_page() {
        let all = fixture();
        bench("clone_all", 50, || {
            std::hint::black_box(all.clone());
        });
        bench("filter_no_query", 50, || {
            let q = words("");
            std::hint::black_box(all.iter().filter(|s| matches(s, &q)).cloned().collect::<Vec<_>>());
        });
        bench("filter_search_moon", 50, || {
            let q = words("moon river");
            std::hint::black_box(all.iter().filter(|s| matches(s, &q)).cloned().collect::<Vec<_>>());
        });
        bench("counts_albums_artists", 20, || {
            std::hint::black_box((album_keys(&all).len(), artist_names(&all).len()));
        });
        for (name, sort) in [("added", Sort::Added), ("title", Sort::Title), ("artist", Sort::Artist), ("album", Sort::Album), ("duration", Sort::Duration)] {
            bench(&format!("sorted_{name}"), 20, || {
                std::hint::black_box(sorted(all.clone(), sort));
            });
        }
        bench("tracks_all", 50, || {
            std::hint::black_box(tracks(&all));
        });
        bench("album_grid_prep", 20, || {
            let keys = album_keys(&all);
            let mut by_key: HashMap<(String, String), Vec<&Song>> = HashMap::new();
            for s in &all {
                by_key.entry((s.album.clone(), s.album_artist().to_owned())).or_default().push(s);
            }
            std::hint::black_box((keys, by_key));
        });
        bench("artist_list_prep", 5, || {
            let names = artist_names(&all);
            let mut total = 0;
            for name in &names {
                let mine: Vec<&Song> = all.iter().filter(|s| s.album_artist() == name || &s.artist == name).collect();
                total += album_keys(&mine.iter().map(|s| (*s).clone()).collect::<Vec<_>>()).len() + mine.len();
            }
            std::hint::black_box(total);
        });
        bench("detail_prep", 50, || {
            std::hint::black_box(album_order(all.iter().filter(|s| s.album == "Album 042 - The Complete Recordings").cloned().collect()));
        });
        // Whole per-frame prep as draw() does it today, Songs view, no query.
        bench("frame_prep_songs", 20, || {
            let all2 = all.clone();
            let q = words("");
            let shown: Vec<Song> = all2.iter().filter(|s| matches(s, &q)).cloned().collect();
            let _counts = (album_keys(&all2).len(), artist_names(&all2).len());
            let songs = sorted(shown, Sort::Title);
            std::hint::black_box(tracks(&songs));
        });
        // The same frame prep through the derived-view caches, warm: what a
        // scroll frame pays now.
        let songs_arc = Arc::new(all.clone());
        let mut state = State { songs: songs_arc.clone(), version: 1, loaded: true, sort: Sort::Title, ..Default::default() };
        let _ = (state.shown(), state.counts(), state.sorted_songs(), state.album_cards(), state.artist_rows());
        bench("frame_prep_songs_cached", 200, || {
            std::hint::black_box((state.shown(), state.counts(), state.sorted_songs()));
        });
        bench("frame_prep_albums_cached", 200, || {
            std::hint::black_box((state.shown(), state.counts(), state.album_cards()));
        });
        bench("frame_prep_artists_cached", 200, || {
            std::hint::black_box((state.shown(), state.counts(), state.artist_rows()));
        });
        // Cold: a keystroke or sort change recomputes once.
        bench("frame_prep_songs_cold_cache", 20, || {
            let mut fresh = State { songs: songs_arc.clone(), version: 1, loaded: true, sort: Sort::Title, ..Default::default() };
            std::hint::black_box((fresh.shown(), fresh.counts(), fresh.sorted_songs()));
        });
        bench("search_keystroke_cold_cache", 20, || {
            let mut fresh = State { songs: songs_arc.clone(), version: 1, loaded: true, sort: Sort::Title, query: "moon river".into(), ..Default::default() };
            std::hint::black_box(fresh.sorted_songs());
        });
        bench("frame_prep_albums", 20, || {
            let all2 = all.clone();
            let q = words("");
            let shown: Vec<Song> = all2.iter().filter(|s| matches(s, &q)).cloned().collect();
            let _counts = (album_keys(&all2).len(), artist_names(&all2).len());
            let keys = album_keys(&shown);
            let mut by_key: HashMap<(String, String), Vec<&Song>> = HashMap::new();
            for s in &shown {
                by_key.entry((s.album.clone(), s.album_artist().to_owned())).or_default().push(s);
            }
            std::hint::black_box((keys, by_key));
        });
    }
}
