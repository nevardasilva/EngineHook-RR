//! A loose file's reads into a chunk on the card, on the software adapter.

use super::*;
use crate::buffer::cpu_copy::address;
use crate::buffer::decode::Entry;
use crate::buffer::record::off;
use crate::buffer::tests_cpu_copy::pattern;
use crate::buffer::tests_native::{Fixture, do_create, drop_engine_reference, field, record, release_record, request};
use crate::streamed_chunks::{self, tests::{book_alone, forget_gpu_chunk}};
use enginehook_core::resources::QueueUse;

const FILE: u64 = 0x1234_5678;
/// Where the chunk's bytes start in the file: after the resource header.
const HEAD: u64 = 16;

fn at(offset: u64) -> Source {
    Source { archive: FILE, offset: HEAD + offset }
}

#[test]
fn a_model_read_in_pieces_is_whole_on_the_card() {
    let _alone = book_alone();
    let f = Fixture::new();
    const SIZE: usize = 0x3_0000;
    let bytes = pattern(SIZE);
    let chunk = streamed_chunks::alloc_gpu(SIZE).unwrap();
    assert!(on_the_card(chunk) && !on_the_card(bytes.as_ptr() as usize));
    // As the title cuts it: pieces of any length, one after the other.
    let mut from = 0;
    for len in [0x1_0000, 0x4000, 0x7ff0, SIZE - 0x1_0000 - 0x4000 - 0x7ff0] {
        try_land(&f.owner, at(from as u64), chunk + from, &bytes[from..from + len]).unwrap();
        from += len;
    }
    let Ok(Some((key, 0))) = streamed_chunks::gpu_range(chunk, SIZE as u64) else { panic!("the chunk has its buffer") };
    assert_eq!(f.owner.book().ready(key), Ok(true), "the title may use it as soon as its read ended");

    // The model's buffer over it holds the file's bytes.
    let mut vertices = record(32, 0xC00, 9, 0, 0);
    do_create(&f.owner, &mut vertices, Some(&request(&[], chunk as u64 + 0x1_0000)), Entry::ResourceContent).expect("a view");
    // SAFETY: a whole record in plain memory; the copy lives until the release below.
    let got = unsafe { std::slice::from_raw_parts(address(&f.owner, vertices.as_ptr().cast()).unwrap() as *const u8, 0x1_8000) };
    assert!(got == &bytes[0x1_0000..0x2_8000], "the file's bytes");

    let words = release_record(field(&vertices, off::RESOURCE), 0);
    // SAFETY: a four-word release record.
    unsafe { crate::buffer::native::release(&f.owner, words.as_ptr()) }.unwrap();
    drop_engine_reference(&vertices);
    f.owner.book().release(key, QueueUse::NONE).unwrap();
    forget_gpu_chunk(chunk, SIZE);
}

#[test]
fn a_read_that_fits_no_chunk_is_refused_by_name() {
    let _alone = book_alone();
    let f = Fixture::new();
    const SIZE: usize = 0x1_0000;
    let chunk = streamed_chunks::alloc_gpu(SIZE).unwrap();
    let bytes = pattern(SIZE + 1);
    assert_eq!(try_land(&f.owner, at(0), chunk, &bytes), Err(gpu::OUTSIDE), "longer than the chunk");
    try_land(&f.owner, at(0), chunk, &bytes[..0x8000]).unwrap();
    let other = Source { archive: FILE + 1, offset: HEAD };
    assert_eq!(try_land(&f.owner, other, chunk + 0x8000, &bytes[..0x100]), Err(gpu::FOREIGN), "another file's");
    let Ok(Some((key, 0))) = streamed_chunks::gpu_range(chunk, 1) else { panic!("the chunk has its buffer") };
    f.owner.book().release(key, QueueUse::NONE).unwrap();
    forget_gpu_chunk(chunk, SIZE);
    assert!(try_land(&f.owner, at(0), chunk, &bytes[..16]).is_err(), "a chunk that is gone");
}
