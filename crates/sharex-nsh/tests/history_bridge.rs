//! Proves the SXLIP002 data path the Native Shell UI will draw: the `sharex-history` backend answers the
//! paged newest-first query, and the unified timeline puts the in-memory items on top of the persisted
//! ones without a duplicate. No UI is involved, so Stage 2 can build the grid on this contract.

use sharex_history::{History, HistoryItem, HistoryQuery, MediaFilter, TimelineStatus, UnifiedTimeline};
use std::path::PathBuf;

fn temp_db(label: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("sharex-nsh-history-{label}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir.join("History.db")
}

fn item(name: &str, date: &str) -> HistoryItem {
    HistoryItem {
        file_name: name.into(),
        kind: "Image".into(),
        date_time: Some(chrono::DateTime::parse_from_rfc3339(date).unwrap()),
        ..Default::default()
    }
}

#[test]
fn the_unified_timeline_merges_session_items_over_paged_history() {
    let db = temp_db("merge");
    let mut history = History::open(&db).unwrap();

    let mut older = item("older.png", "2026-12-01T10:00:00+08:00");
    let mut newer = item("newer.png", "2026-12-05T10:00:00+08:00");
    history.append(std::slice::from_mut(&mut older)).unwrap();
    history.append(std::slice::from_mut(&mut newer)).unwrap();

    // The page the UI asks for first: newest first, and the count the list header shows.
    let page = history
        .query(&HistoryQuery { limit: 10, offset: 0, ..Default::default() })
        .unwrap();
    assert_eq!(page.total_count, 2);
    assert!(!page.has_more);
    assert_eq!(page.items[0].file_name, "newer.png");
    assert_eq!(page.items[1].file_name, "older.png");

    // The timeline the grid draws: the persisted entries under the in-memory ones.
    let mut timeline = UnifiedTimeline::new(10);
    timeline.load_first_page(&history).unwrap();
    timeline.add_clipboard_only("clipboard.png", "Image", Some("Terminal".into()));

    let entries = timeline.entries();
    assert_eq!(entries.len(), 3);
    assert_eq!(entries[0].file_name, "clipboard.png");
    assert!(matches!(entries[0].status, TimelineStatus::SessionOnly));
    assert_eq!(entries[1].file_name, "newer.png");
    assert!(entries[1].is_persisted());

    // The session item is memory only: the database still holds two rows.
    assert_eq!(history.load().unwrap().len(), 2);

    drop(history);
    let _ = std::fs::remove_dir_all(db.parent().unwrap());
}

#[test]
fn the_filters_the_toolbar_uses_answer_from_the_backend() {
    let db = temp_db("filters");
    let mut history = History::open(&db).unwrap();

    let mut png = item("shot.png", "2026-12-03T10:00:00+08:00");
    png.set_tag("invoice");
    let mut gif = item("scroll.gif", "2026-12-04T10:00:00+08:00");
    let mut mp4 = item("recording.mp4", "2026-12-05T10:00:00+08:00");
    history.append(std::slice::from_mut(&mut png)).unwrap();
    history.append(std::slice::from_mut(&mut gif)).unwrap();
    history.append(std::slice::from_mut(&mut mp4)).unwrap();

    let gifs = history
        .query(&HistoryQuery { media: MediaFilter::VideosAndGifs, ..Default::default() })
        .unwrap();
    assert_eq!(gifs.items.len(), 2);
    assert_eq!(gifs.items[0].file_name, "recording.mp4");
    assert_eq!(gifs.items[1].file_name, "scroll.gif");

    let images = history
        .query(&HistoryQuery { media: MediaFilter::Images, ..Default::default() })
        .unwrap();
    assert_eq!(images.items.len(), 1);
    assert_eq!(images.items[0].file_name, "shot.png");

    let search = history
        .query(&HistoryQuery { search: "invoice".into(), ..Default::default() })
        .unwrap();
    assert_eq!(search.items.len(), 1);
    assert_eq!(search.items[0].file_name, "shot.png");

    drop(history);
    let _ = std::fs::remove_dir_all(db.parent().unwrap());
}
