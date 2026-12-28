//! Task history (`ShareX.HistoryLib`): `History.db`, a SQLite database with the same table and value formats as
//! ShareX, so both read each other's history.

use anyhow::{Context, Result, bail};
use chrono::{DateTime, FixedOffset, Local};
use rusqlite::{Connection, OptionalExtension, params};
use std::cmp::Ordering;
use std::collections::BTreeMap;
use std::io::ErrorKind;
use std::path::Path;

pub mod filter;
pub mod timeline;

pub use filter::{HistoryFilter, Wildcard};
pub use timeline::{TimelineEntry, TimelineId, TimelineStatus, UnifiedTimeline};

/// Copies the history database at `db` to a new file `out` through SQLite itself (`VACUUM INTO`), so the copy is one
/// consistent database even while ShareX has the history open and writes to it, which a plain file copy of a live
/// database is not. `out` must not exist.
pub fn snapshot(db: &Path, out: &Path) -> Result<()> {
    let connection = Connection::open_with_flags(db, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)?;
    connection.busy_timeout(std::time::Duration::from_millis(5000))?;
    connection.execute("VACUUM INTO ?1", [out.to_string_lossy().as_ref()])?;
    Ok(())
}

/// Media category filter for unified main window history (SXLIP002).
///
/// Animated GIFs are grouped under [`MediaFilter::VideosAndGifs`] alongside MP4/WebM recordings so users can filter
/// cleanly between still screenshots ([`MediaFilter::Images`]) and motion captures.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum MediaFilter {
    #[default]
    All,
    Images,
    VideosAndGifs,
}

/// Paged, newest-first query over `History.db` and in-memory session entries (SXLIP002).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HistoryQuery {
    /// Case-insensitive substring matched against filename, filepath, URL, host, window title, tag, and OCR text.
    pub search: String,
    pub media: MediaFilter,
    pub favorites_only: bool,
    pub limit: usize,
    pub offset: usize,
}

impl Default for HistoryQuery {
    fn default() -> Self {
        Self {
            search: String::new(),
            media: MediaFilter::All,
            favorites_only: false,
            limit: 50,
            offset: 0,
        }
    }
}

/// One page returned by [`History::query`], ordered newest-first.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct HistoryPage {
    pub items: Vec<HistoryItem>,
    pub total_count: usize,
    pub has_more: bool,
}

/// Result of [`History::delete_entry_and_file`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DeleteFileOutcome {
    /// Whether a row existed and was removed from `History.db`.
    pub deleted_row: bool,
    /// Whether the referenced local file existed and was deleted from disk.
    pub deleted_file: bool,
    /// Whether the entry had a non-empty `file_path` that was already missing on disk.
    pub file_was_missing: bool,
}

/// One history entry (`HistoryItem`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct HistoryItem {
    pub id: i64,
    pub file_name: String,
    pub file_path: String,
    pub date_time: Option<DateTime<FixedOffset>>,
    /// The data type: `Image`, `Text`, `File`, `URL`.
    pub kind: String,
    /// The uploader's name.
    pub host: String,
    pub url: String,
    pub thumbnail_url: String,
    pub deletion_url: String,
    pub shortened_url: String,
    /// `WindowTitle`, `ProcessName`, `Favorite`, `Tag`, `OCR`.
    pub tags: BTreeMap<String, Option<String>>,
}

impl HistoryItem {
    pub fn window_title(&self) -> Option<&str> {
        self.tags.get("WindowTitle").and_then(|v| v.as_deref())
    }

    pub fn process_name(&self) -> Option<&str> {
        self.tags.get("ProcessName").and_then(|v| v.as_deref())
    }

    pub fn favorite(&self) -> bool {
        self.tags.contains_key("Favorite")
    }

    pub fn set_favorite(&mut self, favorite: bool) {
        if favorite {
            self.tags.insert("Favorite".into(), None);
        } else {
            self.tags.remove("Favorite");
        }
    }

    pub fn tag(&self) -> Option<&str> {
        self.tags.get("Tag").and_then(|v| v.as_deref())
    }

    pub fn set_tag(&mut self, tag: &str) {
        if tag.is_empty() {
            self.tags.remove("Tag");
        } else {
            self.tags.insert("Tag".into(), Some(tag.into()));
        }
    }

    pub fn ocr_text(&self) -> Option<&str> {
        self.tags.get("OCR").and_then(|v| v.as_deref())
    }

    pub fn set_ocr_text(&mut self, text: &str) {
        if text.is_empty() {
            self.tags.remove("OCR");
        } else {
            self.tags.insert("OCR".into(), Some(text.into()));
        }
    }

    /// Whether this entry references a local file path that no longer exists on disk.
    pub fn file_missing(&self) -> bool {
        !self.file_path.is_empty() && !Path::new(&self.file_path).exists()
    }

    /// Whether this entry matches the given [`MediaFilter`].
    pub fn matches_media(&self, filter: MediaFilter) -> bool {
        matches_media_fields(&self.file_name, &self.file_path, &self.url, &self.kind, filter)
    }

    /// Whether this entry matches `query`'s search text, media filter, and favorites toggle.
    pub fn matches_query(&self, query: &HistoryQuery) -> bool {
        matches_query_fields(
            &self.file_name,
            &self.file_path,
            &self.url,
            &self.host,
            &self.kind,
            &self.tags,
            query,
        )
    }
}

pub(crate) fn extract_extension<'a>(file_name: &'a str, file_path: &'a str, url: &'a str) -> Option<&'a str> {
    for candidate in [file_name, file_path] {
        if let Some(ext) = Path::new(candidate).extension().and_then(|e| e.to_str())
            && !ext.is_empty()
        {
            return Some(ext);
        }
    }
    if !url.is_empty() {
        let stripped = url.split(['?', '#']).next().unwrap_or(url);
        if let Some(ext) = Path::new(stripped).extension().and_then(|e| e.to_str())
            && !ext.is_empty()
        {
            return Some(ext);
        }
    }
    None
}

pub(crate) fn matches_media_fields(
    file_name: &str,
    file_path: &str,
    url: &str,
    kind: &str,
    filter: MediaFilter,
) -> bool {
    match filter {
        MediaFilter::All => true,
        MediaFilter::VideosAndGifs => {
            if kind.eq_ignore_ascii_case("Video") {
                return true;
            }
            extract_extension(file_name, file_path, url).is_some_and(is_video_or_gif_ext)
        }
        MediaFilter::Images => {
            if let Some(ext) = extract_extension(file_name, file_path, url) {
                if is_video_or_gif_ext(ext) {
                    return false;
                }
                if is_static_image_ext(ext) {
                    return true;
                }
            }
            kind.eq_ignore_ascii_case("Image")
        }
    }
}

fn is_video_or_gif_ext(ext: &str) -> bool {
    matches!(
        ext.to_ascii_lowercase().as_str(),
        "gif" | "mp4" | "webm" | "mkv" | "mov" | "avi" | "wmv" | "m4v" | "flv" | "mpeg" | "mpg"
    )
}

fn is_static_image_ext(ext: &str) -> bool {
    matches!(
        ext.to_ascii_lowercase().as_str(),
        "png" | "jpg" | "jpeg" | "bmp" | "webp" | "ico" | "tif" | "tiff" | "avif" | "heic" | "heif" | "svg"
    )
}

pub(crate) fn contains_case_insensitive(haystack: &str, needle_lower: &str) -> bool {
    if needle_lower.is_empty() {
        return true;
    }
    if haystack.is_empty() {
        return false;
    }
    if haystack.is_ascii() && needle_lower.is_ascii() {
        haystack
            .as_bytes()
            .windows(needle_lower.len())
            .any(|w| w.eq_ignore_ascii_case(needle_lower.as_bytes()))
    } else {
        haystack.to_lowercase().contains(needle_lower)
    }
}

pub(crate) fn matches_query_fields(
    file_name: &str,
    file_path: &str,
    url: &str,
    host: &str,
    kind: &str,
    tags: &BTreeMap<String, Option<String>>,
    query: &HistoryQuery,
) -> bool {
    if query.favorites_only && !tags.contains_key("Favorite") {
        return false;
    }
    if !matches_media_fields(file_name, file_path, url, kind, query.media) {
        return false;
    }
    let needle = query.search.trim();
    if needle.is_empty() {
        return true;
    }
    let needle_lower = needle.to_lowercase();
    if contains_case_insensitive(file_name, &needle_lower)
        || contains_case_insensitive(file_path, &needle_lower)
        || contains_case_insensitive(url, &needle_lower)
        || contains_case_insensitive(host, &needle_lower)
    {
        return true;
    }
    for key in ["WindowTitle", "Tag", "OCR"] {
        if let Some(Some(value)) = tags.get(key)
            && contains_case_insensitive(value, &needle_lower)
        {
            return true;
        }
    }
    false
}

/// Ordering comparator placing newest timestamps first, breaking ties by highest `Id` first.
pub(crate) fn cmp_newest_first(
    a_time: Option<DateTime<FixedOffset>>,
    a_id: i64,
    b_time: Option<DateTime<FixedOffset>>,
    b_id: i64,
) -> Ordering {
    let key = |t: Option<DateTime<FixedOffset>>| t.map(|d| (d.timestamp(), d.timestamp_subsec_nanos()));
    key(b_time).cmp(&key(a_time)).then_with(|| b_id.cmp(&a_id))
}

/// .NET's round-trip format (`DateTime.ToString("o")`) for local times: 7 fraction digits and the UTC offset.
pub fn format_date(date: &DateTime<FixedOffset>) -> String {
    use chrono::Timelike;
    // chrono has no 7-digit fraction; .NET ticks are 100 ns.
    let ticks = date.nanosecond() % 1_000_000_000 / 100;
    format!("{}.{ticks:07}{}", date.format("%Y-%m-%dT%H:%M:%S"), date.format("%:z"))
}

fn parse_date(text: &str) -> Option<DateTime<FixedOffset>> {
    if let Ok(d) = DateTime::parse_from_rfc3339(text) {
        return Some(d);
    }
    // Without an offset (`DateTimeKind.Unspecified`) the time is local. A time in the hour a clock change repeats is
    // the first of the two rather than no date at all.
    let naive = chrono::NaiveDateTime::parse_from_str(text, "%Y-%m-%dT%H:%M:%S%.f").ok()?;
    naive.and_local_timezone(Local).earliest().map(|d| d.fixed_offset())
}

pub fn now() -> DateTime<FixedOffset> {
    Local::now().fixed_offset()
}

/// `HistoryManagerSQLite`.
pub struct History {
    connection: Connection,
}

impl History {
    pub fn open(path: &Path) -> Result<Self> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let connection = Connection::open(path)?;
        connection.busy_timeout(std::time::Duration::from_millis(5000))?;
        connection.execute_batch(
            "PRAGMA journal_mode = WAL;
PRAGMA synchronous = NORMAL;
PRAGMA temp_store = MEMORY;
CREATE TABLE IF NOT EXISTS History (
    Id INTEGER PRIMARY KEY AUTOINCREMENT,
    FileName TEXT,
    FilePath TEXT,
    DateTime TEXT,
    Type TEXT,
    Host TEXT,
    URL TEXT,
    ThumbnailURL TEXT,
    DeletionURL TEXT,
    ShortenedURL TEXT,
    Tags TEXT
);
CREATE INDEX IF NOT EXISTS idx_history_datetime_id ON History (DateTime DESC, Id DESC);",
        )?;
        Ok(Self { connection })
    }

    fn row_to_item(row: &rusqlite::Row) -> rusqlite::Result<HistoryItem> {
        let text = |i: usize| -> String { row.get::<_, Option<String>>(i).ok().flatten().unwrap_or_default() };
        let tags: BTreeMap<String, Option<String>> = serde_json::from_str(&text(10)).ok().unwrap_or_default();
        Ok(HistoryItem {
            id: row.get(0)?,
            file_name: text(1),
            file_path: text(2),
            date_time: parse_date(&text(3)),
            kind: text(4),
            host: text(5),
            url: text(6),
            thumbnail_url: text(7),
            deletion_url: text(8),
            shortened_url: text(9),
            tags,
        })
    }

    pub fn load(&self) -> Result<Vec<HistoryItem>> {
        let mut stmt = self
            .connection
            .prepare("SELECT Id, FileName, FilePath, DateTime, Type, Host, URL, ThumbnailURL, DeletionURL, ShortenedURL, Tags FROM History;")?;
        let items = stmt.query_map([], Self::row_to_item)?.collect::<Result<Vec<_>, _>>()?;
        Ok(items)
    }

    /// Loads one history entry by its SQLite `Id`.
    pub fn get(&self, id: i64) -> Result<Option<HistoryItem>> {
        let mut stmt = self.connection.prepare(
            "SELECT Id, FileName, FilePath, DateTime, Type, Host, URL, ThumbnailURL, DeletionURL, ShortenedURL, Tags FROM History WHERE Id = ?1;",
        )?;
        Ok(stmt.query_row(params![id], Self::row_to_item).optional()?)
    }

    /// Queries `History.db` ordered newest-first with case-insensitive search, media filtering, favorites filtering,
    /// and `limit`/`offset` pagination.
    pub fn query(&self, query: &HistoryQuery) -> Result<HistoryPage> {
        let mut matched: Vec<HistoryItem> = self
            .load()?
            .into_iter()
            .filter(|item| item.matches_query(query))
            .collect();
        matched.sort_by(|a, b| cmp_newest_first(a.date_time, a.id, b.date_time, b.id));
        let total_count = matched.len();
        let start = query.offset.min(total_count);
        let end = start.saturating_add(query.limit).min(total_count);
        let items = matched.drain(start..end).collect();
        let has_more = end < total_count;
        Ok(HistoryPage { items, total_count, has_more })
    }

    fn values(item: &HistoryItem) -> [Option<String>; 10] {
        let opt = |s: &str| (!s.is_empty()).then(|| s.to_string());
        [
            opt(&item.file_name),
            opt(&item.file_path),
            item.date_time.as_ref().map(format_date),
            opt(&item.kind),
            opt(&item.host),
            opt(&item.url),
            opt(&item.thumbnail_url),
            opt(&item.deletion_url),
            opt(&item.shortened_url),
            (!item.tags.is_empty()).then(|| serde_json::to_string(&item.tags).unwrap_or_default()),
        ]
    }

    /// Adds items and sets their ids.
    pub fn append(&mut self, items: &mut [HistoryItem]) -> Result<()> {
        let tx = self.connection.transaction()?;
        let mut ids = Vec::with_capacity(items.len());
        for item in items.iter() {
            let v = Self::values(item);
            tx.execute(
                "INSERT INTO History (FileName, FilePath, DateTime, Type, Host, URL, ThumbnailURL, DeletionURL, ShortenedURL, Tags)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10);",
                params![v[0], v[1], v[2], v[3], v[4], v[5], v[6], v[7], v[8], v[9]],
            )?;
            ids.push(tx.last_insert_rowid());
        }
        tx.commit()?;
        for (item, id) in items.iter_mut().zip(ids) {
            item.id = id;
        }
        Ok(())
    }

    pub fn edit(&mut self, item: &HistoryItem) -> Result<()> {
        self.edit_many(std::slice::from_ref(item))
    }

    /// Saves several edited items in one transaction (Favorite on a selection).
    pub fn edit_many(&mut self, items: &[HistoryItem]) -> Result<()> {
        let tx = self.connection.transaction()?;
        for item in items {
            let v = Self::values(item);
            tx.execute(
                "UPDATE History SET FileName = ?1, FilePath = ?2, DateTime = ?3, Type = ?4, Host = ?5, URL = ?6, ThumbnailURL = ?7,
                 DeletionURL = ?8, ShortenedURL = ?9, Tags = ?10 WHERE Id = ?11;",
                params![v[0], v[1], v[2], v[3], v[4], v[5], v[6], v[7], v[8], v[9], item.id],
            )?;
        }
        tx.commit()?;
        Ok(())
    }

    /// Toggles the `Favorite` tag for `id`, persists it to `History.db`, and returns the new favorite state.
    pub fn toggle_favorite(&mut self, id: i64) -> Result<bool> {
        let Some(mut item) = self.get(id)? else {
            bail!("history entry {id} not found");
        };
        let next = !item.favorite();
        item.set_favorite(next);
        self.edit(&item)?;
        Ok(next)
    }

    /// Removes only the `History.db` row for `id`, leaving any file on disk untouched.
    /// Returns `true` if a row was deleted.
    pub fn delete_entry(&mut self, id: i64) -> Result<bool> {
        let changed = self.connection.execute("DELETE FROM History WHERE Id = ?1;", params![id])?;
        Ok(changed > 0)
    }

    /// Explicitly removes the local file referenced by `id` (if present) and then deletes the `History.db` row.
    ///
    /// If the referenced file is already missing on disk (`NotFound`), the stale DB row is still deleted and
    /// `file_was_missing` is reported as `true`. Any other filesystem error (permissions, directory, locked file)
    /// is returned without deleting the DB row so nothing fails silently.
    pub fn delete_entry_and_file(&mut self, id: i64) -> Result<DeleteFileOutcome> {
        let Some(item) = self.get(id)? else {
            return Ok(DeleteFileOutcome::default());
        };
        let mut outcome = DeleteFileOutcome::default();
        if !item.file_path.is_empty() {
            match std::fs::remove_file(&item.file_path) {
                Ok(()) => outcome.deleted_file = true,
                Err(err) if err.kind() == ErrorKind::NotFound => outcome.file_was_missing = true,
                Err(err) => {
                    return Err(err).with_context(|| {
                        format!("failed to delete local file for history entry {id}: {}", item.file_path)
                    });
                }
            }
        }
        outcome.deleted_row = self.delete_entry(id)?;
        Ok(outcome)
    }

    pub fn delete(&mut self, ids: &[i64]) -> Result<()> {
        let tx = self.connection.transaction()?;
        for id in ids {
            tx.execute("DELETE FROM History WHERE Id = ?1;", params![id])?;
        }
        tx.commit()?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering as AtomicOrdering};

    fn unique_temp_dir(label: &str) -> std::path::PathBuf {
        static NEXT: AtomicU64 = AtomicU64::new(1);
        let n = NEXT.fetch_add(1, AtomicOrdering::Relaxed);
        let dir = std::env::temp_dir().join(format!("sharex-history-{label}-{}-{n}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn ts(iso: &str) -> Option<DateTime<FixedOffset>> {
        Some(DateTime::parse_from_rfc3339(iso).unwrap())
    }

    #[test]
    fn a_snapshot_of_an_open_database_is_a_readable_copy() {
        let dir = unique_temp_dir("snapshot");
        let mut h = History::open(&dir.join("History.db")).unwrap();
        let mut item = HistoryItem { file_name: "a.png".into(), kind: "Image".into(), date_time: Some(now()), ..Default::default() };
        h.append(std::slice::from_mut(&mut item)).unwrap();
        snapshot(&dir.join("History.db"), &dir.join("copy.db")).unwrap();
        // The copy has the entry and stands on its own.
        let copy = History::open(&dir.join("copy.db")).unwrap().load().unwrap();
        assert_eq!(copy.len(), 1);
        assert_eq!(copy[0].file_name, "a.png");
        // An existing target is refused rather than merged into.
        assert!(snapshot(&dir.join("History.db"), &dir.join("copy.db")).is_err());
        drop(h);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn round_trip() {
        let dir = unique_temp_dir("roundtrip");
        let path = dir.join("History.db");
        let mut h = History::open(&path).unwrap();
        let mut item = HistoryItem {
            file_name: "a.png".into(),
            file_path: "C:\\a.png".into(),
            date_time: Some(now()),
            kind: "Image".into(),
            ..Default::default()
        };
        item.tags.insert("WindowTitle".into(), Some("Notepad".into()));
        item.set_favorite(true);
        h.append(std::slice::from_mut(&mut item)).unwrap();
        assert!(item.id > 0);
        let loaded = h.load().unwrap();
        assert_eq!(loaded.len(), 1);
        assert_eq!(loaded[0].window_title(), Some("Notepad"));
        assert!(loaded[0].favorite());
        assert_eq!(loaded[0].date_time.map(|d| d.timestamp()), item.date_time.map(|d| d.timestamp()));
        h.delete(&[item.id]).unwrap();
        assert!(h.load().unwrap().is_empty());
        drop(h);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn dates_like_dotnet() {
        let d = DateTime::parse_from_rfc3339("2026-11-19T01:43:12.1234567+02:00").unwrap();
        assert_eq!(format_date(&d), "2026-11-19T01:43:12.1234567+02:00");
        assert!(parse_date("2025-01-02T03:04:05.1230000").is_some());
    }

    /// A local time with no offset that falls in a repeated hour (an ambiguous one) still has a date.
    #[test]
    fn an_ambiguous_local_time_keeps_its_date() {
        use chrono::TimeZone;
        // A half hour inside this zone's fall-back hour of 2025, when it has one (a zone without clock changes has none).
        let start = chrono::NaiveDate::from_ymd_opt(2025, 1, 1).unwrap().and_hms_opt(0, 0, 0).unwrap();
        let ambiguous = (0..365 * 24)
            .map(|h| start + chrono::Duration::hours(h) + chrono::Duration::minutes(30))
            .find(|t| matches!(Local.from_local_datetime(t), chrono::LocalResult::Ambiguous(..)));
        if let Some(t) = ambiguous {
            assert!(parse_date(&t.format("%Y-%m-%dT%H:%M:%S%.f").to_string()).is_some());
        }
    }

    #[test]
    fn query_orders_newest_first_and_paginates() {
        let dir = unique_temp_dir("paging");
        let mut h = History::open(&dir.join("History.db")).unwrap();
        let mut items = vec![
            HistoryItem { file_name: "oldest.png".into(), kind: "Image".into(), date_time: ts("2026-12-01T10:00:00+08:00"), ..Default::default() },
            HistoryItem { file_name: "newest.png".into(), kind: "Image".into(), date_time: ts("2026-12-03T10:00:00+08:00"), ..Default::default() },
            HistoryItem { file_name: "middle.png".into(), kind: "Image".into(), date_time: ts("2026-12-02T10:00:00+08:00"), ..Default::default() },
            HistoryItem { file_name: "same_time_a.png".into(), kind: "Image".into(), date_time: ts("2026-12-02T10:00:00+08:00"), ..Default::default() },
        ];
        h.append(&mut items).unwrap();

        let p1 = h.query(&HistoryQuery { limit: 2, offset: 0, ..Default::default() }).unwrap();
        assert_eq!(p1.total_count, 4);
        assert!(p1.has_more);
        assert_eq!(p1.items.iter().map(|i| i.file_name.as_str()).collect::<Vec<_>>(), ["newest.png", "same_time_a.png"]);

        let p2 = h.query(&HistoryQuery { limit: 2, offset: 2, ..Default::default() }).unwrap();
        assert_eq!(p2.total_count, 4);
        assert!(!p2.has_more);
        assert_eq!(p2.items.iter().map(|i| i.file_name.as_str()).collect::<Vec<_>>(), ["middle.png", "oldest.png"]);

        let p3 = h.query(&HistoryQuery { limit: 2, offset: 10, ..Default::default() }).unwrap();
        assert_eq!(p3.total_count, 4);
        assert!(!p3.has_more);
        assert!(p3.items.is_empty());

        drop(h);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn query_search_matches_all_fields_including_ocr_and_filters_media() {
        let dir = unique_temp_dir("search-media");
        let mut h = History::open(&dir.join("History.db")).unwrap();

        let mut png = HistoryItem {
            file_name: "invoice_2026.png".into(),
            file_path: "/captures/finance/invoice_2026.png".into(),
            kind: "Image".into(),
            host: "Amazon S3".into(),
            url: "https://cdn.example.com/inv/42.png".into(),
            date_time: ts("2026-12-10T09:00:00+08:00"),
            ..Default::default()
        };
        png.tags.insert("WindowTitle".into(), Some("Firefox Billing Portal".into()));
        png.set_tag("receipt");
        png.set_ocr_text("Total Due: $199.50 AUD");

        let mut gif = HistoryItem {
            file_name: "scroll_demo.gif".into(),
            file_path: "/captures/scroll_demo.gif".into(),
            kind: "Image".into(),
            host: "img.fish".into(),
            url: "https://img.fish/abc123.gif".into(),
            date_time: ts("2026-12-11T09:00:00+08:00"),
            ..Default::default()
        };
        gif.set_favorite(true);

        let mp4 = HistoryItem {
            file_name: "recording_01.mp4".into(),
            file_path: "/captures/recording_01.mp4".into(),
            kind: "File".into(),
            host: "Amazon S3".into(),
            url: "https://s3.amazonaws.com/bucket/recording_01.mp4".into(),
            date_time: ts("2026-12-12T09:00:00+08:00"),
            ..Default::default()
        };

        h.append(&mut [png, gif, mp4]).unwrap();

        // Media filters: static Images vs VideosAndGifs (GIF + MP4)
        let imgs = h.query(&HistoryQuery { media: MediaFilter::Images, ..Default::default() }).unwrap();
        assert_eq!(imgs.items.iter().map(|i| i.file_name.as_str()).collect::<Vec<_>>(), ["invoice_2026.png"]);

        let vids = h.query(&HistoryQuery { media: MediaFilter::VideosAndGifs, ..Default::default() }).unwrap();
        assert_eq!(vids.items.iter().map(|i| i.file_name.as_str()).collect::<Vec<_>>(), ["recording_01.mp4", "scroll_demo.gif"]);

        // Search across filename, filepath, URL, host, window title, tag, and OCR (case-insensitive)
        for (needle, expected) in [
            ("INVOICE", "invoice_2026.png"),
            ("/finance/", "invoice_2026.png"),
            ("img.fish", "scroll_demo.gif"),
            ("cdn.example.com/inv", "invoice_2026.png"),
            ("billing portal", "invoice_2026.png"),
            ("RECEIPT", "invoice_2026.png"),
            ("$199.50 aud", "invoice_2026.png"),
            ("recording_01", "recording_01.mp4"),
        ] {
            let page = h.query(&HistoryQuery { search: needle.into(), ..Default::default() }).unwrap();
            assert_eq!(page.items.len(), 1, "needle={needle}");
            assert_eq!(page.items[0].file_name, expected, "needle={needle}");
        }

        // Favorites filter
        let favs = h.query(&HistoryQuery { favorites_only: true, ..Default::default() }).unwrap();
        assert_eq!(favs.items.iter().map(|i| i.file_name.as_str()).collect::<Vec<_>>(), ["scroll_demo.gif"]);

        drop(h);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn toggle_favorite_and_safe_vs_file_delete() {
        let dir = unique_temp_dir("mutations");
        let db = dir.join("History.db");
        let keep_file = dir.join("keep.png");
        let remove_file = dir.join("remove.png");
        let bad_dir = dir.join("not_a_file");
        std::fs::write(&keep_file, b"png-1").unwrap();
        std::fs::write(&remove_file, b"png-2").unwrap();
        std::fs::create_dir_all(&bad_dir).unwrap();

        let mut h = History::open(&db).unwrap();
        let mut items = vec![
            HistoryItem { file_name: "keep.png".into(), file_path: keep_file.to_string_lossy().into_owned(), kind: "Image".into(), ..Default::default() },
            HistoryItem { file_name: "remove.png".into(), file_path: remove_file.to_string_lossy().into_owned(), kind: "Image".into(), ..Default::default() },
            HistoryItem { file_name: "stale.png".into(), file_path: dir.join("already_gone.png").to_string_lossy().into_owned(), kind: "Image".into(), ..Default::default() },
            HistoryItem { file_name: "dir.png".into(), file_path: bad_dir.to_string_lossy().into_owned(), kind: "Image".into(), ..Default::default() },
        ];
        h.append(&mut items).unwrap();

        // Toggle favorite persists to SQLite
        assert!(h.toggle_favorite(items[0].id).unwrap());
        assert!(History::open(&db).unwrap().get(items[0].id).unwrap().unwrap().favorite());
        assert!(!h.toggle_favorite(items[0].id).unwrap());
        assert!(!History::open(&db).unwrap().get(items[0].id).unwrap().unwrap().favorite());

        // Safe delete removes DB row only and keeps file on disk
        assert!(h.delete_entry(items[0].id).unwrap());
        assert!(!h.delete_entry(items[0].id).unwrap());
        assert!(keep_file.exists());
        assert!(h.get(items[0].id).unwrap().is_none());

        // Delete entry + file removes both
        let out = h.delete_entry_and_file(items[1].id).unwrap();
        assert_eq!(out, DeleteFileOutcome { deleted_row: true, deleted_file: true, file_was_missing: false });
        assert!(!remove_file.exists());
        assert!(h.get(items[1].id).unwrap().is_none());

        // Delete entry + file on an already-missing file still removes stale DB row
        let stale = h.delete_entry_and_file(items[2].id).unwrap();
        assert_eq!(stale, DeleteFileOutcome { deleted_row: true, deleted_file: false, file_was_missing: true });
        assert!(h.get(items[2].id).unwrap().is_none());

        // Filesystem error (trying to remove_file a directory) returns Err and preserves DB row
        let err = h.delete_entry_and_file(items[3].id).unwrap_err();
        assert!(err.to_string().contains("failed to delete local file"), "{err}");
        assert!(h.get(items[3].id).unwrap().is_some());

        drop(h);
        let _ = std::fs::remove_dir_all(dir);
    }
}
