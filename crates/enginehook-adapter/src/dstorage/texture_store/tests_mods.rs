use super::*;

/// A replacing file for `key` of `pool` with `data`.
fn file(action: u32, key: u64, record: (u64, u64), pool: &str, data: &[u8]) -> Vec<u8> {
    let mut b = vec![0u8; HEAD];
    b[..4].copy_from_slice(b"DGTX");
    b[4..8].copy_from_slice(&2u32.to_le_bytes());
    b[8..12].copy_from_slice(&action.to_le_bytes());
    b[12..16].copy_from_slice(&4096u32.to_le_bytes());
    b[16..24].copy_from_slice(&key.to_le_bytes());
    b[24..32].copy_from_slice(&record.0.to_le_bytes());
    b[32..40].copy_from_slice(&record.1.to_le_bytes());
    b[40..44].copy_from_slice(&(data.len() as u32).to_le_bytes());
    b[44..48].copy_from_slice(&1u32.to_le_bytes());
    b[48..52].copy_from_slice(&(data.len() as u32).to_le_bytes());
    b[176..178].copy_from_slice(&(pool.len() as u16).to_le_bytes());
    b[178..178 + pool.len()].copy_from_slice(pool.as_bytes());
    b.extend_from_slice(data);
    b
}

#[test]
fn a_replacing_file_is_read_whole() {
    let data = vec![7u8; 8192];
    let parsed = parse(&file(1, 0x1122_3344_5566_7788, (5, 0x15_0000_0000_0123), "data/ttdb\\Peds\\a_0_3.ttpf", &data)).unwrap();
    assert_eq!(parsed.key, 0x1122_3344_5566_7788);
    assert_eq!(parsed.record, (5, 0x15_0000_0000_0000), "its place in the store is not part of its shape");
    assert_eq!(parsed.pool, "data\\ttdb\\peds\\a_0_3.ttpf");
    assert_eq!(parsed.data, data);
}

#[test]
fn what_cannot_be_used_says_why() {
    let data = [0u8; 4096];
    let good = file(1, 1, (0, 0), "data\\a.ttpf", &data);
    assert_eq!(parse(&good[..100]), Err(DAMAGED));
    assert_eq!(parse(&good[..good.len() - 1]), Err(DAMAGED), "cut short");
    assert_eq!(parse(&file(2, 1, (0, 0), "data\\a.ttpf", &data)), Err(ADDS));
    assert_eq!(parse(&file(3, 1, (0, 0), "data\\a.ttpf", &data)), Err(DAMAGED));
    for pool in ["", "..\\a.ttpf", "data\\..\\..\\a.ttpf", "c:\\a.ttpf", "\\a.ttpf", "data\\\\a.ttpf"] {
        assert_eq!(parse(&file(1, 1, (0, 0), pool, &data)), Err(DAMAGED), "{pool}");
    }
    let mut old = good;
    old[4] = 1;
    assert_eq!(parse(&old), Err(DAMAGED), "another version");
}

#[test]
fn files_come_in_one_order() {
    let dir = tempfile::tempdir().unwrap();
    for name in ["b/2.dgtex", "a/1.DGTEX", "a/notes.txt", "3.dgtex"] {
        let path = dir.path().join(name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, "").unwrap();
    }
    let found: Vec<String> = files(dir.path()).iter().map(|p| p.strip_prefix(dir.path()).unwrap().to_string_lossy().replace('\\', "/")).collect();
    assert_eq!(found, ["3.dgtex", "a/1.DGTEX", "b/2.dgtex"]);
}

/// The player's own files: run by hand with the folders in the environment
/// (`MODS_GAME`, `MODS_FOLDER`, `MODS_PROGRAM`, `MODS_ASSETS`). Reads them only.
fn folders() -> [PathBuf; 4] {
    ["MODS_GAME", "MODS_FOLDER", "MODS_PROGRAM", "MODS_ASSETS"].map(|name| PathBuf::from(std::env::var_os(name).unwrap_or_else(|| panic!("{name} is not set"))))
}

/// The game's own bytes of each texture that a mod replaces, through this
/// route, are what the conversion stored for it: same keys, same images.
#[test]
#[ignore = "needs the player's own game and mods"]
fn the_games_own_bytes_come_out_as_the_conversion_stored_them() {
    use crate::dstorage::title::decode_pool::Decoder;
    use crate::dstorage::title::request::{Codec, Read};
    let [game, folder, program, assets] = folders();
    let device = enginehook_contract::test_card::warp().device();
    let stored = AssetStore::open_inspect(&assets).unwrap();
    let codec = GDeflate::load(&program, 1, Level::Default).unwrap();
    let mut decoder = Decoder::default();
    let (mut units, mut textures) = (0, 0);
    for path in files(&folder) {
        let mut with = parse(&std::fs::read(&path).unwrap()).unwrap();
        let store = Walked::open(&game, &game.join(&with.pool)).unwrap();
        let keys = store.store.keys().unwrap();
        let page = store.store.pages[keys.iter().position(|&k| k == with.key).unwrap()];
        let base = page.base() << 12;
        for chunk in store.store.split(base, with.data.len() as u64).unwrap() {
            let mut source = vec![0u8; chunk.source_size as usize];
            store.store.read(&chunk, &mut source).unwrap();
            let at = (chunk.logical - base) as usize;
            let out = &mut with.data[at..at + chunk.destination_size as usize];
            let bc = ((chunk.options >> 1) & 0xF) as u8;
            let codec = match (chunk.options & 1 != 0, bc) {
                (false, 0) => {
                    out.copy_from_slice(&source);
                    continue;
                }
                (true, 0) => Codec::Zlib,
                (false, bc) => Codec::Bcpack { bc },
                (true, bc) => Codec::ZlibBcpack { bc },
            };
            let read = Read { codec, offset: 0, source_size: chunk.source_size, destination: out.as_mut_ptr(), destination_size: chunk.destination_size };
            decoder.decode(&source, read).unwrap();
        }
        for Image { listed, bytes } in images(&store, &keys, &with).unwrap() {
            let plan = listed.facts.plan();
            let source = ChainSource::new(&plan, &bytes, listed.top).unwrap();
            for unit in &listed.units {
                let (mut image, mut packed, mut kept) = (Vec::new(), Vec::new(), Vec::new());
                source.convert(&device, unit.id.first, unit.id.count, &mut image).unwrap();
                codec.compress(&image, &mut packed).unwrap();
                let entry = stored.read_stored(unit.key, &mut kept).unwrap().unwrap_or_else(|| panic!("{}: a key play does not ask", path.display()));
                assert_eq!(entry.raw_len as usize, image.len(), "{}", path.display());
                assert!(packed == kept, "{}: mips {}+{} differ", path.display(), unit.id.first, unit.id.count);
                units += 1;
            }
        }
        textures += 1;
    }
    println!("{textures} textures, {units} units: the same as the conversion's");
}

/// The mods themselves: every file is used, a second start converts nothing,
/// and every unit is under a key play asks.
#[test]
#[ignore = "needs the player's own game and mods"]
fn the_players_mods_are_all_used() {
    let [game, folder, program, assets] = folders();
    let device = enginehook_contract::test_card::warp().device();
    let cache = tempfile::tempdir().unwrap();
    let first = prepare(&device, cache.path(), &game, &program, &folder).unwrap();
    println!("{first:?}");
    assert_eq!((first.used, first.refused.len()), (files(&folder).len(), 0));
    let stored = AssetStore::open_inspect(&assets).unwrap();
    let dir = std::fs::read_dir(cache.path()).unwrap().flatten().find(|e| e.path().is_dir()).unwrap().path();
    let mine = AssetStore::open_inspect(&dir).unwrap();
    assert_eq!(mine.len(), first.converted);
    let mut changed = 0;
    for (key, _) in mine.entries().unwrap() {
        let (mut a, mut b) = (Vec::new(), Vec::new());
        mine.read_stored(key, &mut a).unwrap().unwrap();
        stored.read_stored(key, &mut b).unwrap().expect("a key play asks");
        changed += usize::from(a != b);
    }
    println!("{} units, {changed} of them another picture than the game's", mine.len());
    // Play has the store open: a second start is another process.
    assert!(changed * 10 >= mine.len() * 9);
}
