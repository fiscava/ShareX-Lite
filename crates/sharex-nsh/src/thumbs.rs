//! Bounded LRU thumbnail cache and off-thread image preview decoder for SXLIP002.

use image::RgbaImage;
use nsh_core::element::ImageSrc;
use sharex_history::TimelineId;
use std::collections::{HashMap, HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

/// Maximum number of decoded thumbnails retained in the LRU cache.
const DEFAULT_MAX_ENTRIES: usize = 160;
/// Maximum total raw RGBA pixel bytes retained in the thumbnail LRU cache (48 MB).
const DEFAULT_MAX_BYTES: usize = 48 * 1024 * 1024;
/// Target thumbnail bounding box in pixels.
pub const THUMB_MAX_WIDTH: u32 = 240;
pub const THUMB_MAX_HEIGHT: u32 = 160;

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum ThumbKey {
    File(PathBuf),
    Session(TimelineId),
}

#[derive(Clone)]
pub struct CachedThumb {
    pub width: u32,
    pub height: u32,
    pub pixels: Arc<[u8]>,
}

impl CachedThumb {
    pub fn from_rgba(image: &RgbaImage) -> Self {
        let (width, height) = image.dimensions();
        let pixels: Arc<[u8]> = Arc::from(image.as_raw().as_slice());
        Self { width, height, pixels }
    }

    pub fn byte_len(&self) -> usize {
        self.pixels.len()
    }

    pub fn to_image_src(&self) -> ImageSrc {
        ImageSrc::rgba(self.width, self.height, self.pixels.clone())
    }
}

/// Bounded LRU thumbnail cache keeping large Capture histories low-memory.
pub struct ThumbCache {
    max_entries: usize,
    max_bytes: usize,
    total_bytes: usize,
    order: VecDeque<ThumbKey>,
    map: HashMap<ThumbKey, CachedThumb>,
    in_flight: HashSet<ThumbKey>,
    failed: HashSet<ThumbKey>,
}

impl Default for ThumbCache {
    fn default() -> Self {
        Self::new(DEFAULT_MAX_ENTRIES, DEFAULT_MAX_BYTES)
    }
}

impl ThumbCache {
    pub fn new(max_entries: usize, max_bytes: usize) -> Self {
        Self {
            max_entries: max_entries.max(1),
            max_bytes: max_bytes.max(4096),
            total_bytes: 0,
            order: VecDeque::new(),
            map: HashMap::new(),
            in_flight: HashSet::new(),
            failed: HashSet::new(),
        }
    }

    pub fn len(&self) -> usize {
        self.map.len()
    }

    pub fn total_bytes(&self) -> usize {
        self.total_bytes
    }

    pub fn get(&mut self, key: &ThumbKey) -> Option<CachedThumb> {
        let thumb = self.map.get(key)?.clone();
        self.touch(key);
        Some(thumb)
    }

    pub fn is_failed(&self, key: &ThumbKey) -> bool {
        self.failed.contains(key)
    }

    pub fn insert(&mut self, key: ThumbKey, thumb: CachedThumb) {
        self.in_flight.remove(&key);
        self.failed.remove(&key);
        if let Some(prev) = self.map.remove(&key) {
            self.total_bytes = self.total_bytes.saturating_sub(prev.byte_len());
            self.order.retain(|k| k != &key);
        }
        let bytes = thumb.byte_len();
        self.total_bytes += bytes;
        self.order.push_back(key.clone());
        self.map.insert(key, thumb);
        self.evict_over_budget();
    }

    pub fn mark_failed(&mut self, key: ThumbKey) {
        self.in_flight.remove(&key);
        self.failed.insert(key);
    }

    pub fn begin_decode(&mut self, key: &ThumbKey) -> bool {
        if self.map.contains_key(key) || self.failed.contains(key) || self.in_flight.contains(key) {
            return false;
        }
        self.in_flight.insert(key.clone());
        true
    }

    pub fn remove(&mut self, key: &ThumbKey) {
        self.in_flight.remove(key);
        self.failed.remove(key);
        if let Some(prev) = self.map.remove(key) {
            self.total_bytes = self.total_bytes.saturating_sub(prev.byte_len());
            self.order.retain(|k| k != key);
        }
    }

    fn touch(&mut self, key: &ThumbKey) {
        if self.order.back() != Some(key) {
            self.order.retain(|k| k != key);
            self.order.push_back(key.clone());
        }
    }

    fn evict_over_budget(&mut self) {
        while (self.map.len() > self.max_entries || self.total_bytes > self.max_bytes) && self.map.len() > 1 {
            let Some(oldest) = self.order.pop_front() else {
                break;
            };
            if let Some(removed) = self.map.remove(&oldest) {
                self.total_bytes = self.total_bytes.saturating_sub(removed.byte_len());
            }
        }
    }
}

/// Computes target thumbnail size preserving aspect ratio, never upscaling.
pub fn fit_thumb_bounds(src_w: u32, src_h: u32, max_w: u32, max_h: u32) -> (u32, u32) {
    if src_w == 0 || src_h == 0 || max_w == 0 || max_h == 0 {
        return (0, 0);
    }
    if src_w <= max_w && src_h <= max_h {
        return (src_w, src_h);
    }
    let scale = (max_w as f32 / src_w as f32).min(max_h as f32 / src_h as f32);
    (
        ((src_w as f32 * scale).round() as u32).max(1),
        ((src_h as f32 * scale).round() as u32).max(1),
    )
}

/// Decodes an image file and resizes it down using `sharex_imaging::resize_preview`.
pub fn decode_thumbnail(path: &Path, max_w: u32, max_h: u32) -> Option<CachedThumb> {
    let image = sharex_imaging::load_image(path).ok()?;
    let (sw, sh) = image.dimensions();
    let (tw, th) = fit_thumb_bounds(sw, sh, max_w, max_h);
    if tw == 0 || th == 0 {
        return None;
    }
    let resized = if (tw, th) == (sw, sh) {
        image
    } else {
        sharex_imaging::resize_preview(&image, tw, th)
    };
    Some(CachedThumb::from_rgba(&resized))
}

/// Shared thumbnail manager coordinating off-thread image decoding and in-memory session previews.
#[derive(Clone, Default)]
pub struct ThumbStore {
    cache: Arc<Mutex<ThumbCache>>,
    session_images: Arc<Mutex<HashMap<TimelineId, Arc<RgbaImage>>>>,
    pool: Arc<std::sync::OnceLock<DecodePool>>,
}

type DecodeJob = Box<dyn FnOnce() + Send + 'static>;

/// A few long-lived decode workers. One thread per thumbnail made a populated history start a few hundred
/// decoders at once, which starved the UI thread of CPU while the main window was still mapping.
struct DecodePool {
    tx: std::sync::mpsc::Sender<DecodeJob>,
}

impl DecodePool {
    fn new() -> Self {
        let (tx, rx) = std::sync::mpsc::channel::<DecodeJob>();
        let rx = Arc::new(Mutex::new(rx));
        let workers = std::thread::available_parallelism().map_or(2, |n| (n.get() / 4).clamp(1, 3));
        for i in 0..workers {
            let rx = rx.clone();
            std::thread::Builder::new()
                .name(format!("sharex-thumb-decode-{i}"))
                .spawn(move || {
                    loop {
                        // The lock is held only while waiting for the next job, never while decoding.
                        let job = match rx.lock() {
                            Ok(guard) => guard.recv(),
                            Err(_) => return,
                        };
                        match job {
                            Ok(job) => job(),
                            Err(_) => return,
                        }
                    }
                })
                .ok();
        }
        Self { tx }
    }

    fn submit(&self, job: DecodeJob) {
        let _ = self.tx.send(job);
    }
}

impl ThumbStore {
    pub fn new() -> Self {
        Self::default()
    }

    fn pool(&self) -> &DecodePool {
        self.pool.get_or_init(DecodePool::new)
    }

    pub fn store_session_image(&self, id: TimelineId, image: Arc<RgbaImage>) {
        let (sw, sh) = image.dimensions();
        let (tw, th) = fit_thumb_bounds(sw, sh, THUMB_MAX_WIDTH, THUMB_MAX_HEIGHT);
        if tw > 0 && th > 0 {
            let thumb = if (tw, th) == (sw, sh) {
                CachedThumb::from_rgba(&image)
            } else {
                CachedThumb::from_rgba(&sharex_imaging::resize_preview(&image, tw, th))
            };
            if let Ok(mut guard) = self.cache.lock() {
                guard.insert(ThumbKey::Session(id), thumb);
            }
        }
        if let Ok(mut images) = self.session_images.lock() {
            images.insert(id, image);
        }
    }

    pub fn session_image(&self, id: TimelineId) -> Option<Arc<RgbaImage>> {
        self.session_images.lock().ok()?.get(&id).cloned()
    }

    pub fn promote_session_image(&self, old_id: TimelineId, new_id: TimelineId) {
        if let Ok(mut images) = self.session_images.lock()
            && let Some(img) = images.remove(&old_id)
        {
            images.insert(new_id, img);
        }
        if let Ok(mut guard) = self.cache.lock()
            && let Some(thumb) = guard.get(&ThumbKey::Session(old_id))
        {
            guard.remove(&ThumbKey::Session(old_id));
            guard.insert(ThumbKey::Session(new_id), thumb);
        }
    }

    pub fn forget_entry(&self, id: TimelineId, file_path: &str) {
        if let Ok(mut images) = self.session_images.lock() {
            images.remove(&id);
        }
        if let Ok(mut guard) = self.cache.lock() {
            guard.remove(&ThumbKey::Session(id));
            if !file_path.is_empty() {
                guard.remove(&ThumbKey::File(PathBuf::from(file_path)));
            }
        }
    }

    /// Returns a cached thumbnail immediately if present; otherwise kicks off an off-thread decode
    /// and invokes `on_ready` on completion.
    pub fn get_or_decode_file(
        &self,
        path: &Path,
        on_ready: impl FnOnce() + Send + 'static,
    ) -> Option<CachedThumb> {
        let key = ThumbKey::File(path.to_path_buf());
        let mut guard = self.cache.lock().ok()?;
        if let Some(cached) = guard.get(&key) {
            return Some(cached);
        }
        if !guard.begin_decode(&key) {
            return None;
        }
        drop(guard);

        let store = self.clone();
        let path = path.to_path_buf();
        self.pool().submit(Box::new(move || {
            let decoded = decode_thumbnail(&path, THUMB_MAX_WIDTH, THUMB_MAX_HEIGHT);
            if let Ok(mut guard) = store.cache.lock() {
                match decoded {
                    Some(thumb) => guard.insert(ThumbKey::File(path), thumb),
                    None => guard.mark_failed(ThumbKey::File(path)),
                }
            }
            on_ready();
        }));
        None
    }

    pub fn get_session_thumb(&self, id: TimelineId) -> Option<CachedThumb> {
        let mut guard = self.cache.lock().ok()?;
        guard.get(&ThumbKey::Session(id))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn thumb_cache_evicts_oldest_when_over_entry_or_byte_budget() {
        let mut cache = ThumbCache::new(3, 4096);
        let mk = |n: u8| CachedThumb {
            width: 10,
            height: 50,
            pixels: Arc::from(vec![n; 2000]),
        };

        cache.insert(ThumbKey::File("a.png".into()), mk(1));
        cache.insert(ThumbKey::File("b.png".into()), mk(2));
        cache.insert(ThumbKey::File("c.png".into()), mk(3));
        // 3 * 2000 = 6000 > 4096 -> oldest ("a.png") evicted.
        assert_eq!(cache.len(), 2);
        assert!(cache.get(&ThumbKey::File("a.png".into())).is_none());
        assert!(cache.get(&ThumbKey::File("b.png".into())).is_some());
        assert!(cache.get(&ThumbKey::File("c.png".into())).is_some());
        assert!(cache.total_bytes() <= 4096);
    }

    #[test]
    fn fit_thumb_bounds_preserves_aspect_without_upscaling() {
        assert_eq!(fit_thumb_bounds(1920, 1080, 240, 160), (240, 135));
        assert_eq!(fit_thumb_bounds(100, 80, 240, 160), (100, 80));
        assert_eq!(fit_thumb_bounds(0, 100, 240, 160), (0, 0));
    }
}
