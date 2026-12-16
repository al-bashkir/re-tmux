// Copyright (c) 2012 Nicholas Marriott <nicholas.marriott@gmail.com>
// Copyright (c) 2012 George Nachman <tmux@georgester.com>
//
// Permission to use, copy, modify, and distribute this software for any
// purpose with or without fee is hereby granted, provided that the above
// copyright notice and this permission notice appear in all copies.
//
// THE SOFTWARE IS PROVIDED "AS IS" AND THE AUTHOR DISCLAIMS ALL WARRANTIES
// WITH REGARD TO THIS SOFTWARE INCLUDING ALL IMPLIED WARRANTIES OF
// MERCHANTABILITY AND FITNESS. IN NO EVENT SHALL THE AUTHOR BE LIABLE FOR
// ANY SPECIAL, DIRECT, INDIRECT, OR CONSEQUENTIAL DAMAGES OR ANY DAMAGES
// WHATSOEVER RESULTING FROM LOSS OF MIND, USE, DATA OR PROFITS, WHETHER
// IN AN ACTION OF CONTRACT, NEGLIGENCE OR OTHER TORTIOUS ACTION, ARISING
// OUT OF OR IN CONNECTION WITH THE USE OR PERFORMANCE OF THIS SOFTWARE.
//! The state of a control client (the queue of its output, its panes and window sizes, its
//! events) and the rules that need no client: what the age of a block decides, which lines go out,
//! how output bytes are escaped and how input is cut into lines. `control.rs` has the functions
//! that read the client and the panes by ID and call these.
#![forbid(unsafe_code)]

use std::collections::{BTreeMap, VecDeque};

use crate::*;

/// A block in the queue of a control client. It is the output of a pane (`size` bytes of the
/// buffer of the pane, queued at the time `t`), or a line of text (`line`, and `size` is 0) that
/// waits behind the output that was queued before it.
pub struct ControlBlock {
    pub size: usize,
    pub line: Option<Vec<u8>>,
    pub t: u64,
}

pub const CONTROL_PANE_OFF: i32 = 1;
pub const CONTROL_PANE_PAUSED: i32 = 2;

/// What a control client has for a pane.
pub struct ControlPane {
    pub offset: window_pane_offset,
    pub queued: window_pane_offset,

    pub flags: i32,

    /// The pane is in the list of the panes that have output to write (`ControlState::pending`).
    pub pending: bool,

    /// The output blocks of the pane, in the order that they were queued, by sequence number (see
    /// `ControlState::all_blocks`).
    pub blocks: VecDeque<u64>,
}

impl ControlPane {
    /// A pane that starts at `offset`.
    pub fn new(offset: window_pane_offset) -> Self {
        Self {
            offset,
            queued: offset,
            flags: 0,
            pending: false,
            blocks: VecDeque::new(),
        }
    }
}

/// Low and high watermarks.
pub const CONTROL_BUFFER_LOW: i32 = 512;
pub const CONTROL_BUFFER_HIGH: i32 = 8192;

/// Minimum to write to each client.
pub const CONTROL_WRITE_MINIMUM: i32 = 32;

/// Maximum age for clients that are not using pause mode.
pub const CONTROL_MAXIMUM_AGE: u64 = 300000;

/// Maximum buffered command replies for a client that is not reading.
pub const CONTROL_MAXIMUM_REPLY_BUFFER: usize = 64 * 1024 * 1024;

/// What `ControlState::check_age` found.
#[derive(Debug, PartialEq, Eq)]
pub enum AgeCheck {
    /// The client has pause-after, and its pane is paused now: its queued output is gone. The
    /// caller tells the client.
    Paused,
    /// The client has no pause-after, and the pane is too far behind: all the queued output of
    /// the client is gone and it reads no more. The caller ends the client.
    Behind,
}

/// The state of a control client. The client owns it from `control_start` to `control_stop`.
pub struct ControlState {
    /// The panes by ID (the order of the IDs).
    pub panes: BTreeMap<u32, ControlPane>,
    /// The window sizes that the client set, by window ID.
    pub windows: BTreeMap<u32, (u32, u32)>,

    /// The panes that have output to write, in the order that they got it.
    pub pending: VecDeque<u32>,

    /// All blocks that wait to be written, by sequence number: the order of the numbers is the
    /// order of the queue. A block is also in the list of its pane when it is output, and it goes
    /// from the middle of the queue when its pane drops it, so the queue is a map and not a
    /// `VecDeque`.
    pub all_blocks: BTreeMap<u64, ControlBlock>,
    /// The sequence number of the next block.
    next_block: u64,
    pub queued_reply_bytes: usize,

    /// Reads the commands of the client. It writes to the client too, in a client that has one
    /// descriptor (`-CC`).
    pub read_event: Option<BufferEvent>,
    /// Writes to the client, in a client that has an output descriptor of its own. In a `-CC`
    /// client it is none: the read event writes (see `write_event`).
    pub write_event: Option<BufferEvent>,

    /// The subscriptions of the client (`refresh-client -B`). The client owns the set from
    /// `control_start`, and `control_stop` ends it.
    pub subs: Option<MonitorSet>,

    /// Depth of open %begin/%end guard blocks and notifications deferred until the outermost
    /// block closes.
    pub guard_depth: i32,
    /// Notification lines that wait for the guard block to close (a notification must never
    /// appear inside the %begin/%end of a command).
    pub deferred: VecDeque<Vec<u8>>,
}

impl ControlState {
    /// A state with no panes, blocks or events.
    pub fn new() -> Box<Self> {
        Box::new(Self {
            panes: BTreeMap::new(),
            windows: BTreeMap::new(),
            pending: VecDeque::new(),
            all_blocks: BTreeMap::new(),
            next_block: 0,
            queued_reply_bytes: 0,
            read_event: None,
            write_event: None,
            subs: None,
            guard_depth: 0,
            deferred: VecDeque::new(),
        })
    }

    /// Add a block at the end of the queue. It gives the sequence number of the block.
    pub fn push_block(&mut self, block: ControlBlock) -> u64 {
        let seq = self.next_block;
        self.next_block = self.next_block.wrapping_add(1);
        self.all_blocks.insert(seq, block);
        seq
    }

    /// Take a block out of the queue (`control_free_block`). The bytes that a line block held are
    /// no more queued reply bytes.
    pub fn remove_block(&mut self, seq: u64) -> Option<ControlBlock> {
        let block = self.all_blocks.remove(&seq)?;
        if block.size == 0
            && let Some(line) = &block.line
        {
            let size = line.len() + 1;
            if self.queued_reply_bytes > size {
                self.queued_reply_bytes -= size;
            } else {
                self.queued_reply_bytes = 0;
            }
        }
        Some(block)
    }

    /// Drop the queued output blocks of a pane (`control_discard_pane`).
    pub fn discard_pane(&mut self, pane: u32) {
        let blocks = match self.panes.get_mut(&pane) {
            Some(cp) => std::mem::take(&mut cp.blocks),
            None => return,
        };
        for seq in blocks {
            self.remove_block(seq);
        }
    }

    /// The first block of the queue is a line (not output).
    pub fn first_block_is_line(&self) -> bool {
        self.all_blocks
            .first_key_value()
            .is_some_and(|(_, block)| block.size == 0)
    }

    /// The bufferevent that writes to the client.
    pub fn write_event(&self) -> &BufferEvent {
        match self.write_event.as_ref().or(self.read_event.as_ref()) {
            Some(bev) => bev,
            None => fatalx("control client has no event"),
        }
    }

    /// Write the lines at the front of the queue, in the order of the queue, up to the first
    /// output block (`control_flush_all_blocks`). `name` is the name of the client, for the log.
    pub fn flush_lines(&mut self, name: &[u8]) {
        while self.first_block_is_line() {
            let Some((&seq, _)) = self.all_blocks.first_key_value() else {
                break;
            };
            let Some(block) = self.remove_block(seq) else {
                break;
            };
            let line = block.line.unwrap_or_default();
            log_debug!(
                "{}: {}: flushing line: {}",
                "control_flush_all_blocks",
                _b(name),
                _b(&line)
            );

            self.write_event().write(&line);
            self.write_event().write(b"\n");
        }
    }

    /// Drop the panes with the output queued for them, and the list of the panes that have output to
    /// write. The panes go in the order of their IDs.
    pub fn reset_offsets(&mut self) {
        while let Some(&id) = self.panes.keys().next() {
            self.discard_pane(id);
            self.panes.remove(&id);
        }
        self.pending.clear();
    }

    /// Drop the queued output of all the panes and stop reading commands (`control_discard`).
    pub fn discard(&mut self) {
        let panes: Vec<u32> = self.panes.keys().copied().collect();
        for pane in panes {
            self.discard_pane(pane);
        }
        if let Some(bev) = self.read_event.as_ref() {
            bev.disable(EV_READ);
        }
    }

    /// Drop all the queued blocks of the client, and stop reading and writing
    /// (`control_discard_all`).
    pub fn discard_all(&mut self) {
        self.discard();
        // `discard` took the output blocks out: only lines are left.
        self.all_blocks.clear();
        self.queued_reply_bytes = 0;
        self.write_event().disable(EV_WRITE);
    }

    /// Check the age of the first block of a pane (`control_check_age`). `now` is the time of the
    /// clock of the server in milliseconds, `pause_age` the pause age of a client that has
    /// pause-after (none for a client that has not), and `name` the name of the client, for the log.
    /// None means that the pane is fine: no block, a block that is not older than now, or a block
    /// that is not old enough.
    pub fn check_age(
        &mut self,
        pane: u32,
        now: u64,
        pause_age: Option<u64>,
        name: &[u8],
    ) -> Option<AgeCheck> {
        let first = *self.panes.get(&pane)?.blocks.front()?;
        let block_t = self.all_blocks.get(&first)?.t;
        if block_t >= now {
            return None;
        }

        let age = now - block_t;
        log_debug!(
            "{}: {}: %%{} is {} behind",
            "control_check_age",
            _b(name),
            pane,
            age,
        );

        if let Some(pause_age) = pause_age {
            if age < pause_age {
                return None;
            }
            if let Some(cp) = self.panes.get_mut(&pane) {
                cp.flags |= CONTROL_PANE_PAUSED;
            }
            self.discard_pane(pane);
            Some(AgeCheck::Paused)
        } else {
            if age < CONTROL_MAXIMUM_AGE {
                return None;
            }
            self.discard();
            Some(AgeCheck::Behind)
        }
    }
}

/// Add bytes of the output of a pane to a message. A byte below a space and a backslash are
/// written as a backslash and three octal digits; the other bytes go as they are.
pub fn control_escape_into(message: &mut Vec<u8>, data: &[u8]) {
    for &byte in data {
        if byte < b' ' || byte == b'\\' {
            message.extend_from_slice(format!("\\{byte:03o}").as_bytes());
        } else {
            message.push(byte);
        }
    }
}

/// The first line of the input: its text (it ends at the first NUL, as a C string does) and the
/// number of bytes that it takes with its LF. None while the input has no LF. An empty text means
/// that the client is done.
pub fn control_split_line(input: &[u8]) -> Option<(Vec<u8>, usize)> {
    let end = input.iter().position(|&b| b == b'\n')?;
    Some((until_nul(&input[..end]).to_vec(), end + 1))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn control_split_line_cuts_at_the_lf_and_ends_the_text_at_a_nul() {
        assert_eq!(control_split_line(b""), None);
        assert_eq!(control_split_line(b"abc"), None);
        assert_eq!(control_split_line(b"abc\ndef"), Some((b"abc".to_vec(), 4)));
        assert_eq!(control_split_line(b"\nabc"), Some((vec![], 1)));
        // A line that starts with a NUL has no text: it ends the client, as an empty line does.
        assert_eq!(control_split_line(b"\0abc\n"), Some((vec![], 5)));
        assert_eq!(control_split_line(b"ab\0c\nx"), Some((b"ab".to_vec(), 5)));
        // Only the LF ends a line.
        assert_eq!(control_split_line(b"a\r\n"), Some((b"a\r".to_vec(), 3)));
    }

    /// Split `rounds` random inputs: no input may panic, and the pieces must add up to the input.
    /// The parser is not run here: it reads the global options, which a cargo test does not set
    /// up.
    fn split_random_inputs(rounds: usize) {
        const ALPHABET: &[u8] = b"\n\n\0\r a\\\"';{}$%#-\xff\xc3";
        let mut state = 0x2545_f491_4f6c_dd1du64;
        let mut next = move || {
            state = state
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            (state >> 33) as usize
        };
        for _ in 0..rounds {
            let len = next() % 120;
            let input: Vec<u8> = (0..len)
                .map(|_| ALPHABET[next() % ALPHABET.len()])
                .collect();
            let mut rest = &input[..];
            while let Some((text, used)) = control_split_line(rest) {
                assert!(used >= 1 && used <= rest.len());
                assert_eq!(rest[used - 1], b'\n');
                assert!(!text.contains(&b'\n') && !text.contains(&0));
                assert!(rest.starts_with(&text));
                rest = &rest[used..];
            }
            assert!(!rest.contains(&b'\n'));
        }
    }

    #[test]
    fn splitting_random_input_does_not_panic() {
        split_random_inputs(2_000);
    }

    #[test]
    #[ignore = "long: 300000 random inputs"]
    fn splitting_a_lot_of_random_input_does_not_panic() {
        split_random_inputs(300_000);
    }

    // A byte below a space and a backslash are octal escapes; DEL and the bytes above it are not.
    #[test]
    fn control_escape_into_writes_octal_for_control_bytes_and_backslash() {
        let mut message = b"%output %1 ".to_vec();
        control_escape_into(&mut message, b"a\\b\x01\n\x1f \x7f\xffz");
        assert_eq!(message, b"%output %1 a\\134b\\001\\012\\037 \x7f\xffz");
        let mut all: Vec<u8> = Vec::new();
        control_escape_into(&mut all, &(0..=255).collect::<Vec<u8>>());
        // 33 escapes of 4 bytes (0 to 31, and the backslash), and 223 bytes as they are.
        assert_eq!(all.len(), 32 * 4 + 4 + (256 - 33));
    }

    /// A state with a pane (ID 5) that has a block of 10 bytes queued at the time `t`, and a line
    /// block behind it.
    fn state_with_block(t: u64) -> Box<ControlState> {
        let mut state = ControlState::new();
        let mut cp = ControlPane::new(window_pane_offset { used: 0 });
        let seq = state.push_block(ControlBlock {
            size: 10,
            line: None,
            t,
        });
        cp.blocks.push_back(seq);
        state.panes.insert(5, cp);
        state.push_block(ControlBlock {
            size: 0,
            line: Some(b"%exit".to_vec()),
            t,
        });
        state.queued_reply_bytes = 6;
        state
    }

    #[test]
    fn check_age_finds_nothing_for_no_block_or_a_block_that_is_not_old_enough() {
        let mut state = ControlState::new();
        // No pane, and a pane with no block.
        assert_eq!(state.check_age(5, 1000, None, b"c"), None);
        state
            .panes
            .insert(5, ControlPane::new(window_pane_offset { used: 0 }));
        assert_eq!(state.check_age(5, 1000, None, b"c"), None);

        // A block from the future, or of this time, is no age.
        let mut state = state_with_block(2000);
        assert_eq!(state.check_age(5, 1000, Some(1), b"c"), None);
        assert_eq!(state.check_age(5, 2000, None, b"c"), None);
        // A block under the pause age or the maximum age stays.
        assert_eq!(state.check_age(5, 2500, Some(501), b"c"), None);
        assert_eq!(
            state.check_age(5, 2000 + CONTROL_MAXIMUM_AGE - 1, None, b"c"),
            None
        );
        assert_eq!(state.all_blocks.len(), 2);
        assert_eq!(state.panes[&5].blocks.len(), 1);
        assert_eq!(state.panes[&5].flags, 0);
    }

    #[test]
    fn check_age_pauses_the_pane_of_a_client_with_pause_after() {
        let mut state = state_with_block(2000);
        assert_eq!(
            state.check_age(5, 2500, Some(500), b"c"),
            Some(AgeCheck::Paused)
        );
        assert_eq!(state.panes[&5].flags, CONTROL_PANE_PAUSED);
        assert!(state.panes[&5].blocks.is_empty());
        // The output block is gone, and the line behind it stays.
        assert_eq!(state.all_blocks.len(), 1);
        assert!(state.first_block_is_line());
        assert_eq!(state.queued_reply_bytes, 6);
    }

    #[test]
    fn check_age_ends_a_client_that_is_too_far_behind() {
        let mut state = state_with_block(2000);
        assert_eq!(
            state.check_age(5, 2000 + CONTROL_MAXIMUM_AGE, None, b"c"),
            Some(AgeCheck::Behind)
        );
        // The pane is not paused: the client ends. Its output is gone.
        assert_eq!(state.panes[&5].flags, 0);
        assert!(state.panes[&5].blocks.is_empty());
        assert_eq!(state.all_blocks.len(), 1);
    }

    #[test]
    fn removing_a_line_block_takes_its_bytes_out_of_the_queued_reply_bytes() {
        let mut state = state_with_block(0);
        // 6 bytes: the line of 5 and its end of line.
        let seq = *state.all_blocks.keys().last().unwrap();
        assert!(state.remove_block(seq).is_some());
        assert_eq!(state.queued_reply_bytes, 0);
        // The count does not go below 0.
        let seq = state.push_block(ControlBlock {
            size: 0,
            line: Some(b"abc".to_vec()),
            t: 0,
        });
        state.queued_reply_bytes = 1;
        state.remove_block(seq);
        assert_eq!(state.queued_reply_bytes, 0);
    }

    #[test]
    fn discarding_a_pane_drops_only_its_output_blocks_from_the_queue() {
        let mut state = state_with_block(0);
        state.discard_pane(5);
        assert!(state.panes[&5].blocks.is_empty());
        assert_eq!(state.all_blocks.len(), 1);
        // A pane that is not there is left alone.
        state.discard_pane(9);
        assert_eq!(state.all_blocks.len(), 1);
    }
}
