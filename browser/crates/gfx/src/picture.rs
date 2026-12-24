//! The pixels of the images: those of a photo take ten times or more what its file does, and are only needed to make
//! it at the size it is drawn. They are taken out of the file then, and stay for a while in case they are needed again.
use std::{
    collections::HashMap,
    fmt,
    sync::{
        Arc, LazyLock, Mutex, MutexGuard, PoisonError,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
    time::{Duration, Instant},
};

/// Of the images taken out of their files that are kept, in all. The last one stays even if it is larger.
const MOST_BYTES: usize = 96 << 20;

/// RGBA of 8 bits, without the alpha multiplied in, by rows and without gaps.
#[derive(Clone)]
pub struct Image {
    pub width: u32,
    pub height: u32,
    from: From,
}

type Decode = Arc<dyn Fn() -> Option<Vec<u8>> + Send + Sync>;

#[derive(Clone)]
enum From {
    Here(Arc<Vec<u8>>),
    File {
        id: u64,
        decode: Decode,
        /// It is not asked again and again to one that is broken.
        failed: Arc<AtomicBool>,
    },
}

impl Image {
    pub fn new(width: u32, height: u32, pixels: Vec<u8>) -> Self {
        Self {
            width,
            height,
            from: From::Here(Arc::new(pixels)),
        }
    }

    /// One whose pixels are asked for when they are needed, maybe several times.
    pub fn later(
        width: u32,
        height: u32,
        decode: impl Fn() -> Option<Vec<u8>> + Send + Sync + 'static,
    ) -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        Self {
            width,
            height,
            from: From::File {
                id: NEXT.fetch_add(1, Ordering::Relaxed),
                decode: Arc::new(decode),
                failed: Arc::default(),
            },
        }
    }

    /// Empty if they could not be read.
    pub fn pixels(&self) -> Arc<Vec<u8>> {
        let (id, decode, failed) = match &self.from {
            From::Here(p) => return p.clone(),
            From::File { id, decode, failed } => (*id, decode, failed),
        };
        if failed.load(Ordering::Relaxed) {
            return Arc::default();
        }
        if let Some(k) = kept().images.get_mut(&id) {
            k.1 = Instant::now();
            return k.0.clone();
        }
        // Without the lock: it may take a while, and may ask for another image.
        let Some(pixels) = decode() else {
            failed.store(true, Ordering::Relaxed);
            BROKEN.fetch_add(1, Ordering::Relaxed);
            return Arc::default();
        };
        let pixels = Arc::new(pixels);
        kept().add(id, pixels.clone());
        pixels
    }
}

/// How many files have turned out to be broken when their pixels were needed.
static BROKEN: AtomicU64 = AtomicU64::new(0);
pub fn broken_images() -> u64 {
    BROKEN.load(Ordering::Relaxed)
}

impl Image {
    /// Its file said its size, but there is nothing to be seen in it. It is not known until its pixels are needed.
    pub fn is_broken(&self) -> bool {
        matches!(&self.from, From::File { failed, .. } if failed.load(Ordering::Relaxed))
    }

    /// To draw on it. Whoever has a copy goes on seeing what there was: use it through `Arc::make_mut`.
    pub fn pixels_mut(&mut self) -> &mut Vec<u8> {
        if let From::File { .. } = self.from {
            self.from = From::Here(self.pixels());
        }
        match &mut self.from {
            From::Here(p) => Arc::make_mut(p),
            From::File { .. } => unreachable!("just taken out of its file"),
        }
    }

    /// Lets go of the pixels, if they can be asked for again.
    pub(crate) fn forget(&self) {
        if let From::File { id, .. } = &self.from {
            kept().remove(*id);
        }
    }
}

impl Drop for Image {
    fn drop(&mut self) {
        self.forget();
    }
}

/// Those that come from a file are only equal to themselves.
impl PartialEq for Image {
    fn eq(&self, o: &Self) -> bool {
        (self.width, self.height) == (o.width, o.height)
            && match (&self.from, &o.from) {
                (From::Here(a), From::Here(b)) => a == b,
                (From::File { id: a, .. }, From::File { id: b, .. }) => a == b,
                _ => false,
            }
    }
}
/// With it, two `Arc` of the same image are equal without looking at its pixels.
impl Eq for Image {}

impl fmt::Debug for Image {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Image({}×{})", self.width, self.height)
    }
}

#[derive(Default)]
struct Kept {
    images: HashMap<u64, (Arc<Vec<u8>>, Instant)>,
    bytes: usize,
}

impl Kept {
    fn add(&mut self, id: u64, pixels: Arc<Vec<u8>>) {
        self.bytes += pixels.len();
        if let Some((old, _)) = self.images.insert(id, (pixels, Instant::now())) {
            self.bytes -= old.len();
        }
        while self.bytes > MOST_BYTES && self.images.len() > 1 {
            let Some(oldest) = self.images.iter().min_by_key(|i| i.1.1).map(|i| *i.0) else {
                break;
            };
            self.remove(oldest);
        }
    }
    fn remove(&mut self, id: u64) {
        if let Some((p, _)) = self.images.remove(&id) {
            self.bytes -= p.len();
        }
    }
}

static KEPT: LazyLock<Mutex<Kept>> = LazyLock::new(Mutex::default);
fn kept() -> MutexGuard<'static, Kept> {
    KEPT.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Lets go of the pixels that nobody has asked for in that time: they can be taken out of their files again.
pub fn forget_pixels(unused_for: Duration) {
    let mut k = kept();
    let now = Instant::now();
    k.images
        .retain(|_, (_, at)| now.duration_since(*at) < unused_for);
    k.bytes = k.images.values().map(|(p, _)| p.len()).sum();
    if k.images.is_empty() {
        k.images = HashMap::new();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicUsize;

    fn counted(side: u32, good: bool) -> (Image, Arc<AtomicUsize>) {
        let times = Arc::new(AtomicUsize::new(0));
        let t = times.clone();
        let i = Image::later(side, side, move || {
            t.fetch_add(1, Ordering::Relaxed);
            good.then(|| vec![7; side as usize * side as usize * 4])
        });
        (i, times)
    }

    /// All in one test: what is kept is of the whole process.
    #[test]
    fn taken_out_when_needed() {
        let (small, times) = counted(8, true);
        assert_eq!(times.load(Ordering::Relaxed), 0);
        assert!(small.pixels().len() == 256 && small.pixels()[0] == 7);
        assert_eq!(times.load(Ordering::Relaxed), 1);
        // Two large ones do not fit with it.
        let (a, b) = (counted(4096, true).0, counted(4096, true).0);
        assert_eq!((a.pixels().len(), b.pixels().len()), (64 << 20, 64 << 20));
        assert!(kept().bytes <= MOST_BYTES);
        small.pixels();
        assert_eq!(times.load(Ordering::Relaxed), 2);
        drop((a, b));
        forget_pixels(Duration::ZERO);
        assert_eq!(small.pixels().len(), 256);
        assert_eq!(times.load(Ordering::Relaxed), 3);
        let (bad, times) = counted(8, false);
        assert!(bad.pixels().is_empty() && bad.pixels().is_empty());
        assert_eq!(times.load(Ordering::Relaxed), 1);
        assert!(small == small && small != bad);
        assert!(bad.is_broken() && !small.is_broken() && broken_images() > 0);
        // What is drawn over one is not seen by whoever had it before, and is seen to have changed.
        let before = Arc::new(Image::new(1, 1, vec![0; 4]));
        let mut now = before.clone();
        Arc::make_mut(&mut now).pixels_mut()[0] = 9;
        assert!(before.pixels()[0] == 0 && now.pixels()[0] == 9 && before != now);
    }
}
