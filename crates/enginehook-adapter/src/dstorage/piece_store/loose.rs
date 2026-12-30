//! Streamed resources read from loose files, the part for the card.
//!
//! The title's own streamer for loose files reads a resource with plain
//! `ReadFile` calls, one for each chunk. A class-B chunk of a GPU store has no
//! memory ([`crate::streamed_chunks::gpu`]): the system cannot write to its
//! token, and the title asks again for ever. So the system layer reads those
//! bytes into memory of its own and hands them here ([`land`]), and they go
//! through the uploader into the chunk's buffer. The chunk is named by its file
//! as an archive's is, so one that comes back is not read twice on the card.
//!
//! No entry of the converted store is involved: a loose file is the player's
//! own, plain, and small.

use enginehook_contract::plan::Dst;
use enginehook_contract::refusal::{Refusal, Value, hex, stop_with};
use enginehook_d3d12::resource::upload::DEVICE_LOST;
use enginehook_telemetry::{count, counters};

use super::gpu::{Booked, GPU_NO_STORAGE};
use crate::device::DeviceOwner;
use crate::streamed_chunks::fill::{self, Piece, Source};
use crate::streamed_chunks::gpu;

counters! {
    pub LANDED = "dstorage/loose-gpu-reads";
    pub LANDED_BYTES = "dstorage/loose-gpu-bytes";
}

/// Seam of the reads.
pub const SEAM: &str = "content/loose-gpu-reads";

/// A loose file of prebuilt acceleration structures: what the title asks of
/// one is taken at the conversion, which has not seen this file.
pub const ACCELERATION: Refusal = Refusal::new("loose-acceleration-structure");
/// The copy did not end in time: the GPU does not progress.
pub const WAIT: Refusal = Refusal::new("loose-gpu-read-wait");

const WAIT_MS: u32 = 10_000;

/// Whether a read's destination is a chunk on the card.
pub fn on_the_card(destination: usize) -> bool {
    gpu::is_token(destination)
}

/// Puts `bytes`, read at `offset` of the file `file` (its identity), into the
/// chunk at the token `destination`, and returns when they are there: the title
/// takes the end of its read for the end of the load.
pub fn land(file: u64, offset: u64, destination: usize, bytes: &[u8]) {
    if bytes.is_empty() {
        return;
    }
    let landed = crate::device::owner().ok_or(GPU_NO_STORAGE).and_then(|owner| try_land(owner, Source { archive: file, offset }, destination, bytes));
    if let Err(refusal) = landed {
        stop_with(
            SEAM,
            refusal,
            &[("file", hex(file)), ("offset", hex(offset)), ("destination", hex(destination as u64)), ("size", Value::U(bytes.len() as u64))],
        )
    }
}

fn try_land(owner: &DeviceOwner, source: Source, destination: usize, bytes: &[u8]) -> Result<(), Refusal> {
    let (chunk, at) = match fill::piece(destination, bytes.len() as u64, source, &Booked(owner))? {
        Some(Piece::Load(chunk, at)) => (chunk, at),
        Some(Piece::Held) => return Ok(()),
        Some(Piece::Facts(..)) => return Err(ACCELERATION),
        None => return Err(gpu::OUTSIDE),
    };
    let fence = owner.book().upload(chunk, bytes, Dst::Buffer { offset: at })?;
    owner.backend().uploader().wait_executed(fence, WAIT_MS).map_err(|why| if why == DEVICE_LOST { why } else { WAIT })?;
    count!(LANDED);
    count!(LANDED_BYTES, bytes.len());
    Ok(())
}

#[cfg(test)]
#[path = "tests_loose.rs"]
mod tests;
