//! Read-only bytes for the compact data files: either owned (built in memory from
//! text, used by tests and tools) or memory-mapped from disk, so the system can drop
//! the pages under memory pressure (the iOS keyboard has a small memory limit).

use std::ops::Deref;

pub enum Blob {
    Owned(Vec<u8>),
    Mapped(memmap2::Mmap),
}

impl Blob {
    pub fn map(path: &std::path::Path) -> std::io::Result<Blob> {
        let file = std::fs::File::open(path)?;
        // SAFETY: the data files are written once by the build tool and only read here.
        Ok(Blob::Mapped(unsafe { memmap2::Mmap::map(&file)? }))
    }
}

impl Deref for Blob {
    type Target = [u8];
    fn deref(&self) -> &[u8] {
        match self {
            Blob::Owned(v) => v,
            Blob::Mapped(m) => m,
        }
    }
}

pub(crate) fn u16_at(b: &[u8], at: usize) -> u16 {
    u16::from_le_bytes([b[at], b[at + 1]])
}

pub(crate) fn u32_at(b: &[u8], at: usize) -> u32 {
    u32::from_le_bytes(b[at..at + 4].try_into().unwrap())
}

pub(crate) fn u64_at(b: &[u8], at: usize) -> u64 {
    u64::from_le_bytes(b[at..at + 8].try_into().unwrap())
}

/// A sorted table of strings: `n` index records (offset u32, length u32) followed by
/// the string bytes. Finds a string's position by binary search.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct StrTable {
    pub index: usize,
    pub pool: usize,
    pub n: usize,
}

impl StrTable {
    pub fn get<'a>(&self, b: &'a [u8], i: usize) -> &'a [u8] {
        let off = u32_at(b, self.index + i * 8) as usize;
        let len = u32_at(b, self.index + i * 8 + 4) as usize;
        &b[self.pool + off..self.pool + off + len]
    }

    pub fn find(&self, b: &[u8], s: &str) -> Option<u32> {
        let (mut lo, mut hi) = (0, self.n);
        while lo < hi {
            let mid = (lo + hi) / 2;
            match self.get(b, mid).cmp(s.as_bytes()) {
                std::cmp::Ordering::Less => lo = mid + 1,
                std::cmp::Ordering::Greater => hi = mid,
                std::cmp::Ordering::Equal => return Some(mid as u32),
            }
        }
        None
    }

    /// Write a table for `sorted` (must be sorted and unique); returns its byte size.
    pub fn write(out: &mut Vec<u8>, sorted: &[&str]) {
        let mut off = 0u32;
        for s in sorted {
            out.extend(off.to_le_bytes());
            out.extend((s.len() as u32).to_le_bytes());
            off += s.len() as u32;
        }
        for s in sorted {
            out.extend(s.as_bytes());
        }
    }

    /// Read a table of `n` strings starting at `at`; returns it and the end offset.
    pub fn read(b: &[u8], at: usize, n: usize) -> Result<(StrTable, usize), String> {
        let pool = at + n * 8;
        if pool > b.len() {
            return Err("資料檔太短".into());
        }
        let len: usize = if n == 0 {
            0
        } else {
            let last = u32_at(b, at + (n - 1) * 8) as usize + u32_at(b, at + (n - 1) * 8 + 4) as usize;
            last
        };
        if pool + len > b.len() {
            return Err("資料檔太短".into());
        }
        Ok((StrTable { index: at, pool, n }, pool + len))
    }
}
