//! The lock-free ring audio threads hand samples through.

use std::sync::atomic::{AtomicU32, AtomicUsize, Ordering};

/// Stereo samples from one thread to one other, without a lock: one pushes
/// blocks, the other pulls what it needs. A take's rendered blocks reach the
/// audio callback through one, and a live input reaches it through another.
pub struct Ring {
    l: Box<[AtomicU32]>,
    r: Box<[AtomicU32]>,
    /// Frames ever pushed, and ever pulled. Only the pusher stores the first
    /// and only the puller the second.
    written: AtomicUsize,
    read: AtomicUsize,
}

impl Ring {
    pub fn new(frames: usize) -> Self {
        let n = frames.next_power_of_two();
        let slots = || (0..n).map(|_| AtomicU32::new(0)).collect::<Vec<_>>().into_boxed_slice();
        Self { l: slots(), r: slots(), written: AtomicUsize::new(0), read: AtomicUsize::new(0) }
    }

    /// Frames pushed and not yet pulled.
    pub fn waiting(&self) -> usize {
        self.written.load(Ordering::Acquire).wrapping_sub(self.read.load(Ordering::Acquire))
    }

    /// Frames there is room to push.
    pub fn room(&self) -> usize {
        self.l.len() - self.waiting()
    }

    /// Push a block. The caller has checked [`room`](Self::room); what does
    /// not fit is dropped rather than written over what waits.
    pub fn push(&self, l: &[f32], r: &[f32]) {
        let w = self.written.load(Ordering::Relaxed);
        let n = l.len().min(r.len()).min(self.room());
        let mask = self.l.len() - 1;
        for i in 0..n {
            let at = w.wrapping_add(i) & mask;
            self.l[at].store(l[i].to_bits(), Ordering::Relaxed);
            self.r[at].store(r[i].to_bits(), Ordering::Relaxed);
        }
        self.written.store(w.wrapping_add(n), Ordering::Release);
    }

    /// Pull up to `l.len()` frames. Returns how many there were; the rest of
    /// the buffers is left alone.
    pub fn pull(&self, l: &mut [f32], r: &mut [f32]) -> usize {
        let at = self.read.load(Ordering::Relaxed);
        let n = l.len().min(r.len()).min(self.written.load(Ordering::Acquire).wrapping_sub(at));
        let mask = self.l.len() - 1;
        for i in 0..n {
            let k = at.wrapping_add(i) & mask;
            l[i] = f32::from_bits(self.l[k].load(Ordering::Relaxed));
            r[i] = f32::from_bits(self.r[k].load(Ordering::Relaxed));
        }
        self.read.store(at.wrapping_add(n), Ordering::Release);
        n
    }
}
