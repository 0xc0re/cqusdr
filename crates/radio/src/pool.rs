//! Memory for the history that goes back to the system when it is no longer needed.
//!
//! The usual allocator keeps what is freed, for the next one who asks. Only what is
//! larger than 32 MB it always maps by itself and unmaps when it goes; for anything
//! smaller it learns from use not to (`M_MMAP_THRESHOLD` in mallopt(3)). So memory comes
//! in lumps above that size, which are handed out in pieces. A lump that nobody has a
//! piece of can go. What was never written to takes no memory.

use bytes::BytesMut;
use std::sync::{Mutex, MutexGuard, PoisonError};

const LUMP_BYTES: usize = 33 << 20;
const SAMPLE_BYTES: usize = size_of::<[i16; 2]>();

/// Room for one block of samples. It belongs back into its pool afterwards.
#[derive(Default)]
pub struct Piece {
    bytes: BytesMut,
    lump: u64,
}

impl Piece {
    pub fn len(&self) -> usize {
        self.bytes.len() / SAMPLE_BYTES
    }

    /// No more than there is room for, or it would move to memory of another kind.
    pub fn extend(&mut self, samples: impl ExactSizeIterator<Item = [i16; 2]>) {
        let old = self.bytes.len();
        self.bytes.resize(old + samples.len() * SAMPLE_BYTES, 0);
        for (to, [re, im]) in self.bytes[old..].as_chunks_mut().0.iter_mut().zip(samples) {
            let ([a, b], [c, d]) = (re.to_ne_bytes(), im.to_ne_bytes());
            *to = [a, b, c, d];
        }
    }

    /// The samples from this one on.
    pub fn from(&self, first: usize) -> impl ExactSizeIterator<Item = [i16; 2]> {
        let samples = self.bytes[first * SAMPLE_BYTES..].as_chunks().0.iter();
        samples.map(|&[a, b, c, d]| [i16::from_ne_bytes([a, b]), i16::from_ne_bytes([c, d])])
    }
}

struct Lump {
    id: u64,
    /// Pieces that came back.
    free: Vec<BytesMut>,
    /// Was never handed out.
    rest: BytesMut,
    /// Pieces that somebody has.
    out: usize,
}

#[derive(Default)]
struct Lumps {
    all: Vec<Lump>,
    last_id: u64,
}

pub struct Pool {
    lumps: Mutex<Lumps>,
    piece_bytes: usize,
}

impl Pool {
    pub fn new(piece_samples: usize) -> Self {
        Self { lumps: Mutex::default(), piece_bytes: piece_samples * SAMPLE_BYTES }
    }

    fn lock(&self) -> MutexGuard<'_, Lumps> {
        self.lumps.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// An empty one, from the fullest lump that has any, so that the others run empty.
    pub fn take(&self) -> Piece {
        let mut lumps = self.lock();
        let has_room = |l: &Lump| !l.free.is_empty() || l.rest.capacity() >= self.piece_bytes;
        let fullest = (0..lumps.all.len()).filter(|n| has_room(&lumps.all[*n])).max_by_key(|n| lumps.all[*n].out);
        let n = fullest.unwrap_or_else(|| {
            lumps.last_id += 1;
            let (id, free) = (lumps.last_id, Vec::with_capacity(LUMP_BYTES / self.piece_bytes));
            lumps.all.push(Lump { id, free, rest: BytesMut::with_capacity(LUMP_BYTES), out: 0 });
            lumps.all.len() - 1
        });
        let lump = &mut lumps.all[n];
        lump.out += 1;
        let bytes = lump.free.pop().unwrap_or_else(|| {
            let rest = lump.rest.split_off(self.piece_bytes);
            std::mem::replace(&mut lump.rest, rest)
        });
        Piece { bytes, lump: lump.id }
    }

    pub fn put(&self, mut piece: Piece) {
        piece.bytes.clear();
        if let Some(lump) = self.lock().all.iter_mut().find(|l| l.id == piece.lump) {
            lump.out -= 1;
            lump.free.push(piece.bytes);
        }
    }

    /// Return whole lumps to the system. That takes milliseconds, so the lock is not
    /// held meanwhile.
    pub fn give_back(&self) {
        let unused: Vec<Lump> = self.lock().all.extract_if(.., |l| l.out == 0).collect();
        drop(unused);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pieces_come_back_as_they_were_and_never_touch() {
        let pool = Pool::new(1 << 18);
        let many = LUMP_BYTES >> 20;
        let mut pieces: Vec<Piece> = (0..=many).map(|_| pool.take()).collect();
        for (n, piece) in pieces.iter_mut().enumerate() {
            piece.extend((0..1 << 18).map(|_| [n as i16, -7]));
        }
        assert!(pieces.iter().enumerate().all(|(n, p)| p.from(3).all(|s| s == [n as i16, -7])));
        assert_eq!(pool.lock().all.len(), 2, "one more than there is room for");
        pool.put(pieces.swap_remove(0));
        assert_eq!(pool.take().lump, 1, "the fuller one first");
    }

    #[test]
    fn only_a_lump_that_nobody_uses_goes() {
        let pool = Pool::new(1 << 18);
        let mut pieces: Vec<Piece> = (0..=LUMP_BYTES >> 20).map(|_| pool.take()).collect();
        pool.put(pieces.pop().expect("there"));
        pool.give_back();
        assert_eq!(pool.lock().all.len(), 1);
        let last = pieces.pop().expect("there");
        pieces.into_iter().for_each(|p| pool.put(p));
        pool.give_back();
        assert_eq!(pool.lock().all.len(), 1);
        pool.put(last);
        pool.give_back();
        assert!(pool.lock().all.is_empty());
        assert_eq!((pool.take().len(), pool.lock().all.len()), (0, 1));
    }
}
