//! The player's own textures (`.dgtex`, the "DGTX" files of the title's mod
//! tools) in place of the title's: a small store of its own, asked before the
//! converted one ([`super::stored::lookup`]).
//!
//! A `.dgtex` that replaces a texture names its `.ttpf` store and key and holds
//! the texture's logical bytes in that store, from its base page on: the same
//! console image, the same descriptor. So it goes through the conversion every
//! texture goes through ([`super::prewarm`]) and is kept under the very keys play
//! asks for that texture. The title's own converted textures are not touched.
//!
//! The store is named by what is in it (every file, the archives it stands in
//! for): another set of files is another folder, and the old one goes.
//!
//! A file that cannot be used is left out by name; the title's texture is shown.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use enginehook_cache::{AssetStore, Codec as _, GDeflate, Identity, KindLock, Level};
use enginehook_contract::refusal::Refusal;
use enginehook_d3d12::texture::stored::ChainSource;
use windows::Win32::Graphics::Direct3D12::ID3D12Device;

use super::convert_list::Listed;
use super::stored::{self, KIND_TEXTURE_MIPS};
use super::walk::{self, Walked};

/// The store kind (folder under the cache root).
pub const STORE_KIND: &str = "mod-textures";
/// Bumped when what is stored for the same files changes.
const VERSION: &str = "mod-textures-1";

/// Not a `.dgtex` of version 2, or a damaged one.
pub const DAMAGED: Refusal = Refusal::new("mod-texture-damaged");
/// The file adds a texture; only replacing one works here.
pub const ADDS: Refusal = Refusal::new("mod-texture-adds");
/// The store it names is not in the game's folder.
pub const NO_STORE: Refusal = Refusal::new("mod-texture-no-store");
/// Its key is not in the store it names.
pub const NO_KEY: Refusal = Refusal::new("mod-texture-no-key");
/// Its size, mips or format are not those of the texture it replaces.
pub const OTHER_SHAPE: Refusal = Refusal::new("mod-texture-other-shape");

/// Bytes before the texture's own.
const HEAD: usize = 512;
/// The bits of a record's second word that name its place in the store.
const PLACE: u64 = 0x1F_FFFF;

/// One replacing file, parsed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Replacement {
    /// The store's path under the game's folder, lower case with `\`.
    pub pool: String,
    pub key: u64,
    /// The record of the texture it was made for, without its place.
    pub record: (u64, u64),
    /// The texture's logical bytes, from its base page on.
    pub data: Vec<u8>,
}

/// Whether `pool` stays inside the game's folder.
fn plain_path(pool: &str) -> bool {
    !pool.is_empty() && !pool.contains(':') && pool.split('\\').all(|part| !part.is_empty() && part != "." && part != "..")
}

/// Parses a `.dgtex` file (pure).
pub fn parse(bytes: &[u8]) -> Result<Replacement, Refusal> {
    let head = bytes.get(..HEAD).ok_or(DAMAGED)?;
    let u32_at = |at: usize| u32::from_le_bytes([head[at], head[at + 1], head[at + 2], head[at + 3]]);
    let u64_at = |at: usize| u64::from(u32_at(at)) | u64::from(u32_at(at + 4)) << 32;
    if head[..4] != *b"DGTX" || u32_at(4) != 2 {
        return Err(DAMAGED);
    }
    match u32_at(8) {
        1 => {}
        2 => return Err(ADDS),
        _ => return Err(DAMAGED),
    }
    let data = &bytes[HEAD..];
    let len = usize::from(u16::from_le_bytes([head[176], head[177]]));
    let pool = head.get(178..178 + len).and_then(|p| std::str::from_utf8(p).ok()).ok_or(DAMAGED)?;
    let pool = pool.replace('/', "\\").to_ascii_lowercase();
    if data.is_empty() || data.len() != u32_at(40) as usize || !plain_path(&pool) {
        return Err(DAMAGED);
    }
    Ok(Replacement { pool, key: u64_at(16), record: (u64_at(24), u64_at(32) & !PLACE), data: data.to_vec() })
}

/// Every `.dgtex` under `folder`, in the order of their paths: of two for one
/// texture the later one is used.
pub fn files(folder: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let mut dirs = vec![folder.to_path_buf()];
    while let Some(dir) = dirs.pop() {
        for entry in std::fs::read_dir(&dir).into_iter().flatten().flatten() {
            let path = entry.path();
            match entry.file_type() {
                Ok(t) if t.is_dir() => dirs.push(path),
                Ok(t) if t.is_file() && path.extension().is_some_and(|e| e.eq_ignore_ascii_case("dgtex")) => out.push(path),
                _ => {}
            }
        }
    }
    out.sort();
    out
}

/// One read stream of a replaced texture: its units and keys, and the console
/// image they are made from.
struct Image {
    listed: Listed,
    bytes: Vec<u8>,
}

/// What a replacement becomes over the opened store it names.
fn images(store: &Walked, keys: &[u64], with: &Replacement) -> Result<Vec<Image>, Refusal> {
    let index = keys.iter().position(|&k| k == with.key).ok_or(NO_KEY)?;
    let page = store.store.pages.get(index).ok_or(NO_KEY)?;
    if (page.a1, page.a2 & !PLACE) != with.record {
        return Err(OTHER_SHAPE);
    }
    let (listed, unkeyed) = store.records(index)?;
    let staged = walk::staged_from(page, &with.data)?;
    if unkeyed != 0 || listed.len() != staged.len() {
        return Err(OTHER_SHAPE);
    }
    Ok(listed.into_iter().zip(staged).map(|(listed, bytes)| Image { listed, bytes }).collect())
}

/// What became of the player's textures.
#[derive(Debug, Default)]
pub struct Report {
    /// Textures replaced.
    pub used: usize,
    /// Pieces converted by this start (0: they were there).
    pub converted: usize,
    /// Files left out, each with the reason.
    pub refused: Vec<(PathBuf, Refusal)>,
}

/// Converts the textures under `folder` that are not converted yet and hands
/// their store to play. No file that can be used: nothing is stored or asked.
pub fn prepare(device: &ID3D12Device, cache_root: &Path, title_dir: &Path, dll_dir: &Path, folder: &Path) -> Result<Report, Refusal> {
    let mut report = Report::default();
    let mut chosen: BTreeMap<(String, u64), (PathBuf, Replacement)> = BTreeMap::new();
    for path in files(folder) {
        match std::fs::read(&path).map_err(|_| DAMAGED).and_then(|bytes| parse(&bytes)) {
            Ok(with) => {
                chosen.insert((with.pool.clone(), with.key), (path, with));
            }
            Err(why) => report.refused.push((path, why)),
        }
    }
    let mut stores: BTreeMap<String, Result<(Walked, Vec<u64>), Refusal>> = BTreeMap::new();
    let mut hash = xxhash_rust::xxh3::Xxh3::new();
    let mut made = Vec::new();
    for ((pool, key), (path, with)) in chosen {
        let store = stores.entry(pool.clone()).or_insert_with(|| {
            let opened = Walked::open(title_dir, &title_dir.join(&pool)).map_err(|_| NO_STORE)?;
            let keys = opened.store.keys()?;
            Ok((opened, keys))
        });
        let image = store.as_ref().map_err(|why| *why).and_then(|(store, keys)| Ok((store.archive, images(store, keys, &with)?)));
        match image {
            Ok((archive, images)) => {
                hash.update(&archive.to_le_bytes());
                hash.update(&key.to_le_bytes());
                hash.update(&xxhash_rust::xxh3::xxh3_128(&with.data).to_le_bytes());
                made.extend(images);
                report.used += 1;
            }
            Err(why) => report.refused.push((path, why)),
        }
    }
    if made.is_empty() {
        return Ok(report);
    }
    let identity = Identity {
        image_hash: stored::CONTENT_KEYED.to_owned(),
        producer: "enginehook-mod-textures".to_owned(),
        producer_version: format!("{VERSION}-{}-{:032x}", stored::CONVERTER_VERSION, hash.digest128()),
    };
    if !whole(cache_root, &identity, &made)? {
        report.converted = convert(device, cache_root, dll_dir, &identity, &made)?;
        // The set of files before this one.
        KindLock::take(cache_root, STORE_KIND).and_then(|lock| enginehook_cache::remove_old(&lock, &identity))?;
    }
    stored::install_mods(AssetStore::open_read(cache_root, STORE_KIND, &identity)?)?;
    Ok(report)
}

/// Whether the store of `identity` holds every unit of `made`.
fn whole(cache_root: &Path, identity: &Identity, made: &[Image]) -> Result<bool, Refusal> {
    if !AssetStore::finished(cache_root, STORE_KIND, identity) {
        return Ok(false);
    }
    let store = AssetStore::open_read(cache_root, STORE_KIND, identity)?;
    Ok(made.iter().flat_map(|image| &image.listed.units).all(|unit| store.contains(unit.key)))
}

fn convert(device: &ID3D12Device, cache_root: &Path, dll_dir: &Path, identity: &Identity, made: &[Image]) -> Result<usize, Refusal> {
    let store = AssetStore::open_write(cache_root, STORE_KIND, identity)?;
    let codec = GDeflate::load(dll_dir, 1, Level::Default)?;
    let mut converted = 0;
    let mut image = Vec::new();
    for Image { listed, bytes } in made {
        let plan = listed.facts.plan();
        let source = ChainSource::new(&plan, bytes, listed.top)?;
        for unit in listed.units.iter().filter(|unit| !store.contains(unit.key)) {
            source.convert(device, unit.id.first, unit.id.count, &mut image)?;
            let raw_len = u32::try_from(image.len()).map_err(|_| OTHER_SHAPE)?;
            let mut packed = Vec::new();
            codec.compress(&image, &mut packed)?;
            store.put_wait(unit.key, KIND_TEXTURE_MIPS, raw_len, packed)?;
            enginehook_contract::progress::note(enginehook_contract::progress::Signal::Convert);
            converted += 1;
        }
    }
    store.finish()?;
    Ok(converted)
}

#[cfg(test)]
#[path = "tests_mods.rs"]
mod tests;
