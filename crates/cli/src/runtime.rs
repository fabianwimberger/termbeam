//! Input reading, session ids and frame pacing helpers.

use std::io::Read;
use std::time::{Duration, Instant};

use crate::error::Error;

/// Maximum plain input size, re-exported from the core protocol.
pub const MAX_PLAIN_BYTES: u32 = termbeam_core::MAX_PLAIN_BYTES;

/// Reads the input file or stdin (`-`), rejecting more than 16 MiB.
pub fn read_input(path: &str) -> Result<Vec<u8>, Error> {
    let limit = usize::try_from(MAX_PLAIN_BYTES).unwrap_or(usize::MAX);
    let mut buffer = Vec::new();
    if path == "-" {
        let stdin = std::io::stdin();
        let mut handle = stdin.lock();
        read_limited(&mut handle, &mut buffer, limit)?;
    } else {
        let file = std::fs::File::open(path)?;
        let mut handle = std::io::BufReader::new(file);
        read_limited(&mut handle, &mut buffer, limit)?;
    }
    Ok(buffer)
}

fn read_limited<R: Read>(reader: &mut R, buffer: &mut Vec<u8>, limit: usize) -> Result<(), Error> {
    let mut limited = reader.take(limit as u64 + 1);
    limited.read_to_end(buffer)?;
    if buffer.len() > limit {
        return Err(Error::InputTooLarge {
            limit: MAX_PLAIN_BYTES,
        });
    }
    Ok(())
}

/// Draws a random non-zero u32 session id from `/dev/urandom`.
pub fn random_session_id() -> Result<u32, Error> {
    let mut file = std::fs::File::open("/dev/urandom")?;
    loop {
        let mut bytes = [0u8; 4];
        file.read_exact(&mut bytes)?;
        let id = u32::from_be_bytes(bytes);
        if id != 0 {
            return Ok(id);
        }
    }
}

/// Fixed-schedule deadline for a slot: `start + slot / fps` seconds, computed
/// exactly in nanoseconds without accumulating rounding drift.
pub fn slot_deadline(start: Instant, fps: u8, slot: u64) -> Instant {
    if fps == 0 {
        return start;
    }
    let nanos = (u128::from(slot) * 1_000_000_000u128) / u128::from(fps);
    let nanos = u64::try_from(nanos).unwrap_or(u64::MAX);
    start + Duration::from_nanos(nanos)
}

/// Slot index corresponding to `elapsed` since the schedule start: the current
/// (most recent) fixed-schedule slot.
pub fn slot_for_elapsed(elapsed: Duration, fps: u8) -> u64 {
    if fps == 0 {
        return 0;
    }
    let slot = (elapsed.as_nanos() * u128::from(fps)) / 1_000_000_000u128;
    u64::try_from(slot).unwrap_or(u64::MAX)
}

/// If rendering fell behind, jumps `last_slot` forward to the current slot
/// (incrementing across skipped frames instead of queuing stale ones). Never
/// moves backwards.
pub fn schedule_slot(last_slot: u64, elapsed: Duration, fps: u8) -> u64 {
    last_slot.max(slot_for_elapsed(elapsed, fps))
}
