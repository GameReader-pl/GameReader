//! Movie subtitles: one owned packet per decoder publication, consumed on display.
//!
//! The player renders the same decoded packet on every frame, and there is no one-shot
//! display callback. So ownership is split from rendering: the decoder's publication
//! copies the slot's text into a pending packet, and the display selector takes it once
//! its native gates and PTS test pass. Later frames find nothing to take. This is a
//! producer/consumer queue, not a seen-text cache: a new publication with identical text
//! is a new packet. Packets published before injection or skipped by the player are
//! never emitted.

use super::cues::{read_cues, UNREADABLE};
use super::layout::{
    FRAME_DISPLAY, PLAYER_DISPLAY_GATE, RECORD_RECT_COUNT, RECORD_START_MS, RING_SLOTS,
    SUBTITLE_COUNT, SUBTITLE_READ_INDEX, SUBTITLE_RECORDS, SUBTITLE_RECORD_SIZE, VIDEO_FRAMES,
    VIDEO_FRAME_SIZE, VIDEO_READ_INDEX,
};
use super::memory::{read_f64, read_i32, read_ptr, read_u32};
use crate::PluginHost;

type Packet = Vec<String>;

/// Pending packets of the player's four-slot subtitle ring.
#[derive(Debug)]
pub(super) struct MovieQueue {
    player: Option<usize>,
    slots: [Option<Packet>; RING_SLOTS],
}

impl MovieQueue {
    pub const fn new() -> Self {
        Self {
            player: None,
            slots: [None, None, None, None],
        }
    }

    /// The decoder finished `record` of `player`'s ring: it replaces that slot's packet.
    pub fn publish(
        &mut self,
        host: &PluginHost,
        player: usize,
        record: usize,
    ) -> Result<(), &'static str> {
        let slot = record
            .checked_sub(player + SUBTITLE_RECORDS)
            .filter(|offset| offset % SUBTITLE_RECORD_SIZE == 0)
            .map(|offset| offset / SUBTITLE_RECORD_SIZE)
            .filter(|&slot| slot < RING_SLOTS)
            .ok_or("decoder record outside the four-slot subtitle ring")?;
        if self.player != Some(player) {
            self.player = Some(player);
            self.slots = Self::new().slots;
        }
        // Drop the old packet before any fallible read of the reused slot.
        self.slots[slot] = None;
        self.slots[slot] = Some(read_cues(host, record)?);
        Ok(())
    }

    /// The packet the display selector shows now, following its exact native gates:
    /// a displayable video frame, an open display gate, queued subtitles, a registered
    /// subtitle handler (`handler` is that global's address), and `start <= frame PTS`.
    pub fn take_displayed(
        &mut self,
        host: &PluginHost,
        player: usize,
        handler: usize,
    ) -> Result<Option<Packet>, &'static str> {
        if self.player != Some(player) || self.slots.iter().all(Option::is_none) {
            return Ok(None);
        }
        let read_ptr = |addr| read_ptr(host, addr).ok_or(UNREADABLE);
        let video = read_u32(host, player + VIDEO_READ_INDEX).ok_or(UNREADABLE)? as usize;
        if video >= RING_SLOTS {
            return Err("invalid video ring index");
        }
        let frame = player + VIDEO_FRAMES + VIDEO_FRAME_SIZE * video;
        if read_ptr(frame + FRAME_DISPLAY)? == 0
            || read_ptr(player + PLAYER_DISPLAY_GATE)? == 0
            || read_i32(host, player + SUBTITLE_COUNT).ok_or(UNREADABLE)? <= 0
            || read_ptr(handler)? == 0
        {
            return Ok(None);
        }
        let slot = read_u32(host, player + SUBTITLE_READ_INDEX).ok_or(UNREADABLE)? as usize;
        if slot >= RING_SLOTS {
            return Err("invalid subtitle ring index");
        }
        let record = player + SUBTITLE_RECORDS + SUBTITLE_RECORD_SIZE * slot;
        let start = read_f64(host, record).ok_or(UNREADABLE)?
            + f64::from(read_u32(host, record + RECORD_START_MS).ok_or(UNREADABLE)?) / 1000.0;
        let frame_pts = read_f64(host, frame).ok_or(UNREADABLE)?;
        // The native x87 compare accepts `start <= pts` and rejects unordered values.
        let due = start <= frame_pts;
        if !due || read_u32(host, record + RECORD_RECT_COUNT).ok_or(UNREADABLE)? == 0 {
            return Ok(None);
        }
        Ok(self.slots[slot].take())
    }
}
