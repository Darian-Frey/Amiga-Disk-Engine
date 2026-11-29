//! Mounting a volume and walking it.
//!
//! Consumes an [`ade_block::BlockSource`]; knows nothing of how the blocks were
//! obtained.
//!
//! # Cycles are legal, not merely hostile (AV-001)
//!
//! AmigaDOS permits hard links to directories, "which opens the way to endless
//! recursion" (ADF FAQ §4.6). A traversal cycle is therefore reachable on a
//! structurally valid, uncorrupted disk — so cycle detection is a correctness
//! requirement, not a defence bolted on for malformed input.
//!
//! It has to be a **visited set of block numbers**, not a depth limit: a depth
//! limit cannot tell a legitimately deep tree from a two-block loop, and would
//! either truncate real disks or spin on fake ones. Every chain walked here —
//! hash chains, file extension chains, and the OFS data chain — carries one.
//!
//! # Every pointer is checked before it is followed (AV-004)
//!
//! Block numbers come from the image, which is untrusted. They are validated
//! against the geometry before use, which the type system enforces:
//! [`ade_block::BlockSource::read_block`] takes a `ValidBlock` that only
//! [`ade_block::Geometry::validate`] can mint.

use std::collections::HashSet;

use ade_block::{BlockError, BlockIndex, BlockSource, Geometry, read_at};

use crate::{
    bootblock::Bootblock,
    dircache,
    dostype::{Dostype, FileSystem},
    entry::{Entry, EntryKind, T_DATA, T_LIST},
    rootblock::Rootblock,
};

/// Bytes of metadata at the head of an OFS data block (C-005).
pub const OFS_HEADER: usize = 24;

/// Why a volume operation failed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FsError {
    /// A block could not be read.
    Block(BlockError),
    /// A block was not the structure it should have been.
    Malformed {
        /// Where.
        block: u32,
        /// What was wrong.
        detail: String,
    },
    /// A chain looped back on itself (AV-001).
    Cycle {
        /// The block reached for the second time.
        block: u32,
        /// Which chain was being walked.
        chain: &'static str,
    },
    /// A path component did not exist.
    NotFound {
        /// The component that was missing.
        name: String,
    },
    /// A path component existed but was not a directory.
    NotADirectory {
        /// The component.
        name: String,
    },
    /// A link could not be followed.
    BrokenLink {
        /// The link block.
        block: u32,
        /// What was wrong with it.
        detail: String,
    },
    /// The volume has no rootblock where one should be.
    NoRootblock {
        /// Where it was looked for.
        block: u32,
    },
}

impl core::fmt::Display for FsError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::Block(e) => write!(f, "{e}"),
            Self::Malformed { block, detail } => write!(f, "block {block}: {detail}"),
            Self::Cycle { block, chain } => {
                write!(f, "{chain} chain loops at block {block}")
            }
            Self::NotFound { name } => write!(f, "no such entry: {name}"),
            Self::NotADirectory { name } => write!(f, "not a directory: {name}"),
            Self::BrokenLink { block, detail } => {
                write!(f, "broken link at block {block}: {detail}")
            }
            Self::NoRootblock { block } => write!(f, "no rootblock at block {block}"),
        }
    }
}

impl core::error::Error for FsError {}

impl From<BlockError> for FsError {
    fn from(e: BlockError) -> Self {
        Self::Block(e)
    }
}

/// A mounted volume.
pub struct Volume<'a> {
    source: &'a dyn BlockSource,
    geometry: Geometry,
    dostype: Option<Dostype>,
    root: u32,
    rootblock: Rootblock,
}

impl<'a> Volume<'a> {
    /// Mount a volume from a block source.
    ///
    /// The dostype comes from the bootblock, but its absence is not fatal: 7%
    /// of real images have a foreign bootblock and some of those mount. When
    /// there is no dostype, the filesystem is inferred from the rootblock and
    /// international hashing is assumed, which is the safer default — INTL
    /// folding differs from plain only for accented characters.
    ///
    /// # Errors
    /// [`FsError::NoRootblock`] if the computed rootblock location does not
    /// hold one, or a read error.
    pub fn mount(source: &'a dyn BlockSource) -> Result<Self, FsError> {
        let geometry = *source.geometry();
        let root = geometry.root_block();

        // The bootblock spans two blocks, so it is read as two.
        let bsize = geometry.block_size() as usize;
        let mut boot = vec![0u8; bsize.saturating_mul(2)];
        for i in 0..2usize {
            let start = i.saturating_mul(bsize);
            let Some(slice) = boot.get_mut(start..start.saturating_add(bsize)) else {
                break;
            };
            read_at(source, BlockIndex(i as u64), slice)?;
        }
        let dostype = Bootblock::parse(&boot).ok().and_then(|b| b.dostype.ok());

        // Block numbers are u32 throughout the on-disk format; a geometry
        // whose rootblock exceeds that is not an Amiga volume.
        let root_u32 =
            u32::try_from(root.0).map_err(|_| FsError::NoRootblock { block: u32::MAX })?;

        let mut block = vec![0u8; bsize];
        read_at(source, root, &mut block)?;
        let rootblock = Rootblock::parse(&block).map_err(|e| FsError::Malformed {
            block: root_u32,
            detail: e.to_string(),
        })?;
        if !rootblock.looks_like_a_rootblock() {
            return Err(FsError::NoRootblock { block: root_u32 });
        }

        Ok(Self {
            source,
            geometry,
            dostype,
            root: root_u32,
            rootblock,
        })
    }

    /// The rootblock, already parsed.
    #[must_use]
    pub fn rootblock(&self) -> &Rootblock {
        &self.rootblock
    }

    /// The dostype, if the bootblock carried a readable one.
    #[must_use]
    pub fn dostype(&self) -> Option<Dostype> {
        self.dostype
    }

    /// The rootblock's block number.
    #[must_use]
    pub const fn root(&self) -> u32 {
        self.root
    }

    /// The directory cache for a directory, on a volume that keeps one.
    ///
    /// Returns an empty chain when the volume is not `DOS\4`/`DOS\5`, or when
    /// the directory has no cache — an empty directory needs none, so an empty
    /// chain is not a fault.
    ///
    /// The cache duplicates what the hash chains already hold. It is read for
    /// two reasons: its blocks are marked used and would otherwise be reported
    /// as orphaned, and comparing it against the entries is a check on the
    /// disk that nothing else performs (`dircache::compare`).
    ///
    /// # Errors
    /// Whatever reading the directory block reports.
    pub fn dircache(&self, dir: u32) -> Result<dircache::Chain, FsError> {
        let start = if dir == self.root {
            self.rootblock.dircache
        } else {
            self.entry_at(dir)?.extension
        };
        Ok(dircache::read_chain(self.source, &self.geometry, start))
    }

    /// Whether this volume keeps directory caches.
    ///
    /// From the dostype's dircache bit. A volume whose bootblock carried no
    /// readable dostype is assumed not to, since reading a cache that is not
    /// there would walk whatever the `extension` field happens to hold.
    #[must_use]
    pub fn has_dircache(&self) -> bool {
        self.dostype.is_some_and(Dostype::has_dircache)
    }

    /// The geometry this volume was mounted with.
    #[must_use]
    pub const fn geometry(&self) -> &Geometry {
        &self.geometry
    }

    /// Which filesystem this volume uses.
    ///
    /// Falls back to FFS when there is no dostype: an FFS reader treats the
    /// whole data block as payload, so mistaking OFS for FFS yields visible
    /// garbage, while the reverse silently discards 24 bytes per block. The
    /// louder failure is the right default.
    #[must_use]
    pub fn filesystem(&self) -> FileSystem {
        self.dostype.map_or(FileSystem::Ffs, Dostype::filesystem)
    }

    /// Whether directory hashing folds international characters (C-006).
    #[must_use]
    pub fn is_international(&self) -> bool {
        self.dostype.is_none_or(Dostype::is_international)
    }

    /// Hash-table entries per directory block.
    #[must_use]
    pub fn hash_table_size(&self) -> u32 {
        // The rootblock states it; fall back to the value the block size
        // implies if it claims something impossible.
        let implied = self
            .geometry
            .block_size()
            .saturating_div(4)
            .saturating_sub(56);
        let stated = self.rootblock.hash_table_size;
        if stated > 0 && stated <= implied {
            stated
        } else {
            implied
        }
    }

    fn read_block(&self, block: u32) -> Result<Vec<u8>, FsError> {
        let mut buf = vec![0u8; self.geometry.block_size() as usize];
        read_at(self.source, BlockIndex(u64::from(block)), &mut buf)?;
        Ok(buf)
    }

    /// The path a soft link names, as stored: Latin-1, up to its first NUL,
    /// read from where its header keeps it — offset 24, where a directory
    /// keeps its hash table (ADF FAQ §5.4). `None` for any other entry, or a
    /// name that is not terminated inside the block's room for it.
    ///
    /// # Errors
    /// A read error on the link's block.
    pub fn soft_link_target(&self, entry: &Entry) -> Result<Option<Vec<u8>>, FsError> {
        if entry.kind != EntryKind::SoftLink {
            return Ok(None);
        }
        let raw = self.read_block(entry.block)?;
        // The name has the room the hash table would: up to the block's last
        // 200 bytes, where every header keeps the same fields.
        let room = raw.get(24..raw.len().saturating_sub(200)).unwrap_or(&[]);
        Ok(room
            .iter()
            .position(|&b| b == 0)
            .and_then(|end| room.get(..end))
            .map(<[u8]>::to_vec))
    }

    /// Read the entry that occupies a given block.
    ///
    /// Useful for walking *up* a tree: a directory does not appear in its own
    /// listing, so recovering its name and parent means reading its block
    /// directly.
    ///
    /// # Errors
    /// A read error, or a block that is not shaped like a directory entry.
    pub fn entry_at(&self, block: u32) -> Result<Entry, FsError> {
        let raw = self.read_block(block)?;
        let entry = Entry::parse(&raw, block).map_err(|e| FsError::Malformed {
            block,
            detail: e.to_string(),
        })?;
        if entry.looks_like_an_entry() {
            Ok(entry)
        } else {
            Err(FsError::Malformed {
                block,
                detail: format!(
                    "not a directory entry: type {:#x}, secondary {:#x}",
                    entry.block_type, entry.secondary_type
                ),
            })
        }
    }

    /// The path of an entry relative to the volume root.
    ///
    /// Walks up the `parent` chain with a visited set: a corrupt or looping
    /// parent pointer must terminate the walk, not the process (AV-001).
    /// Returns the raw name components, since Amiga names are Latin-1 and
    /// re-encoding them would break comparison against anything else that
    /// wrote them to a filesystem verbatim.
    #[must_use]
    pub fn path_components(&self, entry: &Entry) -> Vec<Vec<u8>> {
        let mut parts = vec![entry.name.clone()];
        let mut seen: HashSet<u32> = HashSet::from([entry.block]);
        let mut cur = entry.parent;
        while cur != 0 && cur != self.root && seen.insert(cur) {
            let Ok(dir) = self.entry_at(cur) else { break };
            parts.push(dir.name.clone());
            cur = dir.parent;
        }
        parts.reverse();
        parts
    }

    /// Every entry in a directory, in hash-table order.
    ///
    /// Walks each hash slot and its same-hash chain, carrying a visited set so
    /// a cycle terminates the walk rather than the process (AV-001). A cycle is
    /// reported through [`Listing::cycles`] rather than as an error, because
    /// the entries found before it are still good data.
    ///
    /// # Errors
    /// A read error, or a block that is not a directory.
    pub fn list(&self, dir: u32) -> Result<Listing, FsError> {
        let block = self.read_block(dir)?;
        let header = Entry::parse(&block, dir).map_err(|e| FsError::Malformed {
            block: dir,
            detail: e.to_string(),
        })?;
        if dir != self.root && !header.kind.is_directory() {
            return Err(FsError::NotADirectory {
                name: header.name_lossy(),
            });
        }
        // A directory link holds no hash table: what it lists is the
        // directory it names (BUG-026). One hop only — a link never names a
        // link, and one that does is not followed into a loop.
        if header.kind == EntryKind::HardLinkDir {
            let target = header.real_entry;
            let named = self
                .read_block(target)
                .ok()
                .and_then(|b| Entry::parse(&b, target).ok())
                .filter(|e| e.kind == EntryKind::Directory);
            return match named {
                Some(_) => self.list(target),
                None => Err(FsError::NotADirectory {
                    name: header.name_lossy(),
                }),
            };
        }

        let mut listing = Listing::default();
        let ht = self.hash_table_size() as usize;
        let mut seen: HashSet<u32> = HashSet::new();

        for slot in 0..ht {
            let offset = 24usize.saturating_add(slot.saturating_mul(4));
            let Ok(first) = ade_endian::u32_at(&block, offset) else {
                continue;
            };
            let mut next = first;
            // Per chain, to tell a loop from a merge: a block met twice in one
            // chain is a loop; a block an earlier chain listed is a merge.
            let mut this_chain: HashSet<u32> = HashSet::new();
            while next != 0 {
                // AV-004: validate before dereferencing — and before the
                // loop and merge checks, so two pointers outside the volume
                // are two faults rather than a "merge" at a block that is not
                // there.
                if self.geometry.validate(BlockIndex(u64::from(next))).is_err() {
                    listing.faults.push(FsError::Malformed {
                        block: dir,
                        detail: format!("hash slot {slot} points outside the volume: {next}"),
                    });
                    break;
                }
                if !this_chain.insert(next) {
                    listing.cycles.push(FsError::Cycle {
                        block: next,
                        chain: "hash",
                    });
                    break;
                }
                if !seen.insert(next) {
                    listing.merges.push(next);
                    break;
                }
                let raw = match self.read_block(next) {
                    Ok(r) => r,
                    Err(e) => {
                        listing.faults.push(e);
                        break;
                    }
                };
                match Entry::parse(&raw, next) {
                    Ok(entry) => {
                        let chain = entry.hash_chain;
                        if entry.looks_like_an_entry() {
                            listing.entries.push(entry);
                        } else {
                            listing.faults.push(FsError::Malformed {
                                block: next,
                                detail: format!(
                                    "not a directory entry: type {:#x}, secondary {:#x}",
                                    entry.block_type, entry.secondary_type
                                ),
                            });
                        }
                        next = chain;
                    }
                    Err(e) => {
                        listing.faults.push(FsError::Malformed {
                            block: next,
                            detail: e.to_string(),
                        });
                        break;
                    }
                }
            }
        }
        Ok(listing)
    }

    /// Entries in a directory that sit in a hash slot their name does not
    /// hash to (IMP-012).
    ///
    /// Invisible to anything that *walks* a directory — every listing visits
    /// every slot — and unreachable to anything that *looks a name up*, which
    /// is what AmigaDOS does: such a file is listed and cannot be opened by
    /// name. The likely causes are a writer that got C-006 wrong, hashing an
    /// international volume with the plain function or the reverse, and
    /// damage to a name after it was filed.
    ///
    /// When the bootblock carried no dostype the hashing mode is unknown, so
    /// an entry is reported only if neither function puts it where it is: a
    /// guess about the mode must not manufacture a finding.
    ///
    /// # Errors
    /// As [`Self::list`].
    pub fn misplaced(&self, dir: u32) -> Result<Vec<Misplaced>, FsError> {
        let block = self.read_block(dir)?;
        let ht = self.hash_table_size();

        // Which slots' chains reach each entry. Chains can merge — one
        // chain's `hash_chain` pointing into another's — so an entry found in
        // a wrong slot may still be reachable from its right one, and then a
        // lookup by name finds it. Each chain is walked on its own, with its
        // own visited set (AV-001) and validation before every read (AV-004);
        // a fault ends that chain, and `list` is where faults are reported.
        // In first-seen order, with an index by block, so a directory of tens
        // of thousands of entries costs linear time rather than quadratic.
        let mut reached: Vec<(u32, Vec<u32>, Entry)> = Vec::new();
        let mut index: std::collections::HashMap<u32, usize> = std::collections::HashMap::new();
        for slot in 0..ht {
            let offset = 24usize.saturating_add((slot as usize).saturating_mul(4));
            let mut next = ade_endian::u32_at(&block, offset).unwrap_or(0);
            let mut seen: HashSet<u32> = HashSet::new();
            while next != 0 && seen.insert(next) {
                if self.geometry.validate(BlockIndex(u64::from(next))).is_err() {
                    break;
                }
                let Ok(raw) = self.read_block(next) else {
                    break;
                };
                let Ok(entry) = Entry::parse(&raw, next) else {
                    break;
                };
                if !entry.looks_like_an_entry() {
                    break;
                }
                let chain = entry.hash_chain;
                if let Some((_, slots, _)) = index.get(&next).and_then(|&i| reached.get_mut(i)) {
                    slots.push(slot);
                } else {
                    index.insert(next, reached.len());
                    reached.push((next, vec![slot], entry));
                }
                next = chain;
            }
        }

        let mut out = Vec::new();
        for (block, slots, entry) in reached {
            // A rootblock in a hash chain is a different structure — on eight
            // corpus disks the root's own table points back at the root — and
            // not a name filed in the wrong place.
            if entry.kind == EntryKind::Root {
                continue;
            }
            let international = crate::hash::hash_name(&entry.name, ht, true);
            let plain = crate::hash::hash_name(&entry.name, ht, false);
            let fits = match self.dostype {
                Some(d) if d.is_international() => slots.contains(&international),
                Some(_) => slots.contains(&plain),
                None => slots.contains(&international) || slots.contains(&plain),
            };
            if fits {
                continue;
            }
            let (expected, other) = if self.is_international() {
                (international, plain)
            } else {
                (plain, international)
            };
            out.push(Misplaced {
                block,
                name: entry.name,
                slot: slots.first().copied().unwrap_or(0),
                expected,
                // Whether the *other* hash function would have put it where it
                // is: the signature of a C-006 mistake.
                other_mode: slots.contains(&other),
            });
        }
        Ok(out)
    }

    /// Slots of a directory's hash table whose chain reaches the rootblock
    /// (IMP-015).
    ///
    /// Seven corpus disks list the root in its own table, under the volume's
    /// name, so a listing shows the volume as an entry of itself. Nothing
    /// descends into it — the walk has the root marked visited (AV-001) — but
    /// it is a structure on the disk and is reported, not hidden.
    ///
    /// # Errors
    /// A read error on the directory block.
    pub fn slots_reaching_root(&self, dir: u32) -> Result<Vec<u32>, FsError> {
        let block = self.read_block(dir)?;
        let mut out = Vec::new();
        for slot in 0..self.hash_table_size() {
            let offset = 24usize.saturating_add((slot as usize).saturating_mul(4));
            let mut next = ade_endian::u32_at(&block, offset).unwrap_or(0);
            let mut seen: HashSet<u32> = HashSet::new();
            while next != 0 && seen.insert(next) {
                if next == self.root {
                    out.push(slot);
                    break;
                }
                if self.geometry.validate(BlockIndex(u64::from(next))).is_err() {
                    break;
                }
                let Ok(raw) = self.read_block(next) else {
                    break;
                };
                let Ok(entry) = Entry::parse(&raw, next) else {
                    break;
                };
                next = entry.hash_chain;
            }
        }
        Ok(out)
    }

    /// Entries in a directory that share a name under the volume's case
    /// folding (IMP-016).
    ///
    /// AmigaDOS cannot create two — a name is how it finds a file — but disks
    /// carry them, from hand edits and damage. Only one of a group can be
    /// opened by name, and nothing in a listing says which: [`Duplicate::reached`]
    /// does, by finding the name the way AmigaDOS does — hash it, and take
    /// the first match down that one slot's chain.
    ///
    /// # Errors
    /// As [`Self::list`].
    pub fn duplicates(&self, dir: u32) -> Result<Vec<Duplicate>, FsError> {
        let listing = self.list(dir)?;
        let fold = |c: u8| {
            if self.is_international() {
                crate::hash::intl_toupper(c)
            } else {
                crate::hash::toupper(c)
            }
        };
        // In first-seen order, indexed by folded name, so a large directory
        // costs linear time. `list` already lists each block once, so an
        // entry two merged chains reach is one entry, not a duplicate.
        let mut groups: Vec<(Vec<u8>, Vec<u32>)> = Vec::new();
        let mut index: std::collections::HashMap<Vec<u8>, usize> = std::collections::HashMap::new();
        for entry in listing.entries {
            // A root in its own hash table is IMP-015's structure, not a name.
            if entry.kind == EntryKind::Root {
                continue;
            }
            let key: Vec<u8> = entry.name.iter().map(|&c| fold(c)).collect();
            if let Some((_, blocks)) = index.get(&key).and_then(|&i| groups.get_mut(i)) {
                blocks.push(entry.block);
            } else {
                index.insert(key, groups.len());
                groups.push((entry.name, vec![entry.block]));
            }
        }
        let duplicated: Vec<(Vec<u8>, Vec<u32>)> =
            groups.into_iter().filter(|(_, b)| b.len() > 1).collect();
        if duplicated.is_empty() {
            return Ok(Vec::new());
        }
        let block = self.read_block(dir)?;
        Ok(duplicated
            .into_iter()
            .map(|(name, blocks)| Duplicate {
                reached: self.reached_by_name(&block, &name).map(|e| e.block),
                name,
                blocks,
            })
            .collect())
    }

    /// The entry AmigaDOS opens for `name` in the directory whose block is
    /// `dir_block`: hash the name, walk that slot's chain, first match.
    ///
    /// When the bootblock gave no dostype the hashing mode is unknown, and
    /// both functions are tried, international first — as `misplaced` does,
    /// so a guess about the mode cannot make a file unreachable.
    fn reached_by_name(&self, dir_block: &[u8], name: &[u8]) -> Option<Entry> {
        let modes: &[bool] = if self.dostype.is_some() {
            if self.is_international() {
                &[true]
            } else {
                &[false]
            }
        } else {
            &[true, false]
        };
        modes
            .iter()
            .find_map(|&international| self.chain_match(dir_block, name, international))
    }

    fn chain_match(&self, dir_block: &[u8], name: &[u8], international: bool) -> Option<Entry> {
        let ht = self.hash_table_size();
        let slot = crate::hash::hash_name(name, ht, international);
        let offset = 24usize.saturating_add((slot as usize).saturating_mul(4));
        let mut next = ade_endian::u32_at(dir_block, offset).unwrap_or(0);
        let mut seen: HashSet<u32> = HashSet::new();
        while next != 0 && seen.insert(next) {
            self.geometry.validate(BlockIndex(u64::from(next))).ok()?;
            let raw = self.read_block(next).ok()?;
            let entry = Entry::parse(&raw, next).ok()?;
            if !entry.looks_like_an_entry() {
                return None;
            }
            if self.names_match(&entry.name, name) {
                return Some(entry);
            }
            next = entry.hash_chain;
        }
        None
    }

    /// Resolve a slash-separated path from the volume root.
    ///
    /// Each name is found **the way AmigaDOS finds it** — hash it, walk that
    /// one slot's chain, first match — so a directory holding two entries of
    /// one name gives the one an Amiga opens (BUG-013: walking the listing and
    /// taking the first match returned Typhoon's stale `tubes`). Only when no
    /// lookup reaches the name — every copy filed under a wrong slot — is the
    /// directory walked instead, so a file `ls` lists can still be read;
    /// [`Self::lookup_traced`] says when that happened.
    ///
    /// Comparison is case-insensitive under the volume's own folding.
    ///
    /// The path is UTF-8 and the names on the disk are Latin-1, so each
    /// component is converted before it is compared. Comparing the UTF-8
    /// bytes directly never matched an accented name — `ü` is `C3 BC` in one
    /// and `FC` in the other — so `extract` could not reach a file that `ls`
    /// listed (BUG-011). A component holding a character with no Latin-1 byte
    /// cannot name anything on an Amiga disk, and is simply not found.
    ///
    /// # Errors
    /// [`FsError::NotFound`] or [`FsError::NotADirectory`] for a bad path.
    pub fn lookup(&self, path: &str) -> Result<Entry, FsError> {
        self.lookup_traced(path).map(|found| found.entry)
    }

    /// [`Self::lookup`], saying which components AmigaDOS could not have
    /// found by name and were found only by walking their directory.
    ///
    /// # Errors
    /// As [`Self::lookup`].
    pub fn lookup_traced(&self, path: &str) -> Result<Found, FsError> {
        let mut current = self.root;
        let mut last: Option<Entry> = None;
        let mut walked = Vec::new();
        for component in path.split('/').filter(|c| !c.is_empty() && *c != ".") {
            let not_found = || FsError::NotFound {
                name: component.to_owned(),
            };
            let wanted: Vec<u8> = component
                .chars()
                .map(|c| u8::try_from(u32::from(c)))
                .collect::<Result<_, _>>()
                .map_err(|_| not_found())?;
            // `list` first: it is what says a file in the middle of a path is
            // not a directory, and its listing is the fallback.
            let listing = self.list(current)?;
            let block = self.read_block(current)?;
            let found = if let Some(entry) = self.reached_by_name(&block, &wanted) {
                entry
            } else {
                let entry = listing
                    .entries
                    .into_iter()
                    .find(|e| self.names_match(&e.name, &wanted))
                    .ok_or_else(not_found)?;
                walked.push(component.to_owned());
                entry
            };
            current = match found.kind {
                // A directory link holds no hash table: the path goes on from
                // the directory it names, as AmigaDOS's does (BUG-026). One
                // hop, since a link never names a link.
                EntryKind::HardLinkDir => found.real_entry,
                // A non-directory can only be the final component; if it is
                // not, the next iteration's `list` will report it.
                _ => found.block,
            };
            last = Some(found);
        }
        let entry = last.map_or_else(
            || {
                self.read_block(self.root).and_then(|b| {
                    Entry::parse(&b, self.root).map_err(|e| FsError::Malformed {
                        block: self.root,
                        detail: e.to_string(),
                    })
                })
            },
            Ok,
        )?;
        Ok(Found { entry, walked })
    }

    /// Whether two names are equal under this volume's case folding.
    #[must_use]
    pub fn names_match(&self, a: &[u8], b: &[u8]) -> bool {
        if a.len() != b.len() {
            return false;
        }
        let fold = |c: u8| {
            if self.is_international() {
                crate::hash::intl_toupper(c)
            } else {
                crate::hash::toupper(c)
            }
        };
        a.iter().zip(b).all(|(&x, &y)| fold(x) == fold(y))
    }

    /// Read a file's contents.
    ///
    /// Uses the `data_blocks[]` tables in the header and any extension blocks —
    /// the only route FFS offers. The table runs **backwards**: the first data
    /// block sits at the highest index (ADF FAQ §4.4), and iterating forwards
    /// would return the file reversed.
    ///
    /// Returns [`FileContents`] rather than a bare `Vec` so a short read cannot
    /// pass unnoticed. Real disks do disagree with themselves: in a 400-image
    /// sample, 8 files of 11,087 yielded fewer bytes than their header
    /// declared, because the OFS data blocks' own `data_size` fields summed to
    /// less. ADE returns what it found and says so, rather than padding to the
    /// declared length — inventing bytes would be worse than reporting a gap
    /// (D-006, F-010).
    ///
    /// # Errors
    /// A read error, a cycle in the extension chain, or an out-of-range
    /// pointer.
    pub fn read_file(&self, entry: &Entry) -> Result<FileContents, FsError> {
        if !entry.kind.is_file() {
            return Err(FsError::NotADirectory {
                name: entry.name_lossy(),
            });
        }
        // A hard link holds no data of its own; reading its empty table would
        // silently return nothing (BUG-005).
        if entry.kind.is_link() {
            let target = self.resolve(entry)?;
            return self.read_file(&target);
        }
        let ofs = self.filesystem() == FileSystem::Ofs;
        let payload = if ofs {
            (self.geometry.block_size() as usize).saturating_sub(OFS_HEADER)
        } else {
            self.geometry.block_size() as usize
        };

        let volume_bytes = usize::try_from(self.geometry.total_bytes()).unwrap_or(usize::MAX);
        // `byte_size` is a u32 read straight off the disk, so a crafted header
        // can claim 4 GB on an 880 KB floppy. Reserving it verbatim allocated
        // exactly that (BUG-003) — attacker-controlled allocation before a
        // single byte is read, which is AV-005 in one line. The reservation is
        // a hint; the volume's own size is the bound.
        let mut out: Vec<u8> = Vec::with_capacity((entry.byte_size as usize).min(volume_bytes));
        let mut faults: Vec<DataFault> = Vec::new();
        let mut exceeded_volume = false;
        // OFS sequence numbers count from 1, across the whole file rather than
        // per header block, so this carries over into the extension chain.
        let mut index_in_file: usize = 1;
        let mut header_block = entry.block;
        let mut header_raw = self.read_block(header_block)?;
        let mut seen_headers: HashSet<u32> = HashSet::from([header_block]);
        let ht = self.hash_table_size() as usize;

        loop {
            let high_seq = ade_endian::u32_at(&header_raw, 8).unwrap_or(0) as usize;
            // A corrupt high_seq must not make us read the whole block as
            // pointers: clamp to the table the block actually has.
            for i in 0..high_seq.min(ht) {
                let index = ht.saturating_sub(1).saturating_sub(i);
                let offset = 24usize.saturating_add(index.saturating_mul(4));
                let Ok(ptr) = ade_endian::u32_at(&header_raw, offset) else {
                    continue;
                };
                if ptr == 0 {
                    continue;
                }
                if self.geometry.validate(BlockIndex(u64::from(ptr))).is_err() {
                    return Err(FsError::Malformed {
                        block: header_block,
                        detail: format!("data pointer outside the volume: {ptr}"),
                    });
                }
                let data = self.read_block(ptr)?;
                if ofs {
                    // Check the block's own header against what the table
                    // claims (IMP-002). Faults are recorded, never acted on:
                    // the bytes are read regardless, because refusing to
                    // recover data is the one thing a forensic tool must not
                    // do (D-012).
                    let seq = u32::try_from(index_in_file).unwrap_or(u32::MAX);
                    check_ofs_block(&data, ptr, seq, entry.block, payload, &mut faults);

                    let size = ade_endian::u32_at(&data, 12).unwrap_or(0) as usize;
                    let take = size.min(payload);
                    if let Some(slice) = data.get(OFS_HEADER..OFS_HEADER.saturating_add(take)) {
                        out.extend_from_slice(slice);
                    }
                } else {
                    out.extend_from_slice(&data);
                }
                index_in_file = index_in_file.saturating_add(1);
                if out.len() >= entry.byte_size as usize {
                    break;
                }
                // A file cannot exceed the volume holding it. Independent of the
                // extension chain's visited set, for the same reason `walk`
                // carries a cap (IMP-003).
                if out.len() >= volume_bytes {
                    exceeded_volume = true;
                    break;
                }
            }

            let next =
                ade_endian::u32_at(&header_raw, header_raw.len().saturating_sub(8)).unwrap_or(0);
            if next == 0 {
                break;
            }
            if !seen_headers.insert(next) {
                return Err(FsError::Cycle {
                    block: next,
                    chain: "file extension",
                });
            }
            if self.geometry.validate(BlockIndex(u64::from(next))).is_err() {
                return Err(FsError::Malformed {
                    block: header_block,
                    detail: format!("extension pointer outside the volume: {next}"),
                });
            }
            header_raw = self.read_block(next)?;
            let block_type = ade_endian::u32_at(&header_raw, 0).unwrap_or(0);
            if block_type != T_LIST {
                return Err(FsError::Malformed {
                    block: next,
                    detail: format!("expected T_LIST ({T_LIST}), found {block_type}"),
                });
            }
            header_block = next;
        }

        // `byte_size` caps the tail: the last data block is padded, and FFS
        // carries no length of its own. It is a cap, never a target — the
        // buffer is never extended to reach it.
        out.truncate(entry.byte_size as usize);
        Ok(FileContents {
            declared_size: entry.byte_size,
            short_by: entry
                .byte_size
                .saturating_sub(u32::try_from(out.len()).unwrap_or(u32::MAX)),
            bytes: out,
            faults,
            exceeded_volume,
        })
    }

    /// Follow a hard link to the entry it stands for.
    ///
    /// A hard-link block holds no data: `real_entry` names the block it points
    /// at (ADF FAQ §4.6). Anything that is not a link resolves to itself, so
    /// callers can resolve unconditionally.
    ///
    /// Carries a visited set. AmigaDOS points a link straight at its target, so
    /// a chain should never occur — but `real_entry` comes off the disk, and a
    /// pointer that loops must terminate the walk rather than the process
    /// (AV-001). The target is bounds-checked before it is followed (AV-004).
    ///
    /// # Errors
    /// [`FsError::BrokenLink`] if the target cannot be read, is not an entry,
    /// or the chain loops. A soft link resolves to an error too: it stores a
    /// *path* rather than a block, and AmigaDOS 3.0 removed support for them.
    pub fn resolve(&self, entry: &Entry) -> Result<Entry, FsError> {
        if !entry.kind.is_link() {
            return Ok(entry.clone());
        }
        if entry.kind == EntryKind::SoftLink {
            return Err(FsError::BrokenLink {
                block: entry.block,
                detail: "soft links name a path, not a block; support was \
                         removed in AmigaDOS 3.0"
                    .to_owned(),
            });
        }

        let mut seen: HashSet<u32> = HashSet::from([entry.block]);
        let mut target = entry.real_entry;
        loop {
            if target == 0 {
                return Err(FsError::BrokenLink {
                    block: entry.block,
                    detail: "link names no target".to_owned(),
                });
            }
            if !seen.insert(target) {
                return Err(FsError::BrokenLink {
                    block: entry.block,
                    detail: format!("link chain loops at block {target}"),
                });
            }
            if self
                .geometry
                .validate(BlockIndex(u64::from(target)))
                .is_err()
            {
                return Err(FsError::BrokenLink {
                    block: entry.block,
                    detail: format!("target {target} is outside the volume"),
                });
            }
            let raw = self.read_block(target)?;
            let resolved = Entry::parse(&raw, target).map_err(|e| FsError::BrokenLink {
                block: entry.block,
                detail: e.to_string(),
            })?;
            if !resolved.looks_like_an_entry() {
                return Err(FsError::BrokenLink {
                    block: entry.block,
                    detail: format!("target {target} is not a directory entry"),
                });
            }
            if resolved.kind.is_link() {
                // Should not happen on an AmigaDOS-written disk; follow it
                // anyway rather than assuming the disk is well-formed.
                target = resolved.real_entry;
                continue;
            }
            return Ok(resolved);
        }
    }

    /// Every block a file occupies: its header, its extension blocks, and its
    /// data blocks.
    ///
    /// Needed wherever the question is "what does this file *use*" rather than
    /// "what does it contain" — bitmap cross-checking, cross-link detection,
    /// and eventually salvage (F-012).
    ///
    /// Bounded the same way [`Self::read_file`] is: a visited set on the
    /// extension chain, plus a hard cap at the volume's block count (IMP-003).
    ///
    /// # Errors
    /// A read error on the file header.
    pub fn file_blocks(&self, entry: &Entry) -> Result<Vec<u32>, FsError> {
        let mut blocks = vec![entry.block];
        self.file_table(entry, |b, _| blocks.push(b))?;
        Ok(blocks)
    }

    /// A file's data blocks, first to last, as its header and extension
    /// blocks list them — without the header and extension blocks
    /// themselves. Bounded as [`Self::file_blocks`] is.
    ///
    /// # Errors
    /// A read error on the file header.
    pub fn data_blocks(&self, entry: &Entry) -> Result<Vec<u32>, FsError> {
        let mut blocks = Vec::new();
        self.file_table(entry, |b, is_data| {
            if is_data {
                blocks.push(b);
            }
        })?;
        Ok(blocks)
    }

    /// Every block a file's tables name, in order, each with whether it is
    /// a data block (`true`) or an extension block (`false`).
    fn file_table(&self, entry: &Entry, mut each: impl FnMut(u32, bool)) -> Result<(), FsError> {
        let cap = usize::try_from(self.geometry.total_blocks()).unwrap_or(usize::MAX);
        let ht = self.hash_table_size() as usize;
        let mut count = 1usize;
        let mut header_raw = self.read_block(entry.block)?;
        let mut seen: HashSet<u32> = HashSet::from([entry.block]);

        loop {
            let high_seq = ade_endian::u32_at(&header_raw, 8).unwrap_or(0) as usize;
            for i in 0..high_seq.min(ht) {
                if count >= cap {
                    return Ok(());
                }
                let index = ht.saturating_sub(1).saturating_sub(i);
                let offset = 24usize.saturating_add(index.saturating_mul(4));
                let Ok(ptr) = ade_endian::u32_at(&header_raw, offset) else {
                    continue;
                };
                if ptr != 0 && self.geometry.validate(BlockIndex(u64::from(ptr))).is_ok() {
                    each(ptr, true);
                    count = count.saturating_add(1);
                }
            }
            let next =
                ade_endian::u32_at(&header_raw, header_raw.len().saturating_sub(8)).unwrap_or(0);
            if next == 0 || !seen.insert(next) || count >= cap {
                break;
            }
            if self.geometry.validate(BlockIndex(u64::from(next))).is_err() {
                break;
            }
            let Ok(raw) = self.read_block(next) else {
                break;
            };
            if ade_endian::u32_at(&raw, 0).unwrap_or(0) != T_LIST {
                break;
            }
            each(next, false);
            count = count.saturating_add(1);
            header_raw = raw;
        }
        Ok(())
    }

    /// Walk the whole tree from `start`, depth first.
    ///
    /// Carries one visited set across the entire walk, so a hard link that
    /// points back up the tree terminates rather than recursing (AV-001).
    ///
    /// # Two defences, not one
    ///
    /// The visited set is the correctness mechanism. Behind it sits a hard
    /// structural cap — a volume cannot hold more entries than it has blocks —
    /// that does **not** depend on the set being right.
    ///
    /// That redundancy is deliberate. D-006 forbids unbounded allocation on a
    /// parse path, and resting the Critical-rated AV-001 vector on a single
    /// `HashSet::insert` proved too thin: removing that one call made ADE
    /// allocate 28.8 GB and take the host down, the same failure shape as the
    /// reference implementation's (SPEC §Corpus observations). The cap turns
    /// that into a reported fault, which is the difference between an invariant
    /// that is *tested* and one merely *asserted* (IMP-003).
    ///
    /// # Errors
    /// A read error on the starting directory.
    pub fn walk(&self, start: u32) -> Result<Walk, FsError> {
        // A volume cannot contain more entries than it has blocks, nor can more
        // directories be pending than exist. Neither bound consults `visited`.
        let cap = usize::try_from(self.geometry.total_blocks()).unwrap_or(usize::MAX);
        let mut out: Vec<(String, Entry)> = Vec::new();
        let mut hit_limit = false;
        let mut damaged: Vec<DamagedDirectory> = Vec::new();
        let mut visited: HashSet<u32> = HashSet::from([start]);
        // Depth is carried explicitly: bounding the entry count is not enough,
        // because each path is built from its parent's. A cycle makes the
        // *strings* grow without bound — "a/b/a/b/a/b/…" — even while the
        // count stays inside its cap. Found by mutation-testing this very
        // function: the first version of the cap still reached 4 GB.
        let mut stack = vec![(String::new(), start, 0usize)];

        'outer: while let Some((prefix, dir, depth)) = stack.pop() {
            let listing = match self.list(dir) {
                Ok(listing) => listing,
                Err(e) => {
                    damaged.push(DamagedDirectory {
                        block: dir,
                        path: prefix,
                        faults: vec![e],
                        cycles: Vec::new(),
                        merges: Vec::new(),
                    });
                    continue;
                }
            };
            if !listing.is_clean() {
                damaged.push(DamagedDirectory {
                    block: dir,
                    path: prefix.clone(),
                    faults: listing.faults,
                    cycles: listing.cycles,
                    merges: listing.merges,
                });
            }
            for entry in listing.entries {
                if out.len() >= cap {
                    hit_limit = true;
                    break 'outer;
                }
                let path = if prefix.is_empty() {
                    entry.name_lossy()
                } else {
                    format!("{prefix}/{}", entry.name_lossy())
                };
                // A hard link to a directory is a directory: descend through
                // it, but mark the *resolved* block as visited so the same
                // directory is not walked once per link pointing at it. That
                // is also the AV-001 cycle in its legitimate form.
                let descend = if entry.kind.is_link() {
                    self.resolve(&entry).ok().map(|t| t.block)
                } else {
                    Some(entry.block)
                };
                if entry.kind.is_directory() && descend.is_some_and(|b| visited.insert(b)) {
                    // A tree cannot nest deeper than it has directory blocks,
                    // and cannot have more pending than it has blocks.
                    if depth >= cap || stack.len() >= cap {
                        hit_limit = true;
                        break 'outer;
                    }
                    if let Some(b) = descend {
                        stack.push((path.clone(), b, depth.saturating_add(1)));
                    }
                }
                out.push((path, entry));
            }
        }
        Ok(Walk {
            entries: out,
            damaged,
            hit_limit,
        })
    }
}

/// An entry filed under a hash slot its name does not hash to (IMP-012).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Misplaced {
    /// The entry's block.
    pub block: u32,
    /// Its name, as stored.
    pub name: Vec<u8>,
    /// The slot it was found in.
    pub slot: u32,
    /// The slot the volume's hash function gives its name.
    pub expected: u32,
    /// Whether the volume's *other* hash function — plain on an international
    /// volume, international on a plain one — gives the slot it is in.
    pub other_mode: bool,
}

/// A directory a walk could not list in full (BUG-016).
#[derive(Debug, Clone)]
pub struct DamagedDirectory {
    /// The directory's block.
    pub block: u32,
    /// Its path from where the walk started; empty for the start itself.
    pub path: String,
    /// What went wrong: a slot or chain pointing outside the volume or at a
    /// block that is not an entry, or the directory itself unreadable.
    pub faults: Vec<FsError>,
    /// Chains that loop, ending early.
    pub cycles: Vec<FsError>,
    /// Blocks where two slots' chains merge, losing nothing.
    pub merges: Vec<u32>,
}

impl DamagedDirectory {
    /// Whether entries may be missing from the walk because of it.
    #[must_use]
    pub fn loses_entries(&self) -> bool {
        !self.faults.is_empty() || !self.cycles.is_empty()
    }
}

/// What a path resolved to, and how (BUG-013).
#[derive(Debug, Clone)]
pub struct Found {
    /// The entry.
    pub entry: Entry,
    /// Components AmigaDOS could not have found by name — every copy filed
    /// under a wrong hash slot — and that were found by walking their
    /// directory instead. Empty for an ordinary path.
    pub walked: Vec<String>,
}

/// Two or more entries in one directory with the same name (IMP-016).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Duplicate {
    /// The name, as the first of them stores it.
    pub name: Vec<u8>,
    /// Every entry's block, in listing order.
    pub blocks: Vec<u32>,
    /// The one AmigaDOS opens by name, or `None` if a lookup reaches none of
    /// them — every one filed in a wrong slot.
    pub reached: Option<u32>,
}

/// The result of listing a directory: what was found, and what went wrong.
///
/// Faults do not abort the listing. A directory with one broken hash chain
/// still has usable entries in its other slots, and a forensic tool should
/// return them rather than nothing.
#[derive(Debug, Default)]
pub struct Listing {
    /// Entries found, in hash-table order.
    pub entries: Vec<Entry>,
    /// Chains that loop back on themselves (AV-001): listing the directory
    /// the way AmigaDOS does would never finish.
    pub cycles: Vec<FsError>,
    /// Blocks where one slot's chain runs into a chain an earlier slot
    /// already listed. Nothing is lost — the shared tail is listed once — but
    /// AmigaDOS never writes it, and unlinking an entry from the shared tail
    /// through one chain leaves the other pointing at it.
    pub merges: Vec<u32>,
    /// Other problems encountered while walking.
    pub faults: Vec<FsError>,
}

impl Listing {
    /// Whether anything went wrong.
    #[must_use]
    pub fn is_clean(&self) -> bool {
        self.cycles.is_empty() && self.merges.is_empty() && self.faults.is_empty()
    }

    /// Whether some entry the table points at may be missing from
    /// `entries`: a fault, or a loop, which ends its chain early. A merge
    /// loses nothing.
    #[must_use]
    pub fn is_complete(&self) -> bool {
        self.cycles.is_empty() && self.faults.is_empty()
    }

    /// Entries that are directories.
    pub fn directories(&self) -> impl Iterator<Item = &Entry> {
        self.entries.iter().filter(|e| e.kind.is_directory())
    }

    /// Entries that are files.
    pub fn files(&self) -> impl Iterator<Item = &Entry> {
        self.entries.iter().filter(|e| e.kind.is_file())
    }
}

/// Something wrong with an OFS data block.
///
/// OFS data blocks carry a header — type, owning file, sequence number, length
/// — and it can disagree with the table that pointed here. FFS blocks have no
/// header, so none of this applies to them: C-005's forensic asymmetry again.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DataFaultKind {
    /// The block is entirely zero. Usually an allocated-but-never-written
    /// block, or a table entry left pointing at free space.
    Zeroed,
    /// The primary type is not `T_DATA`, so this is not a data block at all.
    NotADataBlock {
        /// What the type field said.
        found: u32,
    },
    /// The block belongs to a different file.
    WrongOwner {
        /// The file header that claimed it.
        expected: u32,
        /// The file header the block names.
        found: u32,
    },
    /// The sequence number is not the position the table put it in.
    OutOfSequence {
        /// Position in the file, counting from 1.
        expected: u32,
        /// The block's own claim.
        found: u32,
    },
    /// `data_size` exceeds what a block can hold, so it was clamped.
    OversizedLength {
        /// The declared length.
        declared: u32,
        /// The most a block can carry.
        capacity: u32,
    },
}

impl core::fmt::Display for DataFaultKind {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::Zeroed => f.write_str("data block is entirely zero"),
            Self::NotADataBlock { found } => {
                write!(f, "not a data block: type {found:#x}, expected {T_DATA}")
            }
            Self::WrongOwner { expected, found } => {
                write!(f, "block belongs to file header {found}, not {expected}")
            }
            Self::OutOfSequence { expected, found } => {
                write!(f, "sequence number {found}, expected {expected}")
            }
            Self::OversizedLength { declared, capacity } => {
                write!(
                    f,
                    "declared length {declared} exceeds the {capacity}-byte capacity"
                )
            }
        }
    }
}

/// A data-block fault, summarised across every block that showed it.
///
/// Summarised rather than one entry per block: a cracked disk can have dozens
/// of bad blocks in a row, and a health report that lists each one buries the
/// finding it is trying to surface.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DataFault {
    /// What was wrong.
    pub kind: DataFaultKind,
    /// The first block it was seen on.
    pub first_block: u32,
    /// Its position in the file, counting from 1.
    pub first_index: u32,
    /// How many blocks showed this fault.
    pub count: u32,
}

impl core::fmt::Display for DataFault {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        write!(f, "{}", self.kind)?;
        if self.count > 1 {
            write!(f, " ({} blocks, first at {})", self.count, self.first_block)?;
        } else {
            write!(f, " (block {})", self.first_block)?;
        }
        Ok(())
    }
}

/// A file's contents, with whatever the disk failed to deliver.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileContents {
    /// The bytes actually recovered.
    pub bytes: Vec<u8>,
    /// The size the file header claimed.
    pub declared_size: u32,
    /// How many bytes short of the declared size the read came up.
    ///
    /// Non-zero means the data blocks did not supply everything the header
    /// promised. On real disks this is usually genuine damage rather than a
    /// reader fault, but either way it is the caller's to report, not ADE's to
    /// hide.
    pub short_by: u32,
    /// Set when the read stopped at the volume's size rather than because the
    /// data ran out.
    ///
    /// A file cannot legitimately exceed the volume holding it, so this means a
    /// chain escaped its visited set — a fault in ADE, not in the disk. It
    /// exists so such a fault surfaces as a report rather than as an exhausted
    /// machine (IMP-003).
    pub exceeded_volume: bool,
    /// Structural faults found in the OFS data blocks, summarised by kind.
    ///
    /// Empty for FFS, which has no data-block headers to check. Non-empty does
    /// **not** mean the bytes are wrong — ADE reads them anyway and says so,
    /// because refusing to recover data is the one thing a forensic tool must
    /// not do (D-012). It means the structure stopped agreeing with itself,
    /// which is the difference between "this file is short" and "this file
    /// stopped being a file here".
    pub faults: Vec<DataFault>,
}

impl FileContents {
    /// Whether the file read complete **and** its structure held.
    #[must_use]
    pub fn is_complete(&self) -> bool {
        self.short_by == 0 && self.faults.is_empty() && !self.exceeded_volume
    }

    /// Whether every declared byte was recovered, regardless of structure.
    #[must_use]
    pub const fn is_full_length(&self) -> bool {
        self.short_by == 0
    }

    /// The recovered bytes, discarding the completeness information.
    #[must_use]
    pub fn into_bytes(self) -> Vec<u8> {
        self.bytes
    }
}

/// Check one OFS data block against what the table claimed of it.
///
/// Records faults into `faults`, coalescing repeats of the same kind so a
/// hundred consecutive bad blocks report once with a count rather than a
/// hundred times (IMP-002).
fn check_ofs_block(
    data: &[u8],
    block: u32,
    expected_seq: u32,
    owner: u32,
    payload: usize,
    faults: &mut Vec<DataFault>,
) {
    let mut note = |kind: DataFaultKind| {
        // Coalesce on kind *discriminant* rather than on equality, so that
        // twenty blocks each naming a different wrong owner still summarise
        // as one finding rather than twenty.
        if let Some(existing) = faults
            .iter_mut()
            .find(|f| core::mem::discriminant(&f.kind) == core::mem::discriminant(&kind))
        {
            existing.count = existing.count.saturating_add(1);
        } else {
            faults.push(DataFault {
                kind,
                first_block: block,
                first_index: expected_seq,
                count: 1,
            });
        }
    };

    if data.iter().all(|&b| b == 0) {
        // More specific and more useful than "type 0 is not T_DATA": an
        // all-zero block is an allocated-but-unwritten block or a table entry
        // left pointing at free space, which is a different story from a
        // block holding someone else's data.
        note(DataFaultKind::Zeroed);
        return;
    }

    let block_type = ade_endian::u32_at(data, 0).unwrap_or(0);
    if block_type != T_DATA {
        note(DataFaultKind::NotADataBlock { found: block_type });
        // The remaining fields are meaningless if this is not a data block.
        return;
    }
    let header_key = ade_endian::u32_at(data, 4).unwrap_or(0);
    if header_key != owner {
        note(DataFaultKind::WrongOwner {
            expected: owner,
            found: header_key,
        });
    }
    let seq = ade_endian::u32_at(data, 8).unwrap_or(0);
    if seq != expected_seq {
        note(DataFaultKind::OutOfSequence {
            expected: expected_seq,
            found: seq,
        });
    }
    let declared = ade_endian::u32_at(data, 12).unwrap_or(0);
    if declared as usize > payload {
        note(DataFaultKind::OversizedLength {
            declared,
            capacity: u32::try_from(payload).unwrap_or(u32::MAX),
        });
    }
}

/// The result of a tree walk.
///
/// A struct rather than a bare `Vec`, so that hitting the structural cap is
/// reportable. A truncated walk indistinguishable from a complete one would be
/// the worst of both worlds: bounded, but silently wrong.
#[derive(Debug, Default)]
pub struct Walk {
    /// Every entry reached, as `(path, entry)`.
    pub entries: Vec<(String, Entry)>,
    /// Directories that could not be listed in full, in the order reached
    /// (BUG-016). The entries they did yield are in `entries`; what they did
    /// not is why a caller deciding which blocks are in use must look here.
    pub damaged: Vec<DamagedDirectory>,
    /// Set when the walk stopped at the structural cap.
    ///
    /// Means the visited set failed to terminate a cycle — a fault in ADE
    /// rather than in the disk (IMP-003, AV-001).
    pub hit_limit: bool,
}
