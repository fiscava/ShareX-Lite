//! UI-agnostic unified timeline model (SXLIP002): combines newest-first in-flight live tasks and unsaved
//! clipboard-only session items (in memory only, cleared on restart) with paged `History.db` entries underneath.

use crate::{
    DeleteFileOutcome, History, HistoryItem, HistoryQuery, MediaFilter, cmp_newest_first, matches_media_fields,
    matches_query_fields, now,
};
use anyhow::Result;
use chrono::{DateTime, FixedOffset};
use std::collections::{BTreeMap, HashSet};
use std::path::Path;

/// Unique identifier for an item in [`UnifiedTimeline`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum TimelineId {
    /// Active (or failed) in-flight capture/encode/upload task in memory.
    Live(u64),
    /// Completed unsaved clipboard-only capture kept in memory for the current session only.
    Session(u64),
    /// Row stored in `History.db`.
    Persisted(i64),
}

/// Lifecycle state of a [`TimelineEntry`].
#[derive(Clone, Debug, PartialEq)]
pub enum TimelineStatus {
    /// Capturing, encoding, or uploading; `progress` is `0.0..=1.0` when known.
    InProgress { label: String, progress: Option<f32> },
    /// Clipboard-only capture that was neither saved to disk nor uploaded (disappears on restart).
    SessionOnly,
    /// Saved to `History.db`.
    Persisted,
    /// In-flight task ended with an error before persisting.
    Failed { message: String },
}

/// One row or thumbnail card in the unified main window timeline.
#[derive(Clone, Debug, PartialEq)]
pub struct TimelineEntry {
    pub id: TimelineId,
    pub status: TimelineStatus,
    pub file_name: String,
    pub file_path: String,
    pub date_time: Option<DateTime<FixedOffset>>,
    pub kind: String,
    pub host: String,
    pub url: String,
    pub thumbnail_url: String,
    pub deletion_url: String,
    pub shortened_url: String,
    pub tags: BTreeMap<String, Option<String>>,
    /// `true` when `file_path` is set but the local file no longer exists on disk.
    /// Remote URLs (`url`, `host`) remain intact so users can still open/copy remote links or remove the stale row.
    pub file_missing: bool,
}

impl TimelineEntry {
    /// Builds a persisted timeline entry from a `History.db` row, checking whether its local file exists.
    pub fn from_history(item: HistoryItem) -> Self {
        let file_missing = item.file_missing();
        Self {
            id: TimelineId::Persisted(item.id),
            status: TimelineStatus::Persisted,
            file_name: item.file_name,
            file_path: item.file_path,
            date_time: item.date_time,
            kind: item.kind,
            host: item.host,
            url: item.url,
            thumbnail_url: item.thumbnail_url,
            deletion_url: item.deletion_url,
            shortened_url: item.shortened_url,
            tags: item.tags,
            file_missing,
        }
    }

    pub fn is_persisted(&self) -> bool {
        matches!(self.id, TimelineId::Persisted(_))
    }

    pub fn history_id(&self) -> Option<i64> {
        match self.id {
            TimelineId::Persisted(id) => Some(id),
            TimelineId::Live(_) | TimelineId::Session(_) => None,
        }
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

    pub fn window_title(&self) -> Option<&str> {
        self.tags.get("WindowTitle").and_then(|v| v.as_deref())
    }

    pub fn tag(&self) -> Option<&str> {
        self.tags.get("Tag").and_then(|v| v.as_deref())
    }

    pub fn ocr_text(&self) -> Option<&str> {
        self.tags.get("OCR").and_then(|v| v.as_deref())
    }

    pub fn has_remote_url(&self) -> bool {
        !self.url.is_empty()
    }

    pub fn can_open_local_file(&self) -> bool {
        !self.file_path.is_empty() && !self.file_missing
    }

    pub fn matches_media(&self, filter: MediaFilter) -> bool {
        matches_media_fields(&self.file_name, &self.file_path, &self.url, &self.kind, filter)
    }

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

    /// Re-checks whether `file_path` exists on disk. In-progress tasks are never marked missing.
    pub fn refresh_file_missing(&mut self) {
        self.file_missing = !matches!(self.status, TimelineStatus::InProgress { .. })
            && !self.file_path.is_empty()
            && !Path::new(&self.file_path).exists();
    }
}

/// UI-agnostic state for ShareX-Lite's Unified Main Window (SXLIP002).
///
/// Ephemeral entries (in-flight live tasks and unsaved clipboard-only captures) live only in memory at the top of the
/// timeline and are never written to `History.db`. Persisted `History.db` entries are loaded asynchronously in pages
/// underneath and deduplicated seamlessly when live tasks complete.
#[derive(Clone, Debug)]
pub struct UnifiedTimeline {
    ephemeral: Vec<TimelineEntry>,
    persisted: Vec<TimelineEntry>,
    query: HistoryQuery,
    total_persisted: usize,
    has_more: bool,
    next_ephemeral_id: u64,
}

impl Default for UnifiedTimeline {
    fn default() -> Self {
        Self::new(50)
    }
}

impl UnifiedTimeline {
    pub fn new(page_size: usize) -> Self {
        Self {
            ephemeral: Vec::new(),
            persisted: Vec::new(),
            query: HistoryQuery { limit: page_size.max(1), ..Default::default() },
            total_persisted: 0,
            has_more: false,
            next_ephemeral_id: 1,
        }
    }

    pub fn query(&self) -> &HistoryQuery {
        &self.query
    }

    pub fn total_persisted(&self) -> usize {
        self.total_persisted
    }

    pub fn has_more(&self) -> bool {
        self.has_more
    }

    pub fn ephemeral_count(&self) -> usize {
        self.ephemeral.len()
    }

    pub fn persisted_loaded_count(&self) -> usize {
        self.persisted.len()
    }

    /// Returns the combined newest-first view: matching in-memory live/session entries at the top, followed by loaded
    /// `History.db` entries underneath.
    pub fn entries(&self) -> Vec<&TimelineEntry> {
        self.ephemeral
            .iter()
            .filter(|e| e.matches_query(&self.query))
            .chain(self.persisted.iter())
            .collect()
    }

    /// Loads the first page from `History.db` using the current search and filter settings.
    pub fn load_first_page(&mut self, history: &History) -> Result<()> {
        self.query.offset = 0;
        let page = history.query(&self.query)?;
        self.persisted = page.items.into_iter().map(TimelineEntry::from_history).collect();
        self.total_persisted = page.total_count;
        self.has_more = page.has_more;
        Ok(())
    }

    /// Fetches the next page from `History.db` and appends any entries not already loaded.
    /// Returns the number of newly appended items.
    pub fn load_next_page(&mut self, history: &History) -> Result<usize> {
        if !self.has_more {
            return Ok(0);
        }
        let mut next_query = self.query.clone();
        next_query.offset = self.persisted.len();
        let page = history.query(&next_query)?;
        let mut seen: HashSet<i64> = self.persisted.iter().filter_map(TimelineEntry::history_id).collect();
        let mut added = 0;
        for item in page.items {
            if seen.insert(item.id) {
                self.persisted.push(TimelineEntry::from_history(item));
                added += 1;
            }
        }
        self.total_persisted = page.total_count;
        self.has_more = page.has_more;
        Ok(added)
    }

    /// Replaces the active search/filter query (resetting pagination to page 0) and reloads from `History.db`.
    pub fn set_query(&mut self, mut query: HistoryQuery, history: &History) -> Result<()> {
        query.limit = query.limit.max(1);
        query.offset = 0;
        self.query = query;
        self.load_first_page(history)
    }

    /// Re-checks `file_missing` on every loaded entry (e.g. after files are moved or deleted externally).
    pub fn refresh_file_states(&mut self) {
        for entry in &mut self.ephemeral {
            entry.refresh_file_missing();
        }
        for entry in &mut self.persisted {
            entry.refresh_file_missing();
        }
    }

    /// Inserts an in-flight capture/upload task at the top of the timeline (in memory only) and returns its live id.
    pub fn start_live_task(
        &mut self,
        file_name: impl Into<String>,
        kind: impl Into<String>,
        label: impl Into<String>,
    ) -> u64 {
        let id = self.alloc_ephemeral_id();
        self.ephemeral.insert(
            0,
            TimelineEntry {
                id: TimelineId::Live(id),
                status: TimelineStatus::InProgress { label: label.into(), progress: None },
                file_name: file_name.into(),
                file_path: String::new(),
                date_time: Some(now()),
                kind: kind.into(),
                host: String::new(),
                url: String::new(),
                thumbnail_url: String::new(),
                deletion_url: String::new(),
                shortened_url: String::new(),
                tags: BTreeMap::new(),
                file_missing: false,
            },
        );
        id
    }

    /// Updates status text and optional `0.0..=1.0` progress on an in-flight live task.
    pub fn update_live_task(&mut self, live_id: u64, label: impl Into<String>, progress: Option<f32>) -> bool {
        let Some(entry) = self.ephemeral.iter_mut().find(|e| e.id == TimelineId::Live(live_id)) else {
            return false;
        };
        entry.status = TimelineStatus::InProgress {
            label: label.into(),
            progress: progress.map(|p| p.clamp(0.0, 1.0)),
        };
        true
    }

    /// Marks an in-flight live task as failed while keeping it visible in memory until dismissed.
    pub fn fail_live_task(&mut self, live_id: u64, message: impl Into<String>) -> bool {
        let Some(entry) = self.ephemeral.iter_mut().find(|e| e.id == TimelineId::Live(live_id)) else {
            return false;
        };
        entry.status = TimelineStatus::Failed { message: message.into() };
        true
    }

    /// Records a completed unsaved clipboard-only capture in memory at the top of the timeline.
    /// Never written to `History.db`; disappears on next application start.
    pub fn add_clipboard_only(
        &mut self,
        file_name: impl Into<String>,
        kind: impl Into<String>,
        window_title: Option<String>,
    ) -> u64 {
        let id = self.alloc_ephemeral_id();
        let mut tags = BTreeMap::new();
        if let Some(title) = window_title
            && !title.is_empty()
        {
            tags.insert("WindowTitle".into(), Some(title));
        }
        self.ephemeral.insert(
            0,
            TimelineEntry {
                id: TimelineId::Session(id),
                status: TimelineStatus::SessionOnly,
                file_name: file_name.into(),
                file_path: String::new(),
                date_time: Some(now()),
                kind: kind.into(),
                host: String::new(),
                url: String::new(),
                thumbnail_url: String::new(),
                deletion_url: String::new(),
                shortened_url: String::new(),
                tags,
                file_missing: false,
            },
        );
        id
    }

    /// Converts an in-flight live task in-place into an unsaved clipboard-only session item (never persisted to SQLite).
    pub fn complete_as_clipboard_only(
        &mut self,
        live_id: u64,
        file_name: Option<String>,
        window_title: Option<String>,
    ) -> Option<u64> {
        let pos = self.ephemeral.iter().position(|e| e.id == TimelineId::Live(live_id))?;
        let session_id = self.alloc_ephemeral_id();
        let entry = &mut self.ephemeral[pos];
        entry.id = TimelineId::Session(session_id);
        entry.status = TimelineStatus::SessionOnly;
        if let Some(name) = file_name {
            entry.file_name = name;
        }
        if let Some(title) = window_title
            && !title.is_empty()
        {
            entry.tags.insert("WindowTitle".into(), Some(title));
        }
        entry.file_missing = false;
        Some(session_id)
    }

    /// Promotes a completed live task into its persisted `History.db` entry, removing the live placeholder and
    /// deduplicating any existing entry with the same `HistoryItem.id` so no duplicate ever appears.
    pub fn promote_live_task(&mut self, live_id: u64, persisted_item: HistoryItem) {
        self.ephemeral.retain(|e| e.id != TimelineId::Live(live_id));
        self.upsert_persisted(persisted_item);
    }

    /// Promotes a clipboard-only session item (for example, if the user uploads it later) into a persisted `History.db`
    /// entry without leaving a duplicate session entry behind.
    pub fn promote_session_item(&mut self, session_id: u64, persisted_item: HistoryItem) {
        self.ephemeral.retain(|e| e.id != TimelineId::Session(session_id));
        self.upsert_persisted(persisted_item);
    }

    /// Toggles favorite status on `id`. Persisted entries update `History.db`; ephemeral entries update in memory only.
    pub fn toggle_favorite(&mut self, id: TimelineId, history: &mut History) -> Result<bool> {
        match id {
            TimelineId::Persisted(hid) => {
                let next = history.toggle_favorite(hid)?;
                if let Some(pos) = self.persisted.iter().position(|e| e.id == id) {
                    self.persisted[pos].set_favorite(next);
                    if self.query.favorites_only && !next {
                        self.persisted.remove(pos);
                        self.total_persisted = self.total_persisted.saturating_sub(1);
                    }
                }
                Ok(next)
            }
            TimelineId::Live(_) | TimelineId::Session(_) => {
                if let Some(entry) = self.ephemeral.iter_mut().find(|e| e.id == id) {
                    let next = !entry.favorite();
                    entry.set_favorite(next);
                    Ok(next)
                } else {
                    Ok(false)
                }
            }
        }
    }

    /// Removes `id` from the timeline (and from `History.db` if persisted), leaving any local file untouched.
    pub fn remove_entry(&mut self, id: TimelineId, history: &mut History) -> Result<bool> {
        match id {
            TimelineId::Persisted(hid) => {
                let deleted = history.delete_entry(hid)?;
                if let Some(pos) = self.persisted.iter().position(|e| e.id == id) {
                    self.persisted.remove(pos);
                }
                if deleted {
                    self.total_persisted = self.total_persisted.saturating_sub(1);
                }
                Ok(deleted)
            }
            TimelineId::Live(_) | TimelineId::Session(_) => {
                let before = self.ephemeral.len();
                self.ephemeral.retain(|e| e.id != id);
                Ok(self.ephemeral.len() < before)
            }
        }
    }

    /// Explicitly removes both the local file (if present) and the history row for `id`.
    pub fn delete_entry_and_file(&mut self, id: TimelineId, history: &mut History) -> Result<DeleteFileOutcome> {
        match id {
            TimelineId::Persisted(hid) => {
                let outcome = history.delete_entry_and_file(hid)?;
                if outcome.deleted_row {
                    self.persisted.retain(|e| e.id != id);
                    self.total_persisted = self.total_persisted.saturating_sub(1);
                }
                Ok(outcome)
            }
            TimelineId::Live(_) | TimelineId::Session(_) => {
                let before = self.ephemeral.len();
                self.ephemeral.retain(|e| e.id != id);
                Ok(DeleteFileOutcome {
                    deleted_row: self.ephemeral.len() < before,
                    deleted_file: false,
                    file_was_missing: false,
                })
            }
        }
    }

    fn alloc_ephemeral_id(&mut self) -> u64 {
        let id = self.next_ephemeral_id;
        self.next_ephemeral_id += 1;
        id
    }

    fn upsert_persisted(&mut self, item: HistoryItem) {
        let target_id = TimelineId::Persisted(item.id);
        let existed = self.persisted.iter().any(|e| e.id == target_id);
        self.persisted.retain(|e| e.id != target_id);

        if item.matches_query(&self.query) {
            let entry = TimelineEntry::from_history(item);
            let insert_at = self
                .persisted
                .iter()
                .position(|existing| {
                    cmp_newest_first(
                        entry.date_time,
                        entry.history_id().unwrap_or_default(),
                        existing.date_time,
                        existing.history_id().unwrap_or_default(),
                    )
                    .is_le()
                })
                .unwrap_or(self.persisted.len());
            self.persisted.insert(insert_at, entry);
            if !existed {
                self.total_persisted += 1;
            }
        } else if existed {
            self.total_persisted = self.total_persisted.saturating_sub(1);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering as AtomicOrdering};

    fn unique_temp_dir(label: &str) -> std::path::PathBuf {
        static NEXT: AtomicU64 = AtomicU64::new(1);
        let n = NEXT.fetch_add(1, AtomicOrdering::Relaxed);
        let dir = std::env::temp_dir().join(format!("sharex-timeline-{label}-{}-{n}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn ts(iso: &str) -> Option<DateTime<FixedOffset>> {
        Some(DateTime::parse_from_rfc3339(iso).unwrap())
    }

    #[test]
    fn clipboard_only_items_stay_in_memory_and_disappear_on_restart() {
        let dir = unique_temp_dir("clipboard");
        let db = dir.join("History.db");
        let mut history = History::open(&db).unwrap();
        let mut persisted = HistoryItem {
            file_name: "saved.png".into(),
            kind: "Image".into(),
            date_time: ts("2026-12-10T10:00:00+08:00"),
            ..Default::default()
        };
        history.append(std::slice::from_mut(&mut persisted)).unwrap();

        let mut timeline = UnifiedTimeline::new(20);
        timeline.load_first_page(&history).unwrap();
        let live_id = timeline.start_live_task("clip_1.png", "Image", "Capturing...");
        let session_id = timeline
            .complete_as_clipboard_only(live_id, Some("Clipboard_01.png".into()), Some("Terminal".into()))
            .unwrap();
        let _second_session = timeline.add_clipboard_only("Clipboard_02.png", "Image", None);

        let names: Vec<&str> = timeline.entries().into_iter().map(|e| e.file_name.as_str()).collect();
        assert_eq!(names, ["Clipboard_02.png", "Clipboard_01.png", "saved.png"]);
        assert_eq!(timeline.entries()[1].id, TimelineId::Session(session_id));
        assert_eq!(timeline.entries()[1].status, TimelineStatus::SessionOnly);

        // History.db was never polluted with clipboard-only captures
        assert_eq!(history.load().unwrap().len(), 1);

        // Simulated restart: fresh UnifiedTimeline loads only persisted History.db rows
        let mut restarted = UnifiedTimeline::new(20);
        restarted.load_first_page(&history).unwrap();
        let after_restart: Vec<&str> = restarted.entries().into_iter().map(|e| e.file_name.as_str()).collect();
        assert_eq!(after_restart, ["saved.png"]);

        drop(history);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn live_task_promotion_deduplicates_and_keeps_pagination_duplicate_free() {
        let dir = unique_temp_dir("promote");
        let db = dir.join("History.db");
        let mut history = History::open(&db).unwrap();
        let mut seed = vec![
            HistoryItem { file_name: "old_1.png".into(), kind: "Image".into(), date_time: ts("2026-12-01T10:00:00+08:00"), ..Default::default() },
            HistoryItem { file_name: "old_2.png".into(), kind: "Image".into(), date_time: ts("2026-12-02T10:00:00+08:00"), ..Default::default() },
            HistoryItem { file_name: "old_3.png".into(), kind: "Image".into(), date_time: ts("2026-12-03T10:00:00+08:00"), ..Default::default() },
        ];
        history.append(&mut seed).unwrap();

        let mut timeline = UnifiedTimeline::new(2);
        timeline.load_first_page(&history).unwrap();
        assert_eq!(timeline.entries().iter().map(|e| e.file_name.as_str()).collect::<Vec<_>>(), ["old_3.png", "old_2.png"]);
        assert!(timeline.has_more());

        // Start a live upload task at the top
        let live_id = timeline.start_live_task("fresh.png", "Image", "Uploading to img.fish...");
        assert!(timeline.update_live_task(live_id, "Uploading 50%", Some(0.5)));
        assert_eq!(timeline.entries()[0].id, TimelineId::Live(live_id));

        // Task finishes: persists to History.db and promotes into timeline without duplicates
        let mut saved = HistoryItem {
            file_name: "fresh.png".into(),
            kind: "Image".into(),
            host: "img.fish".into(),
            url: "https://img.fish/fresh.png".into(),
            date_time: ts("2026-12-15T12:00:00+08:00"),
            ..Default::default()
        };
        history.append(std::slice::from_mut(&mut saved)).unwrap();
        timeline.promote_live_task(live_id, saved.clone());
        // Calling promote a second time (e.g. post-upload metadata refresh) must still not duplicate
        timeline.promote_live_task(live_id, saved.clone());

        assert_eq!(timeline.ephemeral_count(), 0);
        assert_eq!(timeline.total_persisted(), 4);
        assert_eq!(
            timeline.entries().iter().map(|e| e.file_name.as_str()).collect::<Vec<_>>(),
            ["fresh.png", "old_3.png", "old_2.png"]
        );

        // Scrolling down fetches remaining page without duplicating old_2 or old_3
        let loaded_more = timeline.load_next_page(&history).unwrap();
        assert_eq!(loaded_more, 1);
        assert!(!timeline.has_more());
        assert_eq!(
            timeline.entries().iter().map(|e| e.file_name.as_str()).collect::<Vec<_>>(),
            ["fresh.png", "old_3.png", "old_2.png", "old_1.png"]
        );

        drop(history);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn missing_local_file_is_flagged_while_remote_url_and_removal_work() {
        let dir = unique_temp_dir("missing-file");
        let db = dir.join("History.db");
        let img_path = dir.join("shot.png");
        std::fs::write(&img_path, b"fake-png").unwrap();

        let mut history = History::open(&db).unwrap();
        let mut item = HistoryItem {
            file_name: "shot.png".into(),
            file_path: img_path.to_string_lossy().into_owned(),
            kind: "Image".into(),
            host: "Amazon S3".into(),
            url: "https://s3.example.com/shot.png".into(),
            date_time: ts("2026-12-15T12:00:00+08:00"),
            ..Default::default()
        };
        history.append(std::slice::from_mut(&mut item)).unwrap();

        let mut timeline = UnifiedTimeline::new(10);
        timeline.load_first_page(&history).unwrap();
        assert!(!timeline.entries()[0].file_missing);
        assert!(timeline.entries()[0].can_open_local_file());
        assert!(timeline.entries()[0].has_remote_url());

        // User deletes the local file outside ShareX
        std::fs::remove_file(&img_path).unwrap();
        timeline.refresh_file_states();
        let entry = timeline.entries()[0];
        assert!(entry.file_missing);
        assert!(!entry.can_open_local_file());
        assert_eq!(entry.url, "https://s3.example.com/shot.png");
        assert_eq!(entry.host, "Amazon S3");

        // User removes the stale entry cleanly
        let id = entry.id;
        assert!(timeline.remove_entry(id, &mut history).unwrap());
        assert!(timeline.entries().is_empty());
        assert!(history.load().unwrap().is_empty());

        drop(history);
        let _ = std::fs::remove_dir_all(dir);
    }
}
