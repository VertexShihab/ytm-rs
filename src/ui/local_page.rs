//! Library › Local: music files in folders on this computer. Songs, Albums,
//! Artists and Folders over the index in `local.rs`; playing goes through the
//! usual queue, so the player bar, shuffle and repeat are the app's own.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;

use egui::{Rect, RichText, Sense, Ui, pos2, vec2};

use super::pages::Rows;
use super::widgets::{self, chip, icon_at, named, paint_cover, pill, track_row};
use super::{Action, App};
use crate::local::{self, Song};
use crate::model::Track;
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
    songs: Vec<Song>,
    version: u64,
    loaded: bool,
}

impl State {
    fn sync(&mut self) {
        let version = local::version();
        if !self.loaded || version != self.version {
            self.songs = local::songs();
            self.version = version;
            self.loaded = true;
        }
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
    let all = app.local.songs.clone();
    let query = words(&app.local.query);
    let shown: Vec<Song> = all.iter().filter(|s| matches(s, &query)).cloned().collect();

    // Buttons: play the lot, add and rescan folders, and the search on the right.
    ui.horizontal(|ui| {
        if !shown.is_empty() {
            if pill(ui, crate::tr!("ui-play"), Some(icon::PLAY), true).clicked() {
                app.actions.push(Action::Play(tracks(&sorted(shown.clone(), app.local.sort)), 0));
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
    let albums = album_keys(&all).len();
    let artists = artist_names(&all).len();
    let mut line = crate::tr!("local-counts", songs = all.len(), albums = albums, artists = artists);
    if let Some(n) = scanning {
        line = format!("{line} · {}", crate::tr!("local-scanning", count = n));
    }
    ui.label(RichText::new(line).font(theme::regular(13.0)).color(theme::text_dim()));
    ui.add_space(12.0);

    // An opened album, artist or folder stands in place of the lists.
    if let Some(key) = app.local.album.clone() {
        let songs = album_order(shown.iter().filter(|s| s.album == key.album && s.album_artist() == key.artist).cloned().collect());
        detail(app, ui, rows, &key.album, &key.artist, &songs, true);
        return;
    }
    if let Some(name) = app.local.artist.clone() {
        let songs = album_order(shown.iter().filter(|s| s.artist == name || s.album_artist() == name).cloned().collect());
        detail(app, ui, rows, &name, "", &songs, false);
        return;
    }
    if let Some(folder) = app.local.folder.clone() {
        let songs = sorted(shown.iter().filter(|s| s.path.starts_with(&folder)).cloned().collect(), Sort::Album);
        let title = folder.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| folder.display().to_string());
        detail(app, ui, rows, &title, &folder.display().to_string(), &songs, false);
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
            let songs = sorted(shown, app.local.sort);
            if songs.is_empty() {
                none_found(ui, scanning.is_some());
            } else {
                song_list(app, ui, rows, &songs, true, false);
            }
        }
        View::Albums => album_grid(app, ui, &shown),
        View::Artists => artist_list(app, ui, &shown),
        View::Folders => folder_list(app, ui, &folders, &all),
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
fn song_list(app: &mut App, ui: &mut Ui, rows: &Rows, songs: &[Song], show_album: bool, numbered: bool) {
    let list = tracks(songs);
    widgets::visible_rows(ui, songs.len(), |ui, k| {
        let t = &list[k];
        ui.push_id(&t.id, |ui| {
            let number = numbered.then(|| songs[k].track_nr.map(|n| n as usize)).flatten();
            let o = rows.opts(&app.liked, t, number, show_album);
            if track_row(ui, t, &o, &mut app.actions).clicked() {
                app.actions.push(Action::Play(list.clone(), k));
            }
        });
    });
}

/// An opened album, artist or folder: its name, Play and Shuffle, its songs.
fn detail(app: &mut App, ui: &mut Ui, rows: &Rows, title: &str, subtitle: &str, songs: &[Song], numbered: bool) {
    ui.horizontal(|ui| {
        if pill(ui, crate::tr!("local-back"), Some(icon::CHEVRON_LEFT), false).clicked() {
            app.local.album = None;
            app.local.artist = None;
            app.local.folder = None;
        }
        if !songs.is_empty() {
            if pill(ui, crate::tr!("ui-play"), Some(icon::PLAY), true).clicked() {
                app.actions.push(Action::Play(tracks(songs), 0));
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
        song_list(app, ui, rows, songs, !numbered, numbered);
    }
}

fn album_keys(songs: &[Song]) -> Vec<AlbumKey> {
    let mut seen: Vec<AlbumKey> = Vec::new();
    for s in songs {
        let key = AlbumKey { album: s.album.clone(), artist: s.album_artist().to_owned() };
        if !seen.contains(&key) {
            seen.push(key);
        }
    }
    seen.sort_by(|a, b| a.album.to_lowercase().cmp(&b.album.to_lowercase()).then(a.artist.to_lowercase().cmp(&b.artist.to_lowercase())));
    seen
}

fn artist_names(songs: &[Song]) -> Vec<String> {
    let mut names: Vec<String> = songs.iter().map(|s| s.album_artist().to_owned()).filter(|n| !n.is_empty()).collect();
    names.sort_by_key(|n| n.to_lowercase());
    names.dedup();
    names
}

fn album_grid(app: &mut App, ui: &mut Ui, songs: &[Song]) {
    let keys = album_keys(songs);
    if keys.is_empty() {
        none_found(ui, local::scanning().is_some());
        return;
    }
    let mut by_key: HashMap<(String, String), Vec<&Song>> = HashMap::new();
    for s in songs {
        by_key.entry((s.album.clone(), s.album_artist().to_owned())).or_default().push(s);
    }
    const W: f32 = 180.0;
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = vec2(20.0, 22.0);
        for key in &keys {
            let list = by_key.get(&(key.album.clone(), key.artist.clone())).cloned().unwrap_or_default();
            let cover = list.iter().find(|s| s.cover).map(|s| s.track().thumbs).unwrap_or_default();
            let year = list.iter().filter_map(|s| s.year).min();
            let subtitle = match year {
                Some(y) if !key.artist.is_empty() => format!("{} · {y}", key.artist),
                _ => key.artist.clone(),
            };
            if album_card(ui, W, &cover, &key.album, &subtitle) {
                app.local.album = Some(key.clone());
            }
        }
    });
}

/// An album's card, as the Library grids' cards look: cover, title, artist.
fn album_card(ui: &mut Ui, width: f32, thumbs: &[crate::model::Thumb], title: &str, subtitle: &str) -> bool {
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

fn artist_list(app: &mut App, ui: &mut Ui, songs: &[Song]) {
    let names = artist_names(songs);
    if names.is_empty() {
        none_found(ui, local::scanning().is_some());
        return;
    }
    for name in &names {
        let mine: Vec<&Song> = songs.iter().filter(|s| s.album_artist() == name || &s.artist == name).collect();
        let albums = album_keys(&mine.iter().map(|s| (*s).clone()).collect::<Vec<_>>()).len();
        let cover = mine.iter().find(|s| s.cover).map(|s| s.track().thumbs).unwrap_or_default();
        let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 64.0), Sense::click());
        if !ui.is_rect_visible(rect) {
            continue;
        }
        let resp = named(resp, name).on_hover_cursor(egui::CursorIcon::PointingHand);
        if resp.hovered() {
            ui.painter().rect_filled(rect, 10.0, theme::glass(0.06));
        }
        let pic = Rect::from_center_size(pos2(rect.left() + 32.0, rect.center().y), vec2(48.0, 48.0));
        paint_cover(ui, pic, &cover, 24.0, 1.0);
        let t = widgets::galley(ui, name, theme::semibold(15.0), theme::text(), rect.width() - 90.0);
        ui.painter().galley(pos2(rect.left() + 72.0, rect.center().y - 20.0), t, theme::text());
        let line = crate::tr!("local-artist-counts", albums = albums, songs = mine.len());
        let s = widgets::galley(ui, &line, theme::regular(13.0), theme::text_dim(), rect.width() - 90.0);
        ui.painter().galley(pos2(rect.left() + 72.0, rect.center().y + 4.0), s, theme::text_dim());
        if resp.clicked() {
            app.local.artist = Some(name.clone());
        }
    }
}

fn folder_list(app: &mut App, ui: &mut Ui, folders: &[PathBuf], songs: &[Song]) {
    for folder in folders {
        let count = songs.iter().filter(|s| s.path.starts_with(folder)).count();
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
