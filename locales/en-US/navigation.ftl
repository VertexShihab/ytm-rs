### Navigation, browsing and the library.

nav-explore = Explore
nav-library = Library
nav-library-section = Library › { $tab }
nav-playlists = Playlists
nav-community-playlists = Community playlists
nav-liked-songs = Liked songs
nav-albums = Albums
nav-artists = Artists
nav-podcasts = Podcasts
nav-history = History
nav-uploads = Uploads
nav-listen-together = Listen together
nav-expand-sidebar = Expand sidebar
nav-resize-sidebar = Resize sidebar
nav-sign-in = Sign in
nav-sign-in-playlists = Sign in to see your playlists
nav-playlists-failed = Couldn't load your playlists
nav-load-failed = Couldn't load this page
# Heading over the page while YouTube Music can't be reached.
nav-offline = You're offline
# The same, when a proxy is set: the proxy may be what's down.
nav-offline-proxy = Can't connect
nav-empty = Nothing here yet
nav-back = Back
nav-forward = Forward
nav-refresh = Refresh
nav-refresh-shortcut = Refresh (F5)
nav-search-music = Search songs, albums, artists
nav-search-podcasts = Search songs, albums, artists, podcasts
nav-clear-search = Clear search

# A YouTube Music or YouTube link pasted into the search box.
link-open = Open link
link-not-found = Nothing was found behind that link
link-artist-not-found = Could not find an artist profile for { $artist }
link-play-song = Play this song
link-open-album = Open this album
link-open-playlist = Open this playlist
link-open-artist = Open this artist
link-queue-hint = Shift+Enter adds it to the queue
link-find-song = Find this song
link-find-album = Find this album
link-transfer-playlist = Transfer this playlist
link-finding-song = Looking for the song…
link-finding-album = Looking for the album…
link-search-instead = No exact match, so here's a search for it

nav-remove-recent-search = Remove from recent searches
nav-new-releases-for-you = New releases for you
nav-new-releases = Popular new releases
nav-new-albums-singles = New albums & singles
nav-top-songs = Top songs
nav-charts = Charts
nav-no-results = No results
nav-no-library-results = No results in your library
nav-no-upload-results = No results in your uploads
nav-songs = Songs
nav-videos = Videos
nav-more-songs = More songs
nav-more-releases = More releases
nav-episodes = Episodes
nav-top-result = Top result
nav-showing-results-for = Showing results for { $query }
nav-did-you-mean = Did you mean { $query }?
nav-show-all = Show all
nav-albums-singles = Albums & singles
nav-from-library = From your library
nav-featured-on = Featured on
nav-similar-artists = Fans might also like
nav-library-sign-in = Sign in to see your playlists, liked songs and history.
nav-upload-music = Upload music
nav-upload-drop = Or drop audio files anywhere on the window. MP3, M4A, FLAC, OGG and WMA.
nav-no-uploads = No uploads yet
nav-open-folder = Open folder
nav-kept-playlists = Kept playlists
nav-all-downloads = All downloads
nav-offline-track-missing = File unavailable
nav-offline-downloads = Songs saved on this computer. They play from their files, so they work offline and without signing in.
nav-no-downloads = No downloads yet. Download a song from its ⋮ menu, or a whole album or playlist from its page.

# Library › Local: music files in folders on this computer.
nav-local = Local
local-add-folder = Add folder
local-remove-folder = Remove
local-rescan = Rescan
local-folders = Folders
local-search = Search local music
local-back = Back
local-empty-title = Your music, on this computer
local-empty-text = Add a folder and the songs in it show up here, with their albums and artists. They play offline, signed in or not.
local-counts = { $songs ->
    [one] 1 song
   *[other] { $songs } songs
} · { $albums ->
    [one] 1 album
   *[other] { $albums } albums
} · { $artists ->
    [one] 1 artist
   *[other] { $artists } artists
}
local-song-count = { $count ->
    [one] 1 song
   *[other] { $count } songs
}
local-artist-counts = { $albums ->
    [one] 1 album
   *[other] { $albums } albums
} · { $songs ->
    [one] 1 song
   *[other] { $songs } songs
}
local-scanning = Scanning… { $count } files read
local-file-missing = That file isn't there any more. Rescan the folder in Library › Local.
local-unknown-artist = Unknown artist
