//! Music metadata resolver: full-size cover art, synchronized lyrics and local
//! Spotify Canvas clips for the `music` state frame.

use crate::util::{self, http_get};
use regex::Regex;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};
use std::thread;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

pub const MUS_LYRICS_GET_URL: &str = "https://lrclib.net/api/get";
pub const MUS_LYRICS_SEARCH_URL: &str = "https://lrclib.net/api/search";
pub const MUS_DEEZER_URL: &str = "https://api.deezer.com/search";
pub const MUS_ITUNES_URL: &str = "https://itunes.apple.com/search";

pub const MUS_HTTP_TIMEOUT: Duration = Duration::from_secs(12);
pub const MUS_MIN_ART_BYTES: usize = 2048;
pub const MUS_MAX_ART_BYTES: usize = 12 << 20;
pub const MUS_USER_AGENT: &str = "toren-shell (https://github.com/mohitjoer/Toren-Linux)";

pub const MUS_SRC_SPOTIFY: &str = "spotify";
pub const MUS_SRC_YT_MUSIC: &str = "ytmusic";
pub const MUS_SRC_YOUTUBE: &str = "youtube";
pub const MUS_SRC_APPLE_MUSIC: &str = "applemusic";
pub const MUS_SRC_BROWSER: &str = "browser";
pub const MUS_SRC_LOCAL: &str = "local";
pub const MUS_SRC_OTHER: &str = "other";

pub const MUS_IDLE: &str = "idle";
pub const MUS_LOADING: &str = "loading";
pub const MUS_OK: &str = "ok";
pub const MUS_PLAIN: &str = "plain";
pub const MUS_NONE: &str = "none";
pub const MUS_ERROR: &str = "error";

#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default)]
pub struct MusicTrack {
    pub title: String,
    pub artist: String,
    pub album: String,
    pub url: String,
    #[serde(rename = "artUrl")]
    pub art_url: String,
    pub length: f64,
    pub player: String,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
pub struct MusicLine {
    #[serde(rename = "t")]
    pub t: f64,
    pub text: String,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
pub struct MusicFrame {
    pub key: String,
    pub title: String,
    pub artist: String,
    pub album: String,
    pub source: String,
    pub art: String,
    #[serde(rename = "artStatus")]
    pub art_status: String,
    pub lyrics: Vec<MusicLine>,
    pub plain: Vec<String>,
    #[serde(rename = "lyricsStatus")]
    pub lyrics_status: String,
    pub canvas: String,
}

pub type PublishFn = Arc<dyn Fn(&[u8]) + Send + Sync>;

struct MusicInner {
    gen: u64,
    key: String,
    frame: MusicFrame,
}

pub struct MusicState {
    pub dir: PathBuf,
    pub lyrics_get_url: String,
    pub lyrics_search_url: String,
    pub deezer_url: String,
    pub itunes_url: String,
    pub publisher: Option<PublishFn>,
    inner: Mutex<MusicInner>,
}

impl MusicState {
    pub fn new(dir: PathBuf) -> Self {
        Self {
            dir,
            lyrics_get_url: MUS_LYRICS_GET_URL.into(),
            lyrics_search_url: MUS_LYRICS_SEARCH_URL.into(),
            deezer_url: MUS_DEEZER_URL.into(),
            itunes_url: MUS_ITUNES_URL.into(),
            publisher: None,
            inner: Mutex::new(MusicInner {
                gen: 0,
                key: String::new(),
                frame: MusicFrame::default(),
            }),
        }
    }

    pub fn with_publisher(mut self, cb: PublishFn) -> Self {
        self.publisher = Some(cb);
        self
    }

    pub fn frame(&self) -> MusicFrame {
        let inner = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        inner.frame.clone()
    }

    pub fn publish(&self) {
        let frame = self.frame();
        if let Ok(b) = serde_json::to_vec(&frame) {
            if let Some(cb) = &self.publisher {
                cb(&b);
            }
        }
    }

    pub fn set_track(self: &Arc<Self>, t: MusicTrack) {
        let key = music_track_key(&t);
        {
            let mut inner = self.inner.lock().unwrap_or_else(|e| e.into_inner());
            if key == inner.key {
                return;
            }
            inner.gen += 1;
            let gen = inner.gen;
            inner.key = key.clone();
            let empty = t.title.trim().is_empty();
            inner.frame = MusicFrame {
                key: key.clone(),
                title: t.title.clone(),
                artist: t.artist.clone(),
                album: t.album.clone(),
                source: music_source_of(&t),
                art: String::new(),
                art_status: if empty { MUS_NONE } else { MUS_LOADING }.into(),
                lyrics: vec![],
                plain: vec![],
                lyrics_status: if empty { MUS_IDLE } else { MUS_LOADING }.into(),
                canvas: String::new(),
            };
            if empty {
                inner.frame = MusicFrame {
                    key,
                    art_status: MUS_NONE.into(),
                    lyrics_status: MUS_IDLE.into(),
                    ..Default::default()
                };
            }
            let is_empty = empty;
            drop(inner);
            self.publish();
            if is_empty {
                return;
            }
            // Resolve art, lyrics and canvas concurrently.
            let s1 = self.clone();
            let t1 = t.clone();
            thread::spawn(move || s1.resolve_art(gen, t1));
            let s2 = self.clone();
            let t2 = t.clone();
            thread::spawn(move || s2.resolve_lyrics(gen, t2));
            let s3 = self.clone();
            thread::spawn(move || s3.resolve_canvas(gen, t));
        }
    }

    fn current(&self, gen: u64) -> bool {
        self.inner.lock().unwrap_or_else(|e| e.into_inner()).gen == gen
    }

    fn resolve_art(&self, gen: u64, t: MusicTrack) {
        for cand in music_art_candidates(&t) {
            if !self.current(gen) {
                return;
            }
            if let Some(path) = music_local_art(&cand) {
                self.set_art(gen, &path, MUS_OK);
                return;
            }
            if let Ok(path) = self.cache_art(&cand) {
                self.set_art(gen, &path, MUS_OK);
                return;
            }
        }
        if !self.current(gen) {
            return;
        }
        for lookup in [MusicState::deezer_cover, MusicState::itunes_cover] {
            if !self.current(gen) {
                return;
            }
            let remote = match lookup(self, &t) {
                Ok(r) if !r.is_empty() => r,
                _ => continue,
            };
            if let Ok(path) = self.cache_art(&remote) {
                self.set_art(gen, &path, MUS_OK);
                return;
            }
        }
        self.set_art(gen, "", MUS_NONE);
    }

    fn set_art(&self, gen: u64, path: &str, status: &str) {
        {
            let mut inner = self.inner.lock().unwrap_or_else(|e| e.into_inner());
            if gen != inner.gen {
                return;
            }
            inner.frame.art = path.to_string();
            inner.frame.art_status = status.to_string();
        }
        self.publish();
    }

    fn resolve_canvas(&self, gen: u64, t: MusicTrack) {
        let mut url = String::new();
        if let Some(p) = canvas_file_for(&spotify_track_id(&t)) {
            url = format!("file://{p}");
        }
        self.set_canvas(gen, &url);
    }

    fn set_canvas(&self, gen: u64, url: &str) {
        {
            let mut inner = self.inner.lock().unwrap_or_else(|e| e.into_inner());
            if gen != inner.gen {
                return;
            }
            inner.frame.canvas = url.to_string();
        }
        self.publish();
    }

    fn resolve_lyrics(&self, gen: u64, t: MusicTrack) {
        let (title, artist) = music_search_terms(&t);
        if title.is_empty() {
            self.set_lyrics(gen, vec![], vec![], MUS_NONE);
            return;
        }
        let cache = self.dir.join("lyrics").join(music_lyrics_cache_name(
            &title, &artist, &t.album, t.length,
        ));
        if let Some((lines, plain, status)) = music_read_lyrics_cache(&cache) {
            self.set_lyrics(gen, lines, plain, &status);
            return;
        }
        if !self.current(gen) {
            return;
        }
        match self.fetch_lyrics(&title, &artist, &t.album, t.length) {
            Ok((lines, plain, status)) => {
                music_write_lyrics_cache(&cache, &lines, &plain, &status);
                self.set_lyrics(gen, lines, plain, &status);
            }
            Err(_) => self.set_lyrics(gen, vec![], vec![], MUS_ERROR),
        }
    }

    fn set_lyrics(&self, gen: u64, lines: Vec<MusicLine>, plain: Vec<String>, status: &str) {
        {
            let mut inner = self.inner.lock().unwrap_or_else(|e| e.into_inner());
            if gen != inner.gen {
                return;
            }
            inner.frame.lyrics = lines;
            inner.frame.plain = plain;
            inner.frame.lyrics_status = status.to_string();
        }
        self.publish();
    }

    pub fn fetch_lyrics(
        &self,
        title: &str,
        artist: &str,
        album: &str,
        length: f64,
    ) -> Result<(Vec<MusicLine>, Vec<String>, String), String> {
        self.fetch_lyrics_from(
            &self.lyrics_get_url,
            &self.lyrics_search_url,
            title,
            artist,
            album,
            length,
        )
    }

    pub fn fetch_lyrics_from(
        &self,
        get_url: &str,
        search_url: &str,
        title: &str,
        artist: &str,
        album: &str,
        length: f64,
    ) -> Result<(Vec<MusicLine>, Vec<String>, String), String> {
        let mut reached = false;
        let mut best: Option<LrclibTrack> = None;

        let consider = |cands: Vec<LrclibTrack>, best: &mut Option<LrclibTrack>| {
            for c in cands {
                if !music_lyrics_match(&c, title, artist, length) {
                    continue;
                }
                let better = match best {
                    None => true,
                    Some(b) => {
                        music_lyrics_score(&c, length) > music_lyrics_score(b, length)
                    }
                };
                if better {
                    *best = Some(c);
                }
            }
        };

        if !artist.is_empty() && !album.is_empty() && length > 0.0 {
            let q = build_query(&[
                ("track_name", title.to_string()),
                ("artist_name", artist.to_string()),
                ("album_name", album.to_string()),
                ("duration", format!("{}", length.round() as i64)),
            ]);
            if let Ok(one) = self.get_json::<LrclibTrack>(&format!("{get_url}?{q}")) {
                reached = true;
                consider(vec![one], &mut best);
            }
        }

        if best.as_ref().map(|b| b.synced_lyrics.is_empty()).unwrap_or(true) {
            for q in music_lyrics_queries(title, artist) {
                let list = match self.get_json::<Vec<LrclibTrack>>(&format!("{search_url}?{q}")) {
                    Ok(l) => l,
                    Err(_) => continue,
                };
                reached = true;
                consider(list, &mut best);
                if best
                    .as_ref()
                    .map(|b| !b.synced_lyrics.is_empty())
                    .unwrap_or(false)
                {
                    break;
                }
            }
        }

        let Some(b) = best else {
            if !reached {
                return Err("lyrics provider unreachable".into());
            }
            return Ok((vec![], vec![], MUS_NONE.into()));
        };
        let lines = music_parse_lrc(&b.synced_lyrics);
        if !lines.is_empty() {
            return Ok((lines, vec![], MUS_OK.into()));
        }
        let plain = music_plain_lines(&b.plain_lyrics);
        if !plain.is_empty() {
            return Ok((vec![], plain, MUS_PLAIN.into()));
        }
        Ok((vec![], vec![], MUS_NONE.into()))
    }

    fn deezer_cover(&self, t: &MusicTrack) -> Result<String, String> {
        let (title, artist) = music_search_terms(t);
        let q = build_query(&[
            ("q", music_catalog_query(&title, &artist, &t.album)),
            ("limit", "1".into()),
        ]);
        #[derive(Deserialize)]
        struct Resp {
            #[serde(default)]
            data: Vec<Datum>,
        }
        #[derive(Deserialize)]
        struct Datum {
            album: Album,
        }
        #[derive(Deserialize, Default)]
        struct Album {
            #[serde(rename = "cover_xl", default)]
            cover_xl: String,
            #[serde(rename = "cover_big", default)]
            cover_big: String,
        }
        let resp: Resp = self.get_json(&format!("{}?{q}", self.deezer_url))?;
        let Some(d) = resp.data.first() else {
            return Ok(String::new());
        };
        if !d.album.cover_xl.is_empty() {
            Ok(d.album.cover_xl.clone())
        } else {
            Ok(d.album.cover_big.clone())
        }
    }

    fn itunes_cover(&self, t: &MusicTrack) -> Result<String, String> {
        let (title, artist) = music_search_terms(t);
        let q = build_query(&[
            ("term", music_catalog_query(&title, &artist, "")),
            ("media", "music".into()),
            ("limit", "1".into()),
        ]);
        #[derive(Deserialize)]
        struct Resp {
            #[serde(default)]
            results: Vec<ResultItem>,
        }
        #[derive(Deserialize)]
        struct ResultItem {
            #[serde(rename = "artworkUrl100", default)]
            artwork_url_100: String,
        }
        let resp: Resp = self.get_json(&format!("{}?{q}", self.itunes_url))?;
        let Some(r) = resp.results.first() else {
            return Ok(String::new());
        };
        Ok(music_itunes_full_size(&r.artwork_url_100))
    }

    pub fn cache_art(&self, remote: &str) -> Result<String, String> {
        let dir = self.dir.join("art");
        let path = dir.join(format!("{}{}", music_hash(remote), music_art_ext(remote)));
        if let Ok(meta) = fs::metadata(&path) {
            if meta.is_file() && meta.len() as usize >= MUS_MIN_ART_BYTES {
                return Ok(path.to_string_lossy().into_owned());
            }
        }
        fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        let resp = http_get(remote, MUS_HTTP_TIMEOUT, MUS_MAX_ART_BYTES)?;
        if !(200..300).contains(&resp.status) {
            return Err(format!("cover status {}", resp.status));
        }
        let body = resp.body;
        if body.len() < MUS_MIN_ART_BYTES || !music_is_image(&body) {
            return Err("cover is not an image".into());
        }
        let p = path.to_string_lossy().into_owned();
        let tmp = format!("{p}.part");
        fs::write(&tmp, &body).map_err(|e| e.to_string())?;
        if let Err(e) = fs::rename(&tmp, &path) {
            let _ = fs::remove_file(&tmp);
            return Err(e.to_string());
        }
        Ok(p)
    }

    fn get_json<T: serde::de::DeserializeOwned>(&self, raw_url: &str) -> Result<T, String> {
        let resp = http_get(raw_url, MUS_HTTP_TIMEOUT, 4 << 20)?;
        if resp.status == 404 {
            return Err("not found".into());
        }
        if !(200..300).contains(&resp.status) {
            return Err(format!("provider status {}", resp.status));
        }
        serde_json::from_slice(&resp.body).map_err(|e| e.to_string())
    }
}

pub fn music_cache_dir() -> PathBuf {
    util::cache_home().join("toren").join("music")
}

pub fn canvas_dir() -> PathBuf {
    util::toren_config_dir().join("canvas")
}

pub fn canvas_file_for(id: &str) -> Option<String> {
    if id.is_empty() {
        return None;
    }
    let dir = canvas_dir();
    for ext in ["mp4", "webm", "mkv", "mov", "m4v", "gif"] {
        let p = dir.join(format!("{id}.{ext}"));
        if let Ok(meta) = fs::metadata(&p) {
            if !meta.is_dir() {
                return Some(p.to_string_lossy().into_owned());
            }
        }
    }
    None
}

pub fn spotify_track_id(t: &MusicTrack) -> String {
    let u = t.url.trim();
    if let Some(i) = u.find("open.spotify.com/track/") {
        let id = &u[i + "open.spotify.com/track/".len()..];
        if let Some(j) = id.find(['?', '/', '#']) {
            return id[..j].to_string();
        }
        return id.to_string();
    }
    if let Some(i) = u.find("spotify:track:") {
        return u[i + "spotify:track:".len()..].to_string();
    }
    String::new()
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
#[serde(default)]
pub struct LrclibTrack {
    #[serde(rename = "trackName")]
    pub track_name: String,
    #[serde(rename = "artistName")]
    pub artist_name: String,
    #[serde(rename = "albumName")]
    pub album_name: String,
    pub duration: f64,
    pub instrumental: bool,
    #[serde(rename = "plainLyrics")]
    pub plain_lyrics: String,
    #[serde(rename = "syncedLyrics")]
    pub synced_lyrics: String,
}

pub fn music_lyrics_queries(title: &str, artist: &str) -> Vec<String> {
    let mut out = Vec::new();
    if !artist.is_empty() {
        out.push(build_query(&[
            ("track_name", title.to_string()),
            ("artist_name", artist.to_string()),
        ]));
    }
    out.push(build_query(&[(
        "q",
        format!("{} {}", title, artist).trim().to_string(),
    )]));
    if !artist.is_empty() {
        out.push(build_query(&[("track_name", title.to_string())]));
    }
    out
}

fn build_query(pairs: &[(&str, String)]) -> String {
    let mut sorted: Vec<(&str, &str)> = pairs
        .iter()
        .map(|(k, v)| (*k, v.as_str()))
        .collect();
    sorted.sort_by(|a, b| a.0.cmp(b.0));
    sorted
        .into_iter()
        .map(|(k, v)| format!("{}={}", util::url_encode_component(k), util::url_encode_component(v)))
        .collect::<Vec<_>>()
        .join("&")
}

pub fn music_lyrics_match(c: &LrclibTrack, title: &str, artist: &str, length: f64) -> bool {
    if c.instrumental {
        return false;
    }
    if c.synced_lyrics.is_empty() && c.plain_lyrics.trim().is_empty() {
        return false;
    }
    if !music_terms_overlap(title, &c.track_name) {
        return false;
    }
    if !artist.is_empty() && !c.artist_name.is_empty() && !music_terms_overlap(artist, &c.artist_name)
    {
        return false;
    }
    if length > 0.0 && c.duration > 0.0 && (length - c.duration).abs() > 10.0 {
        return false;
    }
    true
}

pub fn music_lyrics_score(c: &LrclibTrack, length: f64) -> f64 {
    let mut score = 0.0;
    if !c.synced_lyrics.is_empty() {
        score += 100.0;
    }
    if length > 0.0 && c.duration > 0.0 {
        score += 10.0 - 10.0_f64.min((length - c.duration).abs());
    }
    score
}

pub fn music_terms_overlap(want: &str, got: &str) -> bool {
    let a = music_normalize(want);
    let b = music_normalize(got);
    if a.is_empty() || b.is_empty() {
        return false;
    }
    if a.contains(&b) || b.contains(&a) {
        return true;
    }
    let mut seen: HashSet<&str> = HashSet::new();
    for w in a.split_whitespace() {
        if w.len() > 3 {
            seen.insert(w);
        }
    }
    for w in b.split_whitespace() {
        if seen.contains(w) {
            return true;
        }
    }
    false
}

pub fn music_normalize(s: &str) -> String {
    static PUNCT: OnceLock<Regex> = OnceLock::new();
    let re = PUNCT.get_or_init(|| Regex::new(r"[^\p{L}\p{N}\s]+").unwrap());
    let lowered = s.to_lowercase();
    let cleaned = re.replace_all(&lowered, " ");
    cleaned.split_whitespace().collect::<Vec<_>>().join(" ")
}

pub fn music_search_terms(t: &MusicTrack) -> (String, String) {
    static BRACKETS: OnceLock<Regex> = OnceLock::new();
    static TRAILERS: OnceLock<Regex> = OnceLock::new();
    static FEATURES: OnceLock<Regex> = OnceLock::new();
    static TOPIC: OnceLock<Regex> = OnceLock::new();
    let brackets = BRACKETS.get_or_init(|| {
        Regex::new(r"(?i)[\(\[][^\)\]]*(official|lyric|audio|video|visuali[sz]er|remaster|explicit|hd|hq|4k|mv|m/v|full album|live session)[^\)\]]*[\)\]]").unwrap()
    });
    let trailers = TRAILERS.get_or_init(|| {
        Regex::new(r"(?i)\s*[-|·]\s*(official\s+)?(music\s+)?(video|audio|lyrics?|visuali[sz]er|hd|hq|4k)\s*$").unwrap()
    });
    let features = FEATURES.get_or_init(|| {
        Regex::new(r"(?i)\s*[\(\[]?\s*(feat\.?|ft\.?|featuring)\s+[^\)\]]*[\)\]]?\s*$").unwrap()
    });
    let topic = TOPIC.get_or_init(|| Regex::new(r"(?i)\s*-\s*topic\s*$").unwrap());

    let mut title = t.title.trim().to_string();
    let mut artist = topic.replace(&t.artist.trim(), "").into_owned();
    title = brackets.replace_all(&title, " ").into_owned();
    title = trailers.replace_all(&title, "").into_owned();
    title = title.split_whitespace().collect::<Vec<_>>().join(" ");
    title = title
        .trim_matches(|c| c == '-' || c == '|' || c == '·' || c == ' ')
        .to_string();

    if let Some((lead, rest)) = title.split_once(" - ") {
        let lead = lead.trim().to_string();
        let rest = rest.trim().to_string();
        if !rest.is_empty()
            && (artist.is_empty() || music_normalize(&artist) == music_normalize(&lead))
        {
            artist = lead;
            title = rest;
        }
    }
    title = features.replace_all(&title, "").trim().to_string();
    artist = features.replace_all(&artist, "").trim().to_string();
    for sep in [", ", " & ", " x ", " X ", " / ", "; "] {
        if let Some(i) = artist.find(sep) {
            if i > 0 {
                artist = artist[..i].trim().to_string();
                break;
            }
        }
    }
    (title, artist)
}

pub fn music_source_of(t: &MusicTrack) -> String {
    let player = t.player.to_lowercase();
    let link = t.url.to_lowercase();
    if player.contains("spotify") {
        return MUS_SRC_SPOTIFY.into();
    }
    if player.contains("sidra")
        || player.contains("cider")
        || link.contains("music.apple.com")
    {
        return MUS_SRC_APPLE_MUSIC.into();
    }
    if link.contains("music.youtube.com")
        || player.contains("ytmusic")
        || player.contains("youtube_music")
        || player.contains("youtubemusic")
    {
        return MUS_SRC_YT_MUSIC.into();
    }
    if link.contains("youtube.com") || link.contains("youtu.be") {
        return MUS_SRC_YOUTUBE.into();
    }
    if link.starts_with("file://") {
        return MUS_SRC_LOCAL.into();
    }
    if music_is_browser(&player) {
        return MUS_SRC_BROWSER.into();
    }
    MUS_SRC_OTHER.into()
}

fn music_is_browser(player: &str) -> bool {
    [
        "firefox",
        "chrome",
        "chromium",
        "brave",
        "vivaldi",
        "opera",
        "zen",
        "edge",
        "epiphany",
        "plasma-browser-integration",
    ]
    .iter()
    .any(|name| player.contains(name))
}

pub fn music_art_candidates(t: &MusicTrack) -> Vec<String> {
    let mut out = Vec::new();
    let mut seen = HashSet::new();
    let mut add = |u: String| {
        if u.is_empty() || seen.contains(&u) {
            return;
        }
        seen.insert(u.clone());
        out.push(u);
    };
    for u in music_upgrade_art(t.art_url.trim()) {
        add(u);
    }
    let id = music_youtube_id_of(t);
    if !id.is_empty() {
        for name in ["maxresdefault", "sddefault", "hqdefault"] {
            add(format!("https://i.ytimg.com/vi/{id}/{name}.jpg"));
        }
    }
    out
}

pub fn music_youtube_id_of(t: &MusicTrack) -> String {
    static YT_ID: OnceLock<Regex> = OnceLock::new();
    static YT_IMG: OnceLock<Regex> = OnceLock::new();
    let yt_id = YT_ID.get_or_init(|| {
        Regex::new(r"(?:youtube\.com/(?:watch\?(?:[^&]*&)*v=|live/|shorts/|embed/)|youtu\.be/)([A-Za-z0-9_-]{11})").unwrap()
    });
    let yt_img = YT_IMG.get_or_init(|| {
        Regex::new(r"^https?://i\d?\.ytimg\.com/vi(?:_webp)?/([A-Za-z0-9_-]{11})/").unwrap()
    });
    if let Some(c) = yt_id.captures(&t.url) {
        return c[1].to_string();
    }
    if let Some(c) = yt_img.captures(&t.art_url) {
        return c[1].to_string();
    }
    String::new()
}

pub fn music_upgrade_art(raw: &str) -> Vec<String> {
    static SPOTIFY: OnceLock<Regex> = OnceLock::new();
    static YT_IMG: OnceLock<Regex> = OnceLock::new();
    static GOOGLE: OnceLock<Regex> = OnceLock::new();
    if raw.is_empty() {
        return vec![];
    }
    if raw.starts_with("file://") || raw.starts_with('/') {
        return vec![raw.to_string()];
    }
    let mut raw_s = raw.to_string();
    if let Some(rest) = raw_s.strip_prefix("https://open.spotify.com/image/") {
        raw_s = format!("https://i.scdn.co/image/{rest}");
    }
    let spotify = SPOTIFY.get_or_init(|| {
        Regex::new(r"^(https://i\.scdn\.co/image/ab67616d)[0-9a-f]{8}([0-9a-f]+)$").unwrap()
    });
    if let Some(c) = spotify.captures(&raw_s) {
        let full = format!("{}0000b273{}", &c[1], &c[2]);
        if full != raw_s {
            return vec![full, raw_s];
        }
        return vec![raw_s];
    }
    let yt_img = YT_IMG.get_or_init(|| {
        Regex::new(r"^https?://i\d?\.ytimg\.com/vi(?:_webp)?/([A-Za-z0-9_-]{11})/").unwrap()
    });
    if let Some(c) = yt_img.captures(&raw_s) {
        let id = &c[1];
        return vec![
            format!("https://i.ytimg.com/vi/{id}/maxresdefault.jpg"),
            format!("https://i.ytimg.com/vi/{id}/sddefault.jpg"),
            format!("https://i.ytimg.com/vi/{id}/hqdefault.jpg"),
            raw_s,
        ];
    }
    let google = GOOGLE.get_or_init(|| {
        Regex::new(r"^(https://[a-z0-9]+\.googleusercontent\.com/[^=]+)=.*$").unwrap()
    });
    if let Some(c) = google.captures(&raw_s) {
        return vec![format!("{}=w1000-h1000-l90-rj", &c[1]), raw_s];
    }
    vec![raw_s]
}

pub fn music_local_art(raw: &str) -> Option<String> {
    let path = if let Some(rest) = raw.strip_prefix("file://") {
        let rest = rest.split(['?', '#']).next().unwrap_or(rest);
        percent_decode(rest)
    } else if raw.starts_with('/') {
        raw.to_string()
    } else {
        return None;
    };
    if path.is_empty() {
        return None;
    }
    let meta = fs::metadata(&path).ok()?;
    if meta.is_dir() || (meta.len() as usize) < MUS_MIN_ART_BYTES {
        return None;
    }
    Some(path)
}

fn percent_decode(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let (Some(h), Some(l)) = (hex_val(bytes[i + 1]), hex_val(bytes[i + 2])) {
                out.push((h << 4) | l);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn hex_val(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

pub fn music_is_image(body: &[u8]) -> bool {
    if body.len() > 3 && body[0] == 0xff && body[1] == 0xd8 && body[2] == 0xff {
        return true;
    }
    if body.len() > 8 && &body[..8] == b"\x89PNG\r\n\x1a\n" {
        return true;
    }
    if body.len() > 12 && &body[..4] == b"RIFF" && &body[8..12] == b"WEBP" {
        return true;
    }
    if body.len() > 6 && &body[..6] == b"GIF89a" {
        return true;
    }
    false
}

pub fn music_art_ext(remote: &str) -> String {
    let mut clean = remote.to_lowercase();
    if let Some(i) = clean.find(['?', '#']) {
        clean.truncate(i);
    }
    for ext in [".png", ".webp", ".jpeg", ".jpg", ".gif"] {
        if clean.ends_with(ext) {
            return ext.to_string();
        }
    }
    ".jpg".into()
}

pub fn music_itunes_full_size(raw: &str) -> String {
    if raw.is_empty() {
        return String::new();
    }
    raw.replacen("/100x100bb.", "/1000x1000bb.", 1)
}

pub fn music_catalog_query(title: &str, artist: &str, album: &str) -> String {
    let mut parts = Vec::new();
    if !artist.is_empty() {
        parts.push(artist);
    }
    if !album.is_empty() {
        parts.push(album);
    } else if !title.is_empty() {
        parts.push(title);
    }
    parts.join(" ")
}

pub fn music_parse_lrc(lrc: &str) -> Vec<MusicLine> {
    static STAMP: OnceLock<Regex> = OnceLock::new();
    let re = STAMP
        .get_or_init(|| Regex::new(r"\[(\d{1,3}):(\d{1,2}(?:[.:]\d{1,3})?)\]").unwrap());
    let mut out: Vec<MusicLine> = Vec::new();
    for raw in lrc.split('\n') {
        let stamps: Vec<_> = re.find_iter(raw).collect();
        if stamps.is_empty() {
            continue;
        }
        let last_end = stamps[stamps.len() - 1].end();
        let text = raw[last_end..].trim().to_string();
        for m in &stamps {
            let caps = re.captures(m.as_str()).unwrap();
            let minutes: i32 = match caps[1].parse() {
                Ok(v) => v,
                Err(_) => continue,
            };
            let sec_str = caps[2].replace(':', ".");
            let seconds: f64 = match sec_str.parse() {
                Ok(v) => v,
                Err(_) => continue,
            };
            let t = ((minutes as f64 * 60.0 + seconds) * 1000.0).round() / 1000.0;
            out.push(MusicLine {
                t,
                text: text.clone(),
            });
        }
    }
    out.sort_by(|a, b| a.t.partial_cmp(&b.t).unwrap_or(std::cmp::Ordering::Equal));
    out
}

pub fn music_plain_lines(text: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut blank = false;
    for raw in text.split('\n') {
        let line = raw.trim();
        if line.is_empty() {
            if blank || out.is_empty() {
                continue;
            }
            blank = true;
            out.push(String::new());
            continue;
        }
        blank = false;
        out.push(line.to_string());
    }
    while out.last().map(|s| s.is_empty()).unwrap_or(false) {
        out.pop();
    }
    out
}

pub fn music_track_key(t: &MusicTrack) -> String {
    let joined = [
        t.title.trim().to_string(),
        t.artist.trim().to_string(),
        t.album.trim().to_string(),
        t.art_url.trim().to_string(),
        format!("{}", t.length.round() as i64),
    ]
    .join("\x1f");
    music_hash(&joined)
}

pub fn music_lyrics_cache_name(title: &str, artist: &str, album: &str, length: f64) -> String {
    let joined = [
        music_normalize(title),
        music_normalize(artist),
        music_normalize(album),
        format!("{}", length.round() as i64),
    ]
    .join("\x1f");
    format!("{}.json", music_hash(&joined))
}

pub fn music_hash(s: &str) -> String {
    sha1_hex(s.as_bytes())
}

fn sha1_hex(data: &[u8]) -> String {
    let mut h0: u32 = 0x67452301;
    let mut h1: u32 = 0xefcdab89;
    let mut h2: u32 = 0x98badcfe;
    let mut h3: u32 = 0x10325476;
    let mut h4: u32 = 0xc3d2e1f0;
    let mut msg = data.to_vec();
    let bit_len = (data.len() as u64).wrapping_mul(8);
    msg.push(0x80);
    while msg.len() % 64 != 56 {
        msg.push(0);
    }
    msg.extend_from_slice(&bit_len.to_be_bytes());
    for chunk in msg.chunks(64) {
        let mut w = [0u32; 80];
        for i in 0..16 {
            w[i] = u32::from_be_bytes([
                chunk[i * 4],
                chunk[i * 4 + 1],
                chunk[i * 4 + 2],
                chunk[i * 4 + 3],
            ]);
        }
        for i in 16..80 {
            w[i] = (w[i - 3] ^ w[i - 8] ^ w[i - 14] ^ w[i - 16]).rotate_left(1);
        }
        let (mut a, mut b, mut c, mut d, mut e) = (h0, h1, h2, h3, h4);
        for (i, wi) in w.iter().enumerate() {
            let (f, k) = match i {
                0..=19 => ((b & c) | ((!b) & d), 0x5a827999),
                20..=39 => (b ^ c ^ d, 0x6ed9eba1),
                40..=59 => ((b & c) | (b & d) | (c & d), 0x8f1bbcdc),
                _ => (b ^ c ^ d, 0xca62c1d6),
            };
            let temp = a
                .rotate_left(5)
                .wrapping_add(f)
                .wrapping_add(e)
                .wrapping_add(k)
                .wrapping_add(*wi);
            e = d;
            d = c;
            c = b.rotate_left(30);
            b = a;
            a = temp;
        }
        h0 = h0.wrapping_add(a);
        h1 = h1.wrapping_add(b);
        h2 = h2.wrapping_add(c);
        h3 = h3.wrapping_add(d);
        h4 = h4.wrapping_add(e);
    }
    format!("{h0:08x}{h1:08x}{h2:08x}{h3:08x}{h4:08x}")
}

pub const MUSIC_MISS_TTL_SECS: i64 = 7 * 24 * 60 * 60;

#[derive(Serialize, Deserialize, Default)]
#[serde(default)]
pub struct MusicLyricsCache {
    pub status: String,
    pub lines: Vec<MusicLine>,
    pub plain: Vec<String>,
    pub at: i64,
}

pub fn music_read_lyrics_cache(
    path: &Path,
) -> Option<(Vec<MusicLine>, Vec<String>, String)> {
    let raw = fs::read(path).ok()?;
    let c: MusicLyricsCache = serde_json::from_slice(&raw).ok()?;
    match c.status.as_str() {
        MUS_OK | MUS_PLAIN => Some((c.lines, c.plain, c.status)),
        MUS_NONE => {
            let now = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map(|d| d.as_secs() as i64)
                .unwrap_or(0);
            if now - c.at < MUSIC_MISS_TTL_SECS {
                Some((vec![], vec![], MUS_NONE.into()))
            } else {
                None
            }
        }
        _ => None,
    }
}

pub fn music_write_lyrics_cache(
    path: &Path,
    lines: &[MusicLine],
    plain: &[String],
    status: &str,
) {
    if status != MUS_OK && status != MUS_PLAIN && status != MUS_NONE {
        return;
    }
    if let Some(parent) = path.parent() {
        if fs::create_dir_all(parent).is_err() {
            return;
        }
    }
    let at = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0);
    let c = MusicLyricsCache {
        status: status.to_string(),
        lines: lines.to_vec(),
        plain: plain.to_vec(),
        at,
    };
    let Ok(body) = serde_json::to_vec(&c) else {
        return;
    };
    let p = path.to_string_lossy().into_owned();
    let tmp = format!("{p}.part");
    if fs::write(&tmp, body).is_err() {
        return;
    }
    if fs::rename(&tmp, path).is_err() {
        let _ = fs::remove_file(&tmp);
    }
}

// Keep the user-agent constant referenced for downstream wiring and tests.
pub fn music_user_agent() -> &'static str {
    MUS_USER_AGENT
}

// Silence an unused-import warning for HashMap in some build configurations.
#[allow(dead_code)]
type UnusedMap = HashMap<String, String>;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::{lock, temp_dir, write_file, EnvGuard};
    use std::io::{Read, Write};
    use std::net::TcpListener;
    use std::sync::atomic::{AtomicUsize, Ordering};

    struct LocalServer {
        url: String,
    }

    impl LocalServer {
        fn start<F>(handler: F) -> Self
        where
            F: Fn(&str) -> (u16, Vec<u8>) + Send + Sync + 'static,
        {
            let listener = TcpListener::bind("127.0.0.1:0").unwrap();
            let addr = listener.local_addr().unwrap();
            let handler = Arc::new(handler);
            thread::spawn(move || {
                for conn in listener.incoming() {
                    let Ok(mut conn) = conn else { break };
                    let mut buf = Vec::new();
                    let mut tmp = [0u8; 4096];
                    loop {
                        let n = match conn.read(&mut tmp) {
                            Ok(0) | Err(_) => break,
                            Ok(n) => n,
                        };
                        buf.extend_from_slice(&tmp[..n]);
                        if buf.windows(4).any(|w| w == b"\r\n\r\n") {
                            break;
                        }
                    }
                    let req = String::from_utf8_lossy(&buf);
                    let path = req
                        .lines()
                        .next()
                        .and_then(|l| l.split_whitespace().nth(1))
                        .unwrap_or("/")
                        .to_string();
                    let (status, body) = handler(&path);
                    let reason = if status == 200 { "OK" } else { "Error" };
                    let head = format!(
                        "HTTP/1.1 {status} {reason}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                        body.len()
                    );
                    let _ = conn.write_all(head.as_bytes());
                    let _ = conn.write_all(&body);
                }
            });
            Self {
                url: format!("http://{addr}"),
            }
        }
    }

    fn jpeg_body() -> Vec<u8> {
        let mut body = vec![0u8; MUS_MIN_ART_BYTES + 16];
        body[0] = 0xff;
        body[1] = 0xd8;
        body[2] = 0xff;
        body
    }

    fn state(dir: PathBuf) -> MusicState {
        MusicState::new(dir)
    }

    #[test]
    fn test_music_source_of() {
        let cases = [
            (
                "spotify client",
                MusicTrack {
                    player: "org.mpris.MediaPlayer2.spotify".into(),
                    ..Default::default()
                },
                MUS_SRC_SPOTIFY,
            ),
            (
                "ytmusic page",
                MusicTrack {
                    player: "org.mpris.MediaPlayer2.firefox.instance_1_10".into(),
                    url: "https://music.youtube.com/watch?v=dQw4w9WgXcQ".into(),
                    ..Default::default()
                },
                MUS_SRC_YT_MUSIC,
            ),
            (
                "youtube page",
                MusicTrack {
                    player: "org.mpris.MediaPlayer2.chromium.instance_2".into(),
                    url: "https://www.youtube.com/watch?v=dQw4w9WgXcQ".into(),
                    ..Default::default()
                },
                MUS_SRC_YOUTUBE,
            ),
            (
                "local file",
                MusicTrack {
                    player: "org.mpris.MediaPlayer2.mpv".into(),
                    url: "file:///music/a.flac".into(),
                    ..Default::default()
                },
                MUS_SRC_LOCAL,
            ),
            (
                "bare browser",
                MusicTrack {
                    player: "org.mpris.MediaPlayer2.firefox.instance_3".into(),
                    ..Default::default()
                },
                MUS_SRC_BROWSER,
            ),
            (
                "sidra apple music",
                MusicTrack {
                    player: "org.mpris.MediaPlayer2.sidra".into(),
                    ..Default::default()
                },
                MUS_SRC_APPLE_MUSIC,
            ),
            (
                "cider apple music",
                MusicTrack {
                    player: "org.mpris.MediaPlayer2.cider.instance1".into(),
                    ..Default::default()
                },
                MUS_SRC_APPLE_MUSIC,
            ),
            (
                "apple music web",
                MusicTrack {
                    player: "org.mpris.MediaPlayer2.firefox.instance_9".into(),
                    url: "https://music.apple.com/us/album/x/1".into(),
                    ..Default::default()
                },
                MUS_SRC_APPLE_MUSIC,
            ),
            (
                "unknown player",
                MusicTrack {
                    player: "org.mpris.MediaPlayer2.cmus".into(),
                    ..Default::default()
                },
                MUS_SRC_OTHER,
            ),
        ];
        for (name, track, expect) in cases {
            assert_eq!(music_source_of(&track), expect, "{name}");
        }
    }

    #[test]
    fn test_music_upgrade_art_spotify() {
        let got = music_upgrade_art(
            "https://i.scdn.co/image/ab67616d00001e024a2b1e9b0e8ab0f5f0a3d1c2",
        );
        let want = "https://i.scdn.co/image/ab67616d0000b2734a2b1e9b0e8ab0f5f0a3d1c2";
        assert_eq!(got.len(), 2);
        assert_eq!(got[0], want);
        assert_eq!(
            got[1],
            "https://i.scdn.co/image/ab67616d00001e024a2b1e9b0e8ab0f5f0a3d1c2"
        );
        let got = music_upgrade_art(want);
        assert_eq!(got, vec![want.to_string()]);
    }

    #[test]
    fn test_music_upgrade_art_youtube_and_google() {
        let got = music_upgrade_art("https://i.ytimg.com/vi/dQw4w9WgXcQ/hqdefault.jpg");
        assert_eq!(
            got.first().map(String::as_str),
            Some("https://i.ytimg.com/vi/dQw4w9WgXcQ/maxresdefault.jpg")
        );
        let google = music_upgrade_art("https://lh3.googleusercontent.com/abc123=w60-h60-l90-rj");
        assert_eq!(google.len(), 2);
        assert_eq!(
            google[0],
            "https://lh3.googleusercontent.com/abc123=w1000-h1000-l90-rj"
        );
        assert_eq!(
            music_upgrade_art("file:///home/u/.cache/art.jpg").len(),
            1
        );
        assert!(music_upgrade_art("").is_empty());
    }

    #[test]
    fn test_music_art_candidates_derives_youtube_thumbnail() {
        let got = music_art_candidates(&MusicTrack {
            url: "https://youtu.be/dQw4w9WgXcQ?t=10".into(),
            ..Default::default()
        });
        let want = vec![
            "https://i.ytimg.com/vi/dQw4w9WgXcQ/maxresdefault.jpg".to_string(),
            "https://i.ytimg.com/vi/dQw4w9WgXcQ/sddefault.jpg".to_string(),
            "https://i.ytimg.com/vi/dQw4w9WgXcQ/hqdefault.jpg".to_string(),
        ];
        assert_eq!(got, want);
    }

    #[test]
    fn test_music_search_terms() {
        let cases = [
            (
                "youtube video title carries the artist",
                MusicTrack {
                    title: "Nothing But Thieves - Afterlife (Official Video)".into(),
                    ..Default::default()
                },
                "Afterlife",
                "Nothing But Thieves",
            ),
            (
                "topic channel is not an artist name",
                MusicTrack {
                    title: "Afterlife".into(),
                    artist: "Nothing But Thieves - Topic".into(),
                    ..Default::default()
                },
                "Afterlife",
                "Nothing But Thieves",
            ),
            (
                "a real track keeps its dash",
                MusicTrack {
                    title: "Song - Live".into(),
                    artist: "Someone Else".into(),
                    ..Default::default()
                },
                "Song - Live",
                "Someone Else",
            ),
            (
                "feature credit is dropped",
                MusicTrack {
                    title: "Sunrise (feat. Someone)".into(),
                    artist: "Band".into(),
                    ..Default::default()
                },
                "Sunrise",
                "Band",
            ),
            (
                "collaboration searches on the first artist",
                MusicTrack {
                    title: "Duet".into(),
                    artist: "First, Second".into(),
                    ..Default::default()
                },
                "Duet",
                "First",
            ),
            (
                "lyric video decoration is dropped",
                MusicTrack {
                    title: "Afterlife [Lyrics]".into(),
                    artist: "Nothing But Thieves".into(),
                    ..Default::default()
                },
                "Afterlife",
                "Nothing But Thieves",
            ),
        ];
        for (name, track, want_title, want_artist) in cases {
            let (title, artist) = music_search_terms(&track);
            assert_eq!(
                (title.as_str(), artist.as_str()),
                (want_title, want_artist),
                "{name}"
            );
        }
    }

    #[test]
    fn test_music_parse_lrc() {
        let lines = music_parse_lrc("[ti:x]\n[00:12.50]first\n[01:05.10][02:10.00]chorus\nnoise\n[00:30.00]");
        let want = vec![
            MusicLine {
                t: 12.5,
                text: "first".into(),
            },
            MusicLine {
                t: 30.0,
                text: String::new(),
            },
            MusicLine {
                t: 65.1,
                text: "chorus".into(),
            },
            MusicLine {
                t: 130.0,
                text: "chorus".into(),
            },
        ];
        assert_eq!(lines, want);
    }

    #[test]
    fn test_music_plain_lines() {
        let got = music_plain_lines("\n\nfirst\n\n\nsecond\n\n");
        assert_eq!(got, vec!["first", "", "second"]);
    }

    #[test]
    fn test_music_lyrics_match() {
        let base = LrclibTrack {
            track_name: "Afterlife".into(),
            artist_name: "Nothing But Thieves".into(),
            duration: 284.0,
            synced_lyrics: "[00:01.00]x".into(),
            ..Default::default()
        };
        assert!(music_lyrics_match(
            &base,
            "Afterlife",
            "Nothing But Thieves",
            284.0
        ));
        assert!(!music_lyrics_match(
            &base,
            "Afterlife",
            "Nothing But Thieves",
            150.0
        ));
        assert!(!music_lyrics_match(
            &base,
            "Afterlife",
            "Avenged Sevenfold",
            284.0
        ));
        let mut instrumental = base.clone();
        instrumental.instrumental = true;
        assert!(!music_lyrics_match(
            &instrumental,
            "Afterlife",
            "Nothing But Thieves",
            284.0
        ));
        let mut empty = base;
        empty.synced_lyrics.clear();
        assert!(!music_lyrics_match(
            &empty,
            "Afterlife",
            "Nothing But Thieves",
            284.0
        ));
    }

    #[test]
    fn test_music_lyrics_score_prefers_synced() {
        let synced = LrclibTrack {
            duration: 200.0,
            synced_lyrics: "[00:01.00]x".into(),
            ..Default::default()
        };
        let plain = LrclibTrack {
            duration: 200.0,
            plain_lyrics: "x".into(),
            ..Default::default()
        };
        assert!(music_lyrics_score(&synced, 200.0) > music_lyrics_score(&plain, 200.0));
        let near = LrclibTrack {
            duration: 201.0,
            synced_lyrics: "x".into(),
            ..Default::default()
        };
        let far = LrclibTrack {
            duration: 208.0,
            synced_lyrics: "x".into(),
            ..Default::default()
        };
        assert!(music_lyrics_score(&near, 200.0) > music_lyrics_score(&far, 200.0));
    }

    #[test]
    fn test_music_track_key_ignores_repeated_metadata() {
        let a = MusicTrack {
            title: " Afterlife ".into(),
            artist: "Nothing But Thieves".into(),
            album: "Moral Panic".into(),
            length: 284.4,
            ..Default::default()
        };
        let b = MusicTrack {
            title: "Afterlife".into(),
            artist: "Nothing But Thieves".into(),
            album: "Moral Panic".into(),
            length: 284.2,
            ..Default::default()
        };
        assert_eq!(music_track_key(&a), music_track_key(&b));
        let mut c = b.clone();
        c.art_url = "https://i.scdn.co/image/x".into();
        assert_ne!(music_track_key(&b), music_track_key(&c));
    }

    #[test]
    fn test_music_lyrics_cache_round_trip() {
        let dir = temp_dir();
        let path = dir.join("lyrics.json");
        let lines = vec![MusicLine {
            t: 1.0,
            text: "a".into(),
        }];
        music_write_lyrics_cache(&path, &lines, &[], MUS_OK);
        let (got, _, status) = music_read_lyrics_cache(&path).unwrap();
        assert_eq!(status, MUS_OK);
        assert_eq!(got, lines);

        let stale = MusicLyricsCache {
            status: MUS_NONE.into(),
            at: (SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_secs() as i64)
                - 8 * 24 * 3600,
            ..Default::default()
        };
        let bytes = serde_json::to_vec(&stale).unwrap();
        write_file(&path, bytes);
        assert!(music_read_lyrics_cache(&path).is_none());
    }

    #[test]
    fn test_music_fetch_lyrics_prefers_synced_record() {
        let searched = Arc::new(AtomicUsize::new(0));
        let s2 = searched.clone();
        let srv = LocalServer::start(move |path| {
            let p = path.split('?').next().unwrap_or(path);
            if p == "/api/get" {
                let rec = LrclibTrack {
                    track_name: "Afterlife".into(),
                    artist_name: "Nothing But Thieves".into(),
                    duration: 284.0,
                    plain_lyrics: "no timestamps".into(),
                    ..Default::default()
                };
                return (200, serde_json::to_vec(&rec).unwrap());
            }
            s2.fetch_add(1, Ordering::SeqCst);
            let recs = vec![
                LrclibTrack {
                    track_name: "Afterlife".into(),
                    artist_name: "Other Band".into(),
                    duration: 284.0,
                    synced_lyrics: "[00:02.00]wrong".into(),
                    ..Default::default()
                },
                LrclibTrack {
                    track_name: "Afterlife".into(),
                    artist_name: "Nothing But Thieves".into(),
                    duration: 284.0,
                    synced_lyrics: "[00:01.00]right".into(),
                    ..Default::default()
                },
            ];
            (200, serde_json::to_vec(&recs).unwrap())
        });
        let s = state(temp_dir());
        let (lines, plain, status) = s
            .fetch_lyrics_from(
                &format!("{}/api/get", srv.url),
                &format!("{}/api/search", srv.url),
                "Afterlife",
                "Nothing But Thieves",
                "Moral Panic",
                284.0,
            )
            .unwrap();
        assert!(searched.load(Ordering::SeqCst) > 0);
        assert_eq!(status, MUS_OK);
        assert_eq!(lines.len(), 1);
        assert_eq!(lines[0].text, "right");
        assert!(plain.is_empty());
    }

    #[test]
    fn test_music_fetch_lyrics_falls_back_to_plain() {
        let srv = LocalServer::start(|path| {
            let p = path.split('?').next().unwrap_or(path);
            if p == "/api/get" {
                return (404, Vec::new());
            }
            let recs = vec![LrclibTrack {
                track_name: "Afterlife".into(),
                artist_name: "Nothing But Thieves".into(),
                duration: 284.0,
                plain_lyrics: "one\ntwo".into(),
                ..Default::default()
            }];
            (200, serde_json::to_vec(&recs).unwrap())
        });
        let s = state(temp_dir());
        let (lines, plain, status) = s
            .fetch_lyrics_from(
                &format!("{}/api/get", srv.url),
                &format!("{}/api/search", srv.url),
                "Afterlife",
                "Nothing But Thieves",
                "Moral Panic",
                284.0,
            )
            .unwrap();
        assert_eq!(status, MUS_PLAIN);
        assert!(lines.is_empty());
        assert_eq!(plain, vec!["one", "two"]);
    }

    #[test]
    fn test_music_fetch_lyrics_unreachable_is_an_error() {
        let srv = LocalServer::start(|_| (500, Vec::new()));
        let s = state(temp_dir());
        let res = s.fetch_lyrics_from(
            &format!("{}/api/get", srv.url),
            &format!("{}/api/search", srv.url),
            "Afterlife",
            "Nothing But Thieves",
            "Moral Panic",
            284.0,
        );
        assert!(res.is_err());
    }

    #[test]
    fn test_music_cache_art_rejects_non_image() {
        let hits = Arc::new(AtomicUsize::new(0));
        let h2 = hits.clone();
        let srv = LocalServer::start(move |path| {
            h2.fetch_add(1, Ordering::SeqCst);
            let p = path.split('?').next().unwrap_or(path);
            if p == "/missing.jpg" {
                return (200, b"<html>404</html>".to_vec());
            }
            (200, jpeg_body())
        });
        let s = state(temp_dir());
        assert!(s.cache_art(&format!("{}/missing.jpg", srv.url)).is_err());
        let path = s
            .cache_art(&format!("{}/cover.jpg", srv.url))
            .unwrap();
        let meta = fs::metadata(&path).unwrap();
        assert!(meta.len() as usize >= MUS_MIN_ART_BYTES);
        let before = hits.load(Ordering::SeqCst);
        let again = s.cache_art(&format!("{}/cover.jpg", srv.url)).unwrap();
        assert_eq!(again, path);
        assert_eq!(hits.load(Ordering::SeqCst), before);
    }

    #[test]
    fn test_music_local_art_needs_a_real_file() {
        let dir = temp_dir();
        let path = dir.join("cover.jpg");
        write_file(&path, jpeg_body());
        let p = path.to_string_lossy().into_owned();
        assert_eq!(
            music_local_art(&format!("file://{p}")),
            Some(p.clone())
        );
        let gone = dir.join("gone.jpg");
        assert!(music_local_art(&format!("file://{}", gone.to_string_lossy())).is_none());
        assert!(music_local_art("https://example.com/a.jpg").is_none());
    }

    #[test]
    fn test_music_itunes_full_size() {
        let got = music_itunes_full_size(
            "https://is1-ssl.mzstatic.com/image/thumb/x/100x100bb.jpg",
        );
        assert_eq!(
            got,
            "https://is1-ssl.mzstatic.com/image/thumb/x/1000x1000bb.jpg"
        );
    }

    #[test]
    fn test_spotify_track_id() {
        let cases = [
            (
                "https://open.spotify.com/track/5RBOcBpJXaNnHCGViJmYhh",
                "5RBOcBpJXaNnHCGViJmYhh",
            ),
            (
                "https://open.spotify.com/track/5RBOcBpJXaNnHCGViJmYhh?si=abc",
                "5RBOcBpJXaNnHCGViJmYhh",
            ),
            ("spotify:track:5RBOcBpJXaNnHCGViJmYhh", "5RBOcBpJXaNnHCGViJmYhh"),
            ("https://music.youtube.com/watch?v=x", ""),
            ("", ""),
        ];
        for (url, want) in cases {
            assert_eq!(
                spotify_track_id(&MusicTrack {
                    url: url.into(),
                    ..Default::default()
                }),
                want,
                "{url}"
            );
        }
    }

    #[test]
    fn test_canvas_file_for() {
        let _g = lock();
        let mut env = EnvGuard::new(&["XDG_CONFIG_HOME"]);
        let dir = temp_dir();
        env.set("XDG_CONFIG_HOME", &dir);
        let id = "5RBOcBpJXaNnHCGViJmYhh";
        assert_eq!(canvas_file_for(id), None);
        let cdir = dir.join("toren").join("canvas");
        fs::create_dir_all(&cdir).unwrap();
        let want = cdir.join(format!("{id}.mp4"));
        write_file(&want, "x");
        assert_eq!(
            canvas_file_for(id),
            Some(want.to_string_lossy().into_owned())
        );
        assert_eq!(canvas_file_for(""), None);
    }
}
