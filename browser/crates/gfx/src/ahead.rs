//! Images that are going to be seen soon, made ready in another thread: taking a photo out of its file in the middle
//! of a scroll would stop it. If one is not ready when it is needed, whoever draws makes it, and there is never a gap.
use crate::{
    Image, Rect, Sampling,
    image::{self, Scaled},
    raster::ImageKey,
};
use std::{
    collections::VecDeque,
    sync::{
        Arc, Mutex, MutexGuard, PoisonError, Weak,
        mpsc::{Receiver, Sender, channel},
    },
};

pub struct Wish {
    pub key: ImageKey,
    pub image: Arc<Image>,
    pub source: Rect,
    pub size: (u32, u32),
    pub sampling: Sampling,
}
pub type Ready = (ImageKey, Weak<Image>, Scaled);

#[derive(Default)]
struct Queue {
    waiting: VecDeque<Wish>,
    running: bool,
}
pub struct Ahead {
    queue: Arc<Mutex<Queue>>,
    tx: Sender<Ready>,
    pub ready: Receiver<Ready>,
}
impl Default for Ahead {
    fn default() -> Self {
        let (tx, ready) = channel();
        Self {
            queue: Arc::default(),
            tx,
            ready,
        }
    }
}

fn lock(q: &Mutex<Queue>) -> MutexGuard<'_, Queue> {
    q.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Ahead {
    /// These, and no longer those asked for before: they were for another place of the page.
    pub fn ask(&self, wishes: Vec<Wish>) {
        let mut q = lock(&self.queue);
        q.waiting = wishes.into();
        if q.running || q.waiting.is_empty() {
            return;
        }
        let (queue, tx) = (self.queue.clone(), self.tx.clone());
        let work = move || {
            loop {
                let w = {
                    let mut q = lock(&queue);
                    let next = q.waiting.pop_front();
                    q.running = next.is_some();
                    next
                };
                let Some(w) = w else { return };
                let (width, height) = w.size;
                let made = image::scale(&w.image, w.source, width, height, w.sampling);
                // It is already as it will be seen: the whole one is not needed any more.
                w.image.forget();
                if let Some(s) = made
                    && tx.send((w.key, Arc::downgrade(&w.image), s)).is_err()
                {
                    return;
                }
            }
        };
        let started = std::thread::Builder::new()
            .name("imágenes".into())
            .spawn(work);
        q.running = started.is_ok();
    }
}
