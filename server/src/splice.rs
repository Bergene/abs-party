//! Extra bytes that show up in the middle of a file while it's passed on.

use bytes::Bytes;

/// `count` times `unit`, in front of the byte at `at` of the original file
#[derive(Clone, Debug, PartialEq)]
pub struct Insert {
    pub at: u64,
    pub unit: &'static [u8],
    pub count: u64,
}

impl Insert {
    pub fn len(&self) -> u64 {
        self.unit.len() as u64 * self.count
    }
}

/// Produces a range of the file with its inserts, from the original bytes of `file`.
pub struct Splicer {
    /// The part of the original file that has to be fed to `feed`, may be empty
    pub file: std::ops::Range<u64>,
    inserts: std::vec::IntoIter<Insert>,
    /// Bytes to leave out of the first insert
    skip: u64,
    at: u64,
    left: u64,
}

impl Splicer {
    /// `inserts` are in file order; `start` and `end` count the inserted bytes as well
    pub fn new(inserts: &[Insert], start: u64, end: u64) -> Self {
        // Where a position is in the original, the insert to continue with, and how far into it
        let locate = |position: u64| {
            let mut before = 0;
            for (i, insert) in inserts.iter().enumerate() {
                let from = insert.at + before;
                if position < from + insert.len() {
                    let inside = position.saturating_sub(from);
                    return (if position < from { position - before } else { insert.at }, i, inside);
                }
                before += insert.len();
            }
            (position - before, inserts.len(), 0)
        };
        let (from, next, skip) = locate(start);
        let (to, ..) = locate(end);
        Self { file: from..to, inserts: inserts[next..].to_vec().into_iter(), skip, at: from, left: end - start }
    }

    /// Call it with an empty piece first: the range may start with an insert
    pub fn feed(&mut self, mut data: Bytes) -> Vec<Bytes> {
        let mut out = Vec::new();
        while self.left > 0 {
            let next = self.inserts.as_slice().first().map(|i| i.at);
            let mut piece = if next == Some(self.at) {
                let insert = self.inserts.next().unwrap();
                Bytes::from(insert.unit.repeat(insert.count as usize)).slice(std::mem::take(&mut self.skip) as usize..)
            } else if data.is_empty() {
                break;
            } else {
                let n = next.map_or(data.len() as u64, |at| at - self.at).min(data.len() as u64);
                self.at += n;
                data.split_to(n as usize)
            };
            piece.truncate(self.left.min(piece.len() as u64) as usize);
            self.left -= piece.len() as u64;
            out.push(piece);
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn any_range_in_pieces_of_any_size() {
        let file: Vec<u8> = (0..20).collect();
        let insert = |at, count| Insert { at, unit: b"abc", count };
        for inserts in [vec![], vec![insert(0, 1), insert(7, 2), insert(8, 1), insert(20, 1)]] {
            let mut whole = file.clone();
            for i in inserts.iter().rev() {
                whole.splice(i.at as usize..i.at as usize, i.unit.repeat(i.count as usize));
            }
            for start in 0..whole.len() {
                for end in start + 1..=whole.len() {
                    for size in [1, 3, 50] {
                        let mut splicer = Splicer::new(&inserts, start as u64, end as u64);
                        let part = &file[splicer.file.start as usize..splicer.file.end as usize];
                        let mut out = splicer.feed(Bytes::new());
                        part.chunks(size).for_each(|c| out.extend(splicer.feed(Bytes::copy_from_slice(c))));
                        assert_eq!(out.concat(), whole[start..end], "{start}..{end} in pieces of {size}");
                    }
                }
            }
        }
    }
}
