// Copyright (c) 2007 Nicholas Marriott <nicholas.marriott@gmail.com>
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

//! Based on the description by Paul Williams at:
//!
//! <https://vt100.net/emu/dec_ansi_parser>
//!
//! With the following changes:
//!
//! - 7-bit only.
//!
//! - Support for UTF-8.
//!
//! - OSC (but not APC) may be terminated by \007 as well as ST.
//!
//! - A state for APC similar to OSC. Some terminals appear to use this to set
//!   the title.
//!
//! - A state for the screen \033k...\033\\ sequence to rename a window. This is
//!   pretty stupid but not supporting it is more trouble than it is worth.
//!
//! - Special handling for ESC inside a DCS to allow arbitrary byte sequences to
//!   be passed to the underlying terminals.
//!
//! The unsafe code of the file is in the items with `expect(unsafe_code)`: the handlers that
//! write to the screen (the screen write functions take raw pointers), the code that reads a pane
//! and its window by pointer, and the C-shaped types of the parser.
#![deny(unsafe_code)]

use std::sync::atomic::{AtomicUsize, Ordering};

use crate::compat::b64::{b64_ntop, b64_pton};
use crate::options_::{
    options_get_number_, options_get_only, options_remove_or_default, options_set_number,
};
use crate::*;

/// Type of request to client.
#[repr(i32)]
#[derive(Copy, Clone, Eq, PartialEq)]
pub enum input_request_type {
    INPUT_REQUEST_PALETTE,
    INPUT_REQUEST_CLIPBOARD,
    INPUT_REQUEST_QUEUE,
}

/// Palette request reply data.
pub struct input_request_palette_data {
    pub idx: i32,
    pub c: i32,
}

/// Clipboard request reply data.
pub struct input_request_clipboard_data {
    pub buf: *mut u8,
    pub len: usize,
    pub clip: u8,
}

/// Request sent by a pane. It is in the table of requests (see `ServerState.requests`), in the list
/// of its parser and, if a client is asked, in the list of that client.
pub struct input_request {
    /// The client that is asked (none for a reply that waits).
    c: Option<ClientId>,
    /// What owns the parser that holds the request.
    owner: InputOwner,

    type_: input_request_type,
    idx: i32,
    t: u64,
    /// The terminator of the query of the pane, used for the reply.
    end: input_end_type,
    /// A reply that waits for the requests before it (type `INPUT_REQUEST_QUEUE`).
    data: Option<Vec<u8>>,
}
const INPUT_REQUEST_TIMEOUT: u64 = 500;

// Input parser cell.
#[repr(C)]
#[derive(Clone, Copy)]
struct input_cell {
    cell: grid_cell,
    set: i32,
    g0set: i32, // 1 if ACS
    g1set: i32, // 1 if ACS
}

/// Input parser argument.
#[derive(Debug, PartialEq)]
enum InputParam {
    /// An empty field, as in the first one of `CSI ;5 H`.
    Missing,
    Number(i32),
    /// A field with colons, as in `38:2::1:2:3` (the bytes, without a NUL).
    String(Vec<u8>),
}

/// The most parameters that a sequence can have.
const INPUT_PARAMS: usize = 24;

const INPUT_BUF_START: usize = 32;
pub const INPUT_BUF_DEFAULT_SIZE: usize = 1048576;

/// Maximum of bytes allowed to read in a single input.
static INPUT_BUFFER_SIZE: AtomicUsize = AtomicUsize::new(INPUT_BUF_DEFAULT_SIZE);

bitflags::bitflags! {
    #[repr(C)]
    pub struct input_flags : i32 {
        const INPUT_DISCARD = 0x1;
        const INPUT_LAST = 0x2;
    }
}

#[repr(i32)]
#[derive(Copy, Clone, Eq, PartialEq)]
enum input_end_type {
    INPUT_END_ST,
    INPUT_END_BEL,
}

/// What owns a parser. The timers of the parser carry the ID, and look the owner up when they
/// fire.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InputOwner {
    Pane(PaneId),
    Popup(PopupId),
    /// The view mode of a pane (an entry of the modes).
    Copy(ModeId),
}

/// Input parser context.
#[repr(C)]
pub struct input_ctx {
    wp: *mut window_pane,
    /// The write context of the parse that runs (none until the first parse starts it). A parse
    /// starts it again at its start, so it never outlives the screen of the parse.
    ctx: Option<screen_write_ctx<'static>>,
    palette: *mut colour_palette,
    c: *mut client,

    cell: input_cell,

    old_cell: input_cell,
    old_cx: u32,
    old_cy: u32,
    old_mode: mode_flag,

    interm_buf: [u8; 4],
    interm_len: usize,

    param_buf: [u8; 64],
    param_len: usize,

    /// The string that a DCS, OSC, APC or rename sequence collects, and a NUL after it (the
    /// handlers read it as a C string). It is never empty: it has at least the NUL.
    input_buf: Vec<u8>,
    /// The size that C allocates for the string: 32 bytes, doubled up to the limit of
    /// `input-buffer-size`. It sets when the string is too long; the vector grows by itself.
    input_space: usize,
    input_end: input_end_type,

    param_list: [InputParam; INPUT_PARAMS],
    param_list_len: u32,

    utf8data: utf8_data,
    utf8started: i32,

    ch: i32,
    last: utf8_data,

    flags: input_flags,

    state: &'static input_state,

    /// What owns the parser: the timers carry its ID.
    owner: InputOwner,
    ground_timer: Timer,

    /// The requests of the parser, the oldest first.
    requests: Vec<RequestId>,
    request_timer: Timer,

    /// All input received since we were last in the ground state. Sent to control clients on connection.
    since_ground: Vec<u8>,
}

impl input_ctx {
    /// The number of bytes in the collected string.
    fn input_len(&self) -> usize {
        self.input_buf.len().saturating_sub(1)
    }

    /// The write context of the parse that runs (adapter for the screen write functions). It is
    /// null if no parse has started one. The pointer stays valid until the next start of a context.
    fn sctx(&mut self) -> *mut screen_write_ctx<'static> {
        self.ctx.as_mut().map_or(null_mut(), std::ptr::from_mut)
    }

    /// The screen of the write context of the parse (null if no parse has started one).
    fn sscreen(&self) -> *mut screen {
        self.ctx.as_ref().map_or(null_mut(), |ctx| ctx.s)
    }
}

// Command table entry.
#[repr(C)]
struct input_table_entry {
    ch: i32,
    interm: SyncCharPtr,
    type_: i32,
}

impl input_table_entry {
    const fn new_csi(ch: char, interm: &'static CStr, type_: input_csi_type) -> Self {
        Self {
            ch: ch as i32,
            interm: SyncCharPtr::new(interm),
            type_: type_ as i32,
        }
    }
    const fn new_esc(ch: char, interm: &'static CStr, type_: input_esc_type) -> Self {
        Self {
            ch: ch as i32,
            interm: SyncCharPtr::new(interm),
            type_: type_ as i32,
        }
    }
}

// Escape commands.
#[derive(num_enum::TryFromPrimitive)]
#[repr(i32)]
enum input_esc_type {
    INPUT_ESC_DECALN,
    INPUT_ESC_DECKPAM,
    INPUT_ESC_DECKPNM,
    INPUT_ESC_DECRC,
    INPUT_ESC_DECSC,
    INPUT_ESC_HTS,
    INPUT_ESC_IND,
    INPUT_ESC_NEL,
    INPUT_ESC_RI,
    INPUT_ESC_RIS,
    INPUT_ESC_SCSG0_OFF,
    INPUT_ESC_SCSG0_ON,
    INPUT_ESC_SCSG1_OFF,
    INPUT_ESC_SCSG1_ON,
    INPUT_ESC_ST,
}

/// Escape command table.
static INPUT_ESC_TABLE: [input_table_entry; 15] = [
    input_table_entry::new_esc('0', c"(", input_esc_type::INPUT_ESC_SCSG0_ON),
    input_table_entry::new_esc('0', c")", input_esc_type::INPUT_ESC_SCSG1_ON),
    input_table_entry::new_esc('7', c"", input_esc_type::INPUT_ESC_DECSC),
    input_table_entry::new_esc('8', c"", input_esc_type::INPUT_ESC_DECRC),
    input_table_entry::new_esc('8', c"#", input_esc_type::INPUT_ESC_DECALN),
    input_table_entry::new_esc('=', c"", input_esc_type::INPUT_ESC_DECKPAM),
    input_table_entry::new_esc('>', c"", input_esc_type::INPUT_ESC_DECKPNM),
    input_table_entry::new_esc('B', c"(", input_esc_type::INPUT_ESC_SCSG0_OFF),
    input_table_entry::new_esc('B', c")", input_esc_type::INPUT_ESC_SCSG1_OFF),
    input_table_entry::new_esc('D', c"", input_esc_type::INPUT_ESC_IND),
    input_table_entry::new_esc('E', c"", input_esc_type::INPUT_ESC_NEL),
    input_table_entry::new_esc('H', c"", input_esc_type::INPUT_ESC_HTS),
    input_table_entry::new_esc('M', c"", input_esc_type::INPUT_ESC_RI),
    input_table_entry::new_esc('\\', c"", input_esc_type::INPUT_ESC_ST),
    input_table_entry::new_esc('c', c"", input_esc_type::INPUT_ESC_RIS),
];

/// Control (CSI) commands.
#[derive(num_enum::TryFromPrimitive)]
#[repr(i32)]
enum input_csi_type {
    INPUT_CSI_CBT,
    INPUT_CSI_CNL,
    INPUT_CSI_CPL,
    INPUT_CSI_CUB,
    INPUT_CSI_CUD,
    INPUT_CSI_CUF,
    INPUT_CSI_CUP,
    INPUT_CSI_CUU,
    INPUT_CSI_DA,
    INPUT_CSI_DA_TWO,
    INPUT_CSI_DCH,
    INPUT_CSI_DECSCUSR,
    INPUT_CSI_DECSTBM,
    INPUT_CSI_DL,
    INPUT_CSI_DSR,
    INPUT_CSI_DSR_PRIVATE,
    INPUT_CSI_ECH,
    INPUT_CSI_ED,
    INPUT_CSI_EL,
    INPUT_CSI_HPA,
    INPUT_CSI_ICH,
    INPUT_CSI_IL,
    INPUT_CSI_MODOFF,
    INPUT_CSI_MODSET,
    INPUT_CSI_QUERY,
    INPUT_CSI_QUERY_PRIVATE,
    INPUT_CSI_RCP,
    INPUT_CSI_REP,
    INPUT_CSI_RM,
    INPUT_CSI_RM_PRIVATE,
    INPUT_CSI_SCP,
    INPUT_CSI_SD,
    INPUT_CSI_SGR,
    INPUT_CSI_SM,
    INPUT_CSI_SM_PRIVATE,
    INPUT_CSI_SM_GRAPHICS,
    INPUT_CSI_SU,
    INPUT_CSI_TBC,
    INPUT_CSI_VPA,
    INPUT_CSI_WINOPS,
    INPUT_CSI_XDA,
}

/// control (csi) command table.
static INPUT_CSI_TABLE: [input_table_entry; 43] = [
    input_table_entry::new_csi('@', c"", input_csi_type::INPUT_CSI_ICH),
    input_table_entry::new_csi('A', c"", input_csi_type::INPUT_CSI_CUU),
    input_table_entry::new_csi('B', c"", input_csi_type::INPUT_CSI_CUD),
    input_table_entry::new_csi('C', c"", input_csi_type::INPUT_CSI_CUF),
    input_table_entry::new_csi('D', c"", input_csi_type::INPUT_CSI_CUB),
    input_table_entry::new_csi('E', c"", input_csi_type::INPUT_CSI_CNL),
    input_table_entry::new_csi('F', c"", input_csi_type::INPUT_CSI_CPL),
    input_table_entry::new_csi('G', c"", input_csi_type::INPUT_CSI_HPA),
    input_table_entry::new_csi('H', c"", input_csi_type::INPUT_CSI_CUP),
    input_table_entry::new_csi('J', c"", input_csi_type::INPUT_CSI_ED),
    input_table_entry::new_csi('K', c"", input_csi_type::INPUT_CSI_EL),
    input_table_entry::new_csi('L', c"", input_csi_type::INPUT_CSI_IL),
    input_table_entry::new_csi('M', c"", input_csi_type::INPUT_CSI_DL),
    input_table_entry::new_csi('P', c"", input_csi_type::INPUT_CSI_DCH),
    input_table_entry::new_csi('S', c"", input_csi_type::INPUT_CSI_SU),
    input_table_entry::new_csi('S', c"?", input_csi_type::INPUT_CSI_SM_GRAPHICS),
    input_table_entry::new_csi('T', c"", input_csi_type::INPUT_CSI_SD),
    input_table_entry::new_csi('X', c"", input_csi_type::INPUT_CSI_ECH),
    input_table_entry::new_csi('Z', c"", input_csi_type::INPUT_CSI_CBT),
    input_table_entry::new_csi('`', c"", input_csi_type::INPUT_CSI_HPA),
    input_table_entry::new_csi('b', c"", input_csi_type::INPUT_CSI_REP),
    input_table_entry::new_csi('c', c"", input_csi_type::INPUT_CSI_DA),
    input_table_entry::new_csi('c', c">", input_csi_type::INPUT_CSI_DA_TWO),
    input_table_entry::new_csi('d', c"", input_csi_type::INPUT_CSI_VPA),
    input_table_entry::new_csi('f', c"", input_csi_type::INPUT_CSI_CUP),
    input_table_entry::new_csi('g', c"", input_csi_type::INPUT_CSI_TBC),
    input_table_entry::new_csi('h', c"", input_csi_type::INPUT_CSI_SM),
    input_table_entry::new_csi('h', c"?", input_csi_type::INPUT_CSI_SM_PRIVATE),
    input_table_entry::new_csi('l', c"", input_csi_type::INPUT_CSI_RM),
    input_table_entry::new_csi('l', c"?", input_csi_type::INPUT_CSI_RM_PRIVATE),
    input_table_entry::new_csi('m', c"", input_csi_type::INPUT_CSI_SGR),
    input_table_entry::new_csi('m', c">", input_csi_type::INPUT_CSI_MODSET),
    input_table_entry::new_csi('n', c"", input_csi_type::INPUT_CSI_DSR),
    input_table_entry::new_csi('n', c">", input_csi_type::INPUT_CSI_MODOFF),
    input_table_entry::new_csi('n', c"?", input_csi_type::INPUT_CSI_DSR_PRIVATE),
    input_table_entry::new_csi('p', c"$", input_csi_type::INPUT_CSI_QUERY),
    input_table_entry::new_csi('p', c"?$", input_csi_type::INPUT_CSI_QUERY_PRIVATE),
    input_table_entry::new_csi('q', c" ", input_csi_type::INPUT_CSI_DECSCUSR),
    input_table_entry::new_csi('q', c">", input_csi_type::INPUT_CSI_XDA),
    input_table_entry::new_csi('r', c"", input_csi_type::INPUT_CSI_DECSTBM),
    input_table_entry::new_csi('s', c"", input_csi_type::INPUT_CSI_SCP),
    input_table_entry::new_csi('t', c"", input_csi_type::INPUT_CSI_WINOPS),
    input_table_entry::new_csi('u', c"", input_csi_type::INPUT_CSI_RCP),
];

/// Input transition.
#[repr(C)]
#[derive(Copy, Clone)]
pub struct input_transition {
    first: i32,
    last: i32,

    handler: Option<unsafe fn(&mut input_ctx) -> i32>,
    handler_is_input_print: bool,
    state: Option<&'static input_state>,
}
impl input_transition {
    const fn new(
        first: i32,
        last: i32,
        handler: Option<unsafe fn(&mut input_ctx) -> i32>,
        state: Option<&'static input_state>,
    ) -> Self {
        Self {
            first,
            last,
            handler,
            handler_is_input_print: false,
            state,
        }
    }

    const fn new_input_print(first: i32, last: i32, state: Option<&'static input_state>) -> Self {
        Self {
            first,
            last,
            handler: Some(input_print),
            handler_is_input_print: true,
            state,
        }
    }
}

// Input state.
#[repr(C)]
pub struct input_state {
    name: SyncCharPtr,
    enter: Option<unsafe fn(&mut input_ctx)>,
    exit: Option<unsafe fn(&mut input_ctx)>,
    transitions: Option<&'static [input_transition]>,
}

impl input_state {
    const fn new(
        name: &'static CStr,
        enter: Option<unsafe fn(&mut input_ctx)>,
        exit: Option<unsafe fn(&mut input_ctx)>,
        transitions: Option<&'static [input_transition]>,
    ) -> Self {
        Self {
            name: SyncCharPtr::new(name),
            enter,
            exit,
            transitions,
        }
    }
}

// State transitions available from all states.
// defined as a macro to break type checking cycle
macro_rules! INPUT_STATE_ANYWHERE {
    () => {
        [
            input_transition::new(
                0x18,
                0x18,
                Some(input_c0_dispatch),
                Some(&INPUT_STATE_GROUND),
            ),
            input_transition::new(
                0x1a,
                0x1a,
                Some(input_c0_dispatch),
                Some(&INPUT_STATE_GROUND),
            ),
            input_transition::new(0x1b, 0x1b, None, Some(&INPUT_STATE_ESC_ENTER)),
        ]
    };
}

pub static INPUT_STATE_GROUND: input_state = input_state::new(
    c"ground",
    Some(input_ground),
    None,
    Some(&INPUT_STATE_GROUND_TABLE),
);

pub static INPUT_STATE_ESC_ENTER: input_state = input_state::new(
    c"esc_enter",
    Some(input_clear),
    None,
    Some(&INPUT_STATE_ESC_ENTER_TABLE),
);

pub static INPUT_STATE_ESC_INTERMEDIATE: input_state = input_state::new(
    c"esc_intermediate",
    None,
    None,
    Some(&INPUT_STATE_ESC_INTERMEDIATE_TABLE),
);

pub static INPUT_STATE_CSI_ENTER: input_state = input_state::new(
    c"csi_enter",
    Some(input_clear),
    None,
    Some(&INPUT_STATE_CSI_ENTER_TABLE),
);

pub static INPUT_STATE_CSI_PARAMETER: input_state = input_state::new(
    c"csi_parameter",
    None,
    None,
    Some(&INPUT_STATE_CSI_PARAMETER_TABLE),
);

pub static INPUT_STATE_CSI_INTERMEDIATE: input_state = input_state::new(
    c"csi_intermediate",
    None,
    None,
    Some(&INPUT_STATE_CSI_INTERMEDIATE_TABLE),
);

pub static INPUT_STATE_CSI_IGNORE: input_state = input_state::new(
    c"csi_ignore",
    None,
    None,
    Some(&INPUT_STATE_CSI_IGNORE_TABLE),
);

pub static INPUT_STATE_DCS_ENTER: input_state = input_state::new(
    c"dcs_enter",
    Some(input_enter_dcs),
    None,
    Some(&INPUT_STATE_DCS_ENTER_TABLE),
);

pub static INPUT_STATE_DCS_PARAMETER: input_state = input_state::new(
    c"dcs_parameter",
    None,
    None,
    Some(&INPUT_STATE_DCS_PARAMETER_TABLE),
);

pub static INPUT_STATE_DCS_INTERMEDIATE: input_state = input_state::new(
    c"dcs_intermediate",
    None,
    None,
    Some(&INPUT_STATE_DCS_INTERMEDIATE_TABLE),
);

pub static INPUT_STATE_DCS_HANDLER: input_state = input_state::new(
    c"dcs_handler",
    None,
    None,
    Some(&INPUT_STATE_DCS_HANDLER_TABLE),
);

pub static INPUT_STATE_DCS_ESCAPE: input_state = input_state::new(
    c"dcs_escape",
    None,
    None,
    Some(&INPUT_STATE_DCS_ESCAPE_TABLE),
);

pub static INPUT_STATE_DCS_IGNORE: input_state = input_state::new(
    c"dcs_ignore",
    None,
    None,
    Some(&INPUT_STATE_DCS_IGNORE_TABLE),
);

pub static INPUT_STATE_OSC_STRING: input_state = input_state::new(
    c"osc_string",
    Some(input_enter_osc),
    Some(input_exit_osc),
    Some(&INPUT_STATE_OSC_STRING_TABLE),
);

pub static INPUT_STATE_APC_STRING: input_state = input_state::new(
    c"apc_string",
    Some(input_enter_apc),
    Some(input_exit_apc),
    Some(&INPUT_STATE_APC_STRING_TABLE),
);

pub static INPUT_STATE_RENAME_STRING: input_state = input_state::new(
    c"rename_string",
    Some(input_enter_rename),
    Some(input_exit_rename),
    Some(&INPUT_STATE_RENAME_STRING_TABLE),
);

pub static INPUT_STATE_CONSUME_ST: input_state = input_state::new(
    c"consume_st",
    Some(input_enter_rename),
    None,
    // rename also waits for ST
    Some(&INPUT_STATE_CONSUME_ST_TABLE),
);

static INPUT_STATE_GROUND_TABLE: [input_transition; 9] = concat_array(
    INPUT_STATE_ANYWHERE!(),
    [
        input_transition::new(0x00, 0x17, Some(input_c0_dispatch), None),
        input_transition::new(0x19, 0x19, Some(input_c0_dispatch), None),
        input_transition::new(0x1c, 0x1f, Some(input_c0_dispatch), None),
        input_transition::new_input_print(0x20, 0x7e, None),
        input_transition::new(0x7f, 0x7f, None, None),
        input_transition::new(0x80, 0xff, Some(input_top_bit_set), None),
    ],
);

static INPUT_STATE_ESC_ENTER_TABLE: [input_transition; 22] = concat_array(
    INPUT_STATE_ANYWHERE!(),
    [
        input_transition::new(0x00, 0x17, Some(input_c0_dispatch), None),
        input_transition::new(0x19, 0x19, Some(input_c0_dispatch), None),
        input_transition::new(0x1c, 0x1f, Some(input_c0_dispatch), None),
        input_transition::new(
            0x20,
            0x2f,
            Some(input_intermediate),
            Some(&INPUT_STATE_ESC_INTERMEDIATE),
        ),
        input_transition::new(
            0x30,
            0x4f,
            Some(input_esc_dispatch),
            Some(&INPUT_STATE_GROUND),
        ),
        input_transition::new(0x50, 0x50, None, Some(&INPUT_STATE_DCS_ENTER)),
        input_transition::new(
            0x51,
            0x57,
            Some(input_esc_dispatch),
            Some(&INPUT_STATE_GROUND),
        ),
        input_transition::new(0x58, 0x58, None, Some(&INPUT_STATE_CONSUME_ST)),
        input_transition::new(
            0x59,
            0x59,
            Some(input_esc_dispatch),
            Some(&INPUT_STATE_GROUND),
        ),
        input_transition::new(
            0x5a,
            0x5a,
            Some(input_esc_dispatch),
            Some(&INPUT_STATE_GROUND),
        ),
        input_transition::new(0x5b, 0x5b, None, Some(&INPUT_STATE_CSI_ENTER)),
        input_transition::new(
            0x5c,
            0x5c,
            Some(input_esc_dispatch),
            Some(&INPUT_STATE_GROUND),
        ),
        input_transition::new(0x5d, 0x5d, None, Some(&INPUT_STATE_OSC_STRING)),
        input_transition::new(0x5e, 0x5e, None, Some(&INPUT_STATE_CONSUME_ST)),
        input_transition::new(0x5f, 0x5f, None, Some(&INPUT_STATE_APC_STRING)),
        input_transition::new(
            0x60,
            0x6a,
            Some(input_esc_dispatch),
            Some(&INPUT_STATE_GROUND),
        ),
        input_transition::new(0x6b, 0x6b, None, Some(&INPUT_STATE_RENAME_STRING)),
        input_transition::new(
            0x6c,
            0x7e,
            Some(input_esc_dispatch),
            Some(&INPUT_STATE_GROUND),
        ),
        input_transition::new(0x7f, 0xff, None, None),
    ],
);

static INPUT_STATE_ESC_INTERMEDIATE_TABLE: [input_transition; 9] = concat_array(
    INPUT_STATE_ANYWHERE!(),
    [
        input_transition::new(0x00, 0x17, Some(input_c0_dispatch), None),
        input_transition::new(0x19, 0x19, Some(input_c0_dispatch), None),
        input_transition::new(0x1c, 0x1f, Some(input_c0_dispatch), None),
        input_transition::new(0x20, 0x2f, Some(input_intermediate), None),
        input_transition::new(
            0x30,
            0x7e,
            Some(input_esc_dispatch),
            Some(&INPUT_STATE_GROUND),
        ),
        input_transition::new(0x7f, 0xff, None, None),
    ],
);

static INPUT_STATE_CSI_ENTER_TABLE: [input_transition; 13] = concat_array(
    INPUT_STATE_ANYWHERE!(),
    [
        input_transition::new(0x00, 0x17, Some(input_c0_dispatch), None),
        input_transition::new(0x19, 0x19, Some(input_c0_dispatch), None),
        input_transition::new(0x1c, 0x1f, Some(input_c0_dispatch), None),
        input_transition::new(
            0x20,
            0x2f,
            Some(input_intermediate),
            Some(&INPUT_STATE_CSI_INTERMEDIATE),
        ),
        input_transition::new(
            0x30,
            0x39,
            Some(input_parameter),
            Some(&INPUT_STATE_CSI_PARAMETER),
        ),
        input_transition::new(
            0x3a,
            0x3a,
            Some(input_parameter),
            Some(&INPUT_STATE_CSI_PARAMETER),
        ),
        input_transition::new(
            0x3b,
            0x3b,
            Some(input_parameter),
            Some(&INPUT_STATE_CSI_PARAMETER),
        ),
        input_transition::new(
            0x3c,
            0x3f,
            Some(input_intermediate),
            Some(&INPUT_STATE_CSI_PARAMETER),
        ),
        input_transition::new(
            0x40,
            0x7e,
            Some(input_csi_dispatch),
            Some(&INPUT_STATE_GROUND),
        ),
        input_transition::new(0x7f, 0xff, None, None),
    ],
);

static INPUT_STATE_CSI_PARAMETER_TABLE: [input_transition; 13] = concat_array(
    INPUT_STATE_ANYWHERE!(),
    [
        input_transition::new(0x00, 0x17, Some(input_c0_dispatch), None),
        input_transition::new(0x19, 0x19, Some(input_c0_dispatch), None),
        input_transition::new(0x1c, 0x1f, Some(input_c0_dispatch), None),
        input_transition::new(
            0x20,
            0x2f,
            Some(input_intermediate),
            Some(&INPUT_STATE_CSI_INTERMEDIATE),
        ),
        input_transition::new(0x30, 0x39, Some(input_parameter), None),
        input_transition::new(0x3a, 0x3a, Some(input_parameter), None),
        input_transition::new(0x3b, 0x3b, Some(input_parameter), None),
        input_transition::new(0x3c, 0x3f, None, Some(&INPUT_STATE_CSI_IGNORE)),
        input_transition::new(
            0x40,
            0x7e,
            Some(input_csi_dispatch),
            Some(&INPUT_STATE_GROUND),
        ),
        input_transition::new(0x7f, 0xff, None, None),
    ],
);

static INPUT_STATE_CSI_INTERMEDIATE_TABLE: [input_transition; 10] = concat_array(
    INPUT_STATE_ANYWHERE!(),
    [
        input_transition::new(0x00, 0x17, Some(input_c0_dispatch), None),
        input_transition::new(0x19, 0x19, Some(input_c0_dispatch), None),
        input_transition::new(0x1c, 0x1f, Some(input_c0_dispatch), None),
        input_transition::new(0x20, 0x2f, Some(input_intermediate), None),
        input_transition::new(0x30, 0x3f, None, Some(&INPUT_STATE_CSI_IGNORE)),
        input_transition::new(
            0x40,
            0x7e,
            Some(input_csi_dispatch),
            Some(&INPUT_STATE_GROUND),
        ),
        input_transition::new(0x7f, 0xff, None, None),
    ],
);

static INPUT_STATE_CSI_IGNORE_TABLE: [input_transition; 9] = concat_array(
    INPUT_STATE_ANYWHERE!(),
    [
        input_transition::new(0x00, 0x17, Some(input_c0_dispatch), None),
        input_transition::new(0x19, 0x19, Some(input_c0_dispatch), None),
        input_transition::new(0x1c, 0x1f, Some(input_c0_dispatch), None),
        input_transition::new(0x20, 0x3f, None, None),
        input_transition::new(0x40, 0x7e, None, Some(&INPUT_STATE_GROUND)),
        input_transition::new(0x7f, 0xff, None, None),
    ],
);

static INPUT_STATE_DCS_ENTER_TABLE: [input_transition; 13] = concat_array(
    INPUT_STATE_ANYWHERE!(),
    [
        input_transition::new(0x00, 0x17, None, None),
        input_transition::new(0x19, 0x19, None, None),
        input_transition::new(0x1c, 0x1f, None, None),
        input_transition::new(
            0x20,
            0x2f,
            Some(input_intermediate),
            Some(&INPUT_STATE_DCS_INTERMEDIATE),
        ),
        input_transition::new(
            0x30,
            0x39,
            Some(input_parameter),
            Some(&INPUT_STATE_DCS_PARAMETER),
        ),
        input_transition::new(0x3a, 0x3a, None, Some(&INPUT_STATE_DCS_IGNORE)),
        input_transition::new(
            0x3b,
            0x3b,
            Some(input_parameter),
            Some(&INPUT_STATE_DCS_PARAMETER),
        ),
        input_transition::new(
            0x3c,
            0x3f,
            Some(input_intermediate),
            Some(&INPUT_STATE_DCS_PARAMETER),
        ),
        input_transition::new(
            0x40,
            0x7e,
            Some(input_input),
            Some(&INPUT_STATE_DCS_HANDLER),
        ),
        input_transition::new(0x7f, 0xff, None, None),
    ],
);

static INPUT_STATE_DCS_PARAMETER_TABLE: [input_transition; 13] = concat_array(
    INPUT_STATE_ANYWHERE!(),
    [
        input_transition::new(0x00, 0x17, None, None),
        input_transition::new(0x19, 0x19, None, None),
        input_transition::new(0x1c, 0x1f, None, None),
        input_transition::new(
            0x20,
            0x2f,
            Some(input_intermediate),
            Some(&INPUT_STATE_DCS_INTERMEDIATE),
        ),
        input_transition::new(0x30, 0x39, Some(input_parameter), None),
        input_transition::new(0x3a, 0x3a, None, Some(&INPUT_STATE_DCS_IGNORE)),
        input_transition::new(0x3b, 0x3b, Some(input_parameter), None),
        input_transition::new(0x3c, 0x3f, None, Some(&INPUT_STATE_DCS_IGNORE)),
        input_transition::new(
            0x40,
            0x7e,
            Some(input_input),
            Some(&INPUT_STATE_DCS_HANDLER),
        ),
        input_transition::new(0x7f, 0xff, None, None),
    ],
);

static INPUT_STATE_DCS_INTERMEDIATE_TABLE: [input_transition; 10] = concat_array(
    INPUT_STATE_ANYWHERE!(),
    [
        input_transition::new(0x00, 0x17, None, None),
        input_transition::new(0x19, 0x19, None, None),
        input_transition::new(0x1c, 0x1f, None, None),
        input_transition::new(0x20, 0x2f, Some(input_intermediate), None),
        input_transition::new(0x30, 0x3f, None, Some(&INPUT_STATE_DCS_IGNORE)),
        input_transition::new(
            0x40,
            0x7e,
            Some(input_input),
            Some(&INPUT_STATE_DCS_HANDLER),
        ),
        input_transition::new(0x7f, 0xff, None, None),
    ],
);

static INPUT_STATE_DCS_HANDLER_TABLE: [input_transition; 3] = [
    // No INPUT_STATE_ANYWHERE
    input_transition::new(0x00, 0x1a, Some(input_input), None),
    input_transition::new(0x1b, 0x1b, None, Some(&INPUT_STATE_DCS_ESCAPE)),
    input_transition::new(0x1c, 0xff, Some(input_input), None),
];

static INPUT_STATE_DCS_ESCAPE_TABLE: [input_transition; 3] = [
    // No INPUT_STATE_ANYWHERE
    input_transition::new(
        0x00,
        0x5b,
        Some(input_input),
        Some(&INPUT_STATE_DCS_HANDLER),
    ),
    input_transition::new(
        0x5c,
        0x5c,
        Some(input_dcs_dispatch),
        Some(&INPUT_STATE_GROUND),
    ),
    input_transition::new(
        0x5d,
        0xff,
        Some(input_input),
        Some(&INPUT_STATE_DCS_HANDLER),
    ),
];

static INPUT_STATE_DCS_IGNORE_TABLE: [input_transition; 7] = concat_array(
    INPUT_STATE_ANYWHERE!(),
    [
        input_transition::new(0x00, 0x17, None, None),
        input_transition::new(0x19, 0x19, None, None),
        input_transition::new(0x1c, 0x1f, None, None),
        input_transition::new(0x20, 0xff, None, None),
    ],
);

static INPUT_STATE_OSC_STRING_TABLE: [input_transition; 9] = concat_array(
    INPUT_STATE_ANYWHERE!(),
    [
        input_transition::new(0x00, 0x06, None, None),
        input_transition::new(0x07, 0x07, Some(input_end_bel), Some(&INPUT_STATE_GROUND)),
        input_transition::new(0x08, 0x17, None, None),
        input_transition::new(0x19, 0x19, None, None),
        input_transition::new(0x1c, 0x1f, None, None),
        input_transition::new(0x20, 0xff, Some(input_input), None),
    ],
);

static INPUT_STATE_APC_STRING_TABLE: [input_transition; 7] = concat_array(
    INPUT_STATE_ANYWHERE!(),
    [
        input_transition::new(0x00, 0x17, None, None),
        input_transition::new(0x19, 0x19, None, None),
        input_transition::new(0x1c, 0x1f, None, None),
        input_transition::new(0x20, 0xff, Some(input_input), None),
    ],
);

static INPUT_STATE_RENAME_STRING_TABLE: [input_transition; 7] = concat_array(
    INPUT_STATE_ANYWHERE!(),
    [
        input_transition::new(0x00, 0x17, None, None),
        input_transition::new(0x19, 0x19, None, None),
        input_transition::new(0x1c, 0x1f, None, None),
        input_transition::new(0x20, 0xff, Some(input_input), None),
    ],
);

static INPUT_STATE_CONSUME_ST_TABLE: [input_transition; 7] = concat_array(
    INPUT_STATE_ANYWHERE!(),
    [
        input_transition::new(0x00, 0x17, None, None),
        input_transition::new(0x19, 0x19, None, None),
        input_transition::new(0x1c, 0x1f, None, None),
        input_transition::new(0x20, 0xff, None, None),
    ],
);

#[expect(unsafe_code)]
fn input_table_compare(ictx: &input_ctx, entry: &input_table_entry) -> std::cmp::Ordering {
    ictx.ch.cmp(&entry.ch).then_with(|| {
        // SAFETY: the buffer of the intermediates has a NUL after its bytes (the collector keeps
        // one), and the entry is a C string.
        i32_to_ordering(unsafe {
            libc::strcmp(
                (&raw const ictx.interm_buf).cast(),
                entry.interm.as_ptr().cast(),
            )
        })
    })
}

/// Stop UTF-8 and enter an invalid character.
#[expect(unsafe_code)]
unsafe fn input_stop_utf8(ictx: &mut input_ctx) {
    static REPLACEMENT_CHARACTER: utf8_data = utf8_data::new(*b"\xef\xbf\xbd", 3, 3, 1);

    unsafe {
        let sctx = ictx.sctx();

        if ictx.utf8started != 0 {
            utf8_copy(&mut ictx.cell.cell.data, &REPLACEMENT_CHARACTER);
            screen_write_collect_add(sctx, &raw mut ictx.cell.cell);
        }
        ictx.utf8started = 0;
    }
}

/// Timer
///
/// if this expires then have been waiting for a terminator for too long, so reset to ground.
#[expect(unsafe_code)]
fn input_ground_timer_callback(ictx: Option<*mut input_ctx>) {
    // The owner is gone if the parser is: the timer goes with the parser, so this is only a check.
    let Some(ptr) = ictx else {
        return;
    };
    // SAFETY: the owner holds the parser and keeps it where it is. The loop calls a timer with no
    // scope of a table open.
    unsafe {
        let ictx = &mut *ptr;
        log_debug!(
            "{}: {} expired",
            "input_ground_timer_callback",
            _s(ictx.state.name.as_ptr())
        );
        input_reset(ictx, 0);
    }
}

/// The parser of a pane, a popup or a view mode. The timer of each kind of owner has its own small
/// callback, which gets the ID of the owner.
extern "C-unwind" fn input_ground_timer_pane(_fd: c_int, _events: c_short, arg: *mut c_void) {
    input_ground_timer_callback(input_of_pane(id_from_bits(arg)));
}

extern "C-unwind" fn input_ground_timer_popup(_fd: c_int, _events: c_short, arg: *mut c_void) {
    input_ground_timer_callback(input_of_popup(id_from_bits(arg)));
}

extern "C-unwind" fn input_ground_timer_copy(_fd: c_int, _events: c_short, arg: *mut c_void) {
    input_ground_timer_callback(window_copy_input_ptr(id_from_bits(arg)));
}

/// The parser of a pane, if the pane has one (the pane holds it at the same address).
fn input_of_pane(id: PaneId) -> Option<*mut input_ctx> {
    with_state(|st| {
        st.panes.with_mut_any(id, |p| {
            p.ictx.as_deref_mut().map(|ictx| ictx as *mut input_ctx)
        })
    })
    .flatten()
}

/// The parser of a popup, if it has one (the popup holds it at the same address).
fn input_of_popup(id: PopupId) -> Option<*mut input_ctx> {
    with_state(|st| {
        st.popups.with_mut(id, |pd| {
            pd.ictx.as_deref_mut().map(|ictx| ictx as *mut input_ctx)
        })
    })
    .flatten()
}

/// Start the timer.
fn input_start_ground_timer(ictx: &input_ctx) {
    let tv: timeval = timeval {
        tv_sec: 5,
        tv_usec: 0,
    };

    ictx.ground_timer.del();
    ictx.ground_timer.add(Some(&tv));
}

/// Reset cell state to default.
fn input_reset_cell(ictx: &mut input_ctx) {
    ictx.cell.cell = GRID_DEFAULT_CELL;
    ictx.cell.set = 0;
    ictx.cell.g0set = 0;
    ictx.cell.g1set = 0;

    ictx.old_cell = ictx.cell;
    ictx.old_cx = 0;
    ictx.old_cy = 0;
}

/// Save screen state.
#[expect(unsafe_code)]
unsafe fn input_save_state(ictx: &mut input_ctx) {
    unsafe {
        let sctx: *mut screen_write_ctx = ictx.sctx();
        let s: *mut screen = (*sctx).s;

        memcpy__(&raw mut ictx.old_cell, &raw const ictx.cell);
        ictx.old_cx = (*s).cx;
        ictx.old_cy = (*s).cy;
        ictx.old_mode = (*s).mode;
    }
}

/// Restore screen state.
#[expect(unsafe_code)]
unsafe fn input_restore_state(ictx: &mut input_ctx) {
    unsafe {
        let sctx: *mut screen_write_ctx = ictx.sctx();

        memcpy__(&raw mut ictx.cell, &raw const ictx.old_cell);
        if ictx.old_mode.intersects(mode_flag::MODE_ORIGIN) {
            screen_write_mode_set(sctx, mode_flag::MODE_ORIGIN);
        } else {
            screen_write_mode_clear(sctx, mode_flag::MODE_ORIGIN);
        }
        screen_write_cursormove(sctx, ictx.old_cx as i32, ictx.old_cy as i32, 0);
    }
}

/// Initialise input parser. The owner (a pane, a popup or a copy mode) holds the box, and drops
/// it to destroy the parser; its address stays the same while the owner holds it.
#[expect(unsafe_code)]
pub unsafe fn input_init(
    wp: *mut window_pane,
    palette: *mut colour_palette,
    c: *mut client,
    owner: InputOwner,
) -> Box<input_ctx> {
    unsafe {
        // The fields that C types make (the cells and the UTF-8 data) are plain data, for which
        // all zero bytes are the state of C `xcalloc`.
        let mut ictx = Box::new(input_ctx {
            wp,
            ctx: None,
            palette,
            c,
            cell: zeroed(),
            old_cell: zeroed(),
            old_cx: 0,
            old_cy: 0,
            old_mode: mode_flag::empty(),
            interm_buf: [0; 4],
            interm_len: 0,
            param_buf: [0; 64],
            param_len: 0,
            input_buf: {
                let mut buf = Vec::with_capacity(INPUT_BUF_START);
                buf.push(0);
                buf
            },
            input_space: INPUT_BUF_START,
            input_end: input_end_type::INPUT_END_ST,
            param_list: [const { InputParam::Missing }; INPUT_PARAMS],
            param_list_len: 0,
            utf8data: zeroed(),
            utf8started: 0,
            ch: 0,
            last: zeroed(),
            flags: input_flags::empty(),
            state: &INPUT_STATE_GROUND,
            owner,
            ground_timer: Timer::new(),
            requests: Vec::new(),
            request_timer: Timer::new(),
            since_ground: Vec::new(),
        });

        // Only a pane asks the terminal of a client for something (a request), so only a pane has
        // a request timer.
        match owner {
            InputOwner::Pane(id) => {
                ictx.ground_timer.set(input_ground_timer_pane, id_bits(id));
                ictx.request_timer
                    .set(input_request_timer_pane, id_bits(id));
            }
            InputOwner::Popup(id) => ictx.ground_timer.set(input_ground_timer_popup, id_bits(id)),
            InputOwner::Copy(id) => ictx.ground_timer.set(input_ground_timer_copy, id_bits(id)),
        }

        input_reset(&mut ictx, 0);
        ictx
    }
}

/// Destroy input parser: its requests, its timers and its buffers go, and a sync mode of its pane
/// stops.
impl Drop for input_ctx {
    #[expect(unsafe_code)]
    fn drop(&mut self) {
        // The requests of the parser go: out of the table and out of the list of their client.
        for id in std::mem::take(&mut self.requests) {
            input_remove_request(id);
        }
        // The timers delete their events when they are dropped with the parser.

        // SAFETY: `wp` is null or the pane of the parser, which is alive: the owner drops the
        // parser before it frees the pane.
        unsafe { screen_write_stop_sync(self.wp) };
    }
}

// Reset input state and clear screen.

#[expect(unsafe_code)]
pub unsafe fn input_reset(ictx: &mut input_ctx, clear: i32) {
    unsafe {
        let wp = ictx.wp;

        input_reset_cell(ictx);

        if clear != 0 && !wp.is_null() {
            ictx.ctx = Some(if window_pane_mode_first(wp).is_null() {
                screen_write_start_pane(wp, &raw mut (*wp).base)
            } else {
                screen_write_start(&raw mut (*wp).base)
            });
            let sctx = ictx.sctx();
            screen_write_reset(sctx);
            screen_write_stop(sctx);
        }

        input_clear(ictx);

        ictx.state = &INPUT_STATE_GROUND;
        ictx.flags = input_flags::empty();
    }
}

/// Reset the parser of a pane (no parser, nothing to reset).
#[expect(unsafe_code)]
pub fn input_reset_pane(id: PaneId, clear: i32) {
    if let Some(ictx) = input_of_pane(id) {
        // SAFETY: the pane owns the parser and keeps it at the same address while the pane is in
        // the table. Nothing frees the pane or its parser during the reset.
        unsafe { input_reset(&mut *ictx, clear) };
    }
}

/// Return pending data: the input since the parser was last in the ground state.
pub fn input_pending(ictx: &input_ctx) -> &[u8] {
    &ictx.since_ground
}

/// Leave the state of the parser and enter the state of the transition (a transition without a
/// state keeps the state, and enters it again).
#[expect(unsafe_code)]
pub unsafe fn input_set_state(ictx: &mut input_ctx, itr: &'static input_transition) {
    unsafe {
        if let Some(exit) = ictx.state.exit {
            exit(ictx);
        }

        if let Some(state) = itr.state {
            ictx.state = state;
        }

        if let Some(enter) = ictx.state.enter {
            enter(ictx);
        }
    }
}

/// The parser of an owner, taken out of the owner for a parse. The owner has no parser while the
/// parse runs, so nothing else reaches the parser then: the readers of the parser of an owner (the
/// timers of the parser, `input_pending` for `capture-pane -P`, `input_reset_pane` for `send-keys
/// -R`, the free of the pane, the popup and the view mode, and the respawn of a pane) all run from
/// the event loop or the command queue, and a parse does not return to either: it runs the
/// handlers of the parser, and these call only the sinks of events, the tty and the screen. The
/// parser of an owner that has none (a pane that has no pty) gives none.
fn input_take(owner: InputOwner) -> Option<Box<input_ctx>> {
    match owner {
        InputOwner::Pane(id) => {
            with_state(|st| st.panes.with_mut_any(id, |p| p.ictx.take())).flatten()
        }
        InputOwner::Popup(id) => {
            with_state(|st| st.popups.with_mut(id, |pd| pd.ictx.take())).flatten()
        }
        InputOwner::Copy(id) => window_copy_input_take(id),
    }
}

/// Give the parser back to its owner after the parse. An owner that is gone (it is not, see
/// `input_take`) cannot take it: the parser stays allocated and nothing frees it, since its pane
/// pointer may be dangling by then.
fn input_put(owner: InputOwner, ictx: Box<input_ctx>) {
    let rest = match owner {
        InputOwner::Pane(id) => with_state(|st| {
            st.panes.with_mut_any(id, |p| match p.ictx {
                None => {
                    p.ictx = Some(ictx);
                    None
                }
                Some(_) => Some(ictx),
            })
        })
        .unwrap_or(None),
        InputOwner::Popup(id) => with_state(|st| {
            st.popups.with_mut(id, |pd| match pd.ictx {
                None => {
                    pd.ictx = Some(ictx);
                    None
                }
                Some(_) => Some(ictx),
            })
        })
        .unwrap_or(None),
        InputOwner::Copy(id) => window_copy_input_put(id, ictx),
    };
    if let Some(ictx) = rest {
        log_debug!("input_put: the owner of the parser is gone");
        Box::leak(ictx);
    }
}

/// Parse data.
///
/// # Safety
/// The screen write context of the parser is started.
#[expect(unsafe_code)]
unsafe fn input_parse(ictx: &mut input_ctx, buf: &[u8]) {
    // The state of the last search, and the transition that it found.
    let mut state: Option<&'static input_state> = None;
    let mut found: Option<&'static input_transition> = None;

    // Parse the input.
    for &byte in buf {
        let ch = byte as i32;
        ictx.ch = ch;

        // Find the transition.
        let current: &'static input_state = ictx.state;
        let same = state.is_some_and(|state| std::ptr::eq(state, current));
        let itr = match found.filter(|itr| same && ch >= itr.first && ch <= itr.last) {
            Some(itr) => itr,
            None => {
                let Some(itr) = current
                    .transitions
                    .and_then(|ts| ts.iter().find(|t| ch >= t.first && ch <= t.last))
                else {
                    /* No transition? Eh? */
                    fatalx("no transition from state");
                };
                itr
            }
        };
        found = Some(itr);
        state = Some(current);

        // Any state except print stops the current collection. This is
        // an optimization to avoid checking if the attributes have
        // changed for every character. It will stop unnecessarily for
        // sequences that don't make a terminal change, but they should
        // be the minority.
        if !itr.handler_is_input_print {
            // SAFETY: the caller started the context.
            unsafe { screen_write_collect_end(ictx.sctx()) };
        }

        // Execute the handler, if any. Don't switch state if it
        // returns non-zero.
        // SAFETY: the caller started the context, which the handlers use.
        if let Some(handler) = itr.handler
            && unsafe { handler(ictx) } != 0
        {
            continue;
        }

        // And switch state, if necessary.
        if itr.state.is_some() {
            // SAFETY: as above.
            unsafe { input_set_state(ictx, itr) };
        }

        // If not in ground state, save input.
        if !std::ptr::eq(ictx.state, &INPUT_STATE_GROUND) {
            ictx.since_ground.push(ictx.ch as u8);
        }
    }
}

/// Parse input from pane.
#[expect(unsafe_code)]
pub fn input_parse_pane(id: PaneId) {
    let Some(wp) = with_state(|s| s.panes.find(id)).map(NonNull::as_ptr) else {
        return;
    };
    // SAFETY: the table gave the pointer of a live pane, and nothing frees it here. The data is in
    // the input of the event of the pane, which the parse does not change (its replies go to the
    // output).
    unsafe {
        let mut new_size: usize = 0;
        let new_data = window_pane_get_new_data(wp, &raw mut (*wp).offset, &raw mut new_size);
        if new_size != 0 {
            (*wp).last_output_time = libc::time(null_mut());
        }
        let data: &[u8] = if new_size == 0 {
            &[]
        } else {
            std::slice::from_raw_parts(new_data.cast::<u8>(), new_size)
        };
        input_parse_buffer(id, data);
        window_pane_update_used_data(wp, &raw mut (*wp).offset, new_size);
    }
}

/// Parse given input.
pub fn input_parse_buffer(id: PaneId, buf: &[u8]) {
    let owner = InputOwner::Pane(id);
    // A pane without a parser has no pty: there is nothing to parse (C reads a null pointer).
    let Some(mut boxed) = input_take(owner) else {
        return;
    };
    if !buf.is_empty() {
        input_parse_pane_buffer(&mut boxed, buf);
    }
    input_put(owner, boxed);
}

/// Parse the input of a pane with its parser (taken out of the pane).
#[expect(unsafe_code)]
fn input_parse_pane_buffer(ictx: &mut input_ctx, buf: &[u8]) {
    // SAFETY: the pane of the parser is live: the parser is taken out of a live pane, and nothing
    // frees the pane in the parse (see `input_take`).
    unsafe {
        let wp = ictx.wp;

        (*wp).output_generation = (*wp).output_generation.wrapping_add(1);
        window_update_activity(window_id_of((*wp).window));
        if !(*wp).flags.intersects(window_pane_flags::PANE_ACTIVITY) {
            (*wp).flags |= window_pane_flags::PANE_ACTIVITY;
            events_fire_pane("pane-activity", pane_id_of(wp));
        }
        (*wp).flags |= window_pane_flags::PANE_CHANGED;

        // Flag new input while in a mode.
        if !window_pane_mode_first(wp).is_null() {
            (*wp).flags |= window_pane_flags::PANE_UNSEENCHANGES;
        }

        // NULL wp if there is a mode set as don't want to update the tty.
        ictx.ctx = Some(if window_pane_mode_first(wp).is_null() {
            screen_write_start_pane(wp, &raw mut (*wp).base)
        } else {
            screen_write_start(&raw mut (*wp).base)
        });

        // log_debug!("{}: %%{} {}, {} bytes: %.*s", "input_parse_buffer", (*wp).id, ictx.state).name, len, (int)len, buf);

        input_parse(ictx, buf);
        screen_write_stop(ictx.sctx());
    }
}

/// Parse given input for the screen `s` of an owner (a popup or a view mode). `target` starts the
/// screen write context.
///
/// # Safety
/// `s` is valid for the parse.
#[expect(unsafe_code)]
pub unsafe fn input_parse_screen(
    owner: InputOwner,
    s: *mut screen,
    target: WriteTarget,
    buf: &[u8],
) {
    if buf.is_empty() {
        return;
    }
    let Some(mut ictx) = input_take(owner) else {
        return;
    };
    // SAFETY: the caller gives the screen, and the context is started for the parse.
    unsafe {
        ictx.ctx = Some(screen_write_start_target(s, target));
        input_parse(&mut ictx, buf);
        screen_write_stop(ictx.sctx());
    }
    input_put(owner, ictx);
}

/// Split the parameter list (if any). An error stops the split: the parameters before it stay.
fn input_split(ictx: &mut input_ctx) -> Result<(), ()> {
    // The strings of the last split go.
    let old = ictx.param_list_len as usize;
    ictx.param_list[..old].fill_with(|| InputParam::Missing);
    ictx.param_list_len = 0;

    if ictx.param_len == 0 {
        return Ok(());
    }

    // The collector stores the bytes of the parameters (digits, `:` and `;`) and a NUL after them.
    for field in ictx.param_buf[..ictx.param_len].split(|&b| b == b';') {
        let param = if field.is_empty() {
            InputParam::Missing
        } else if field.contains(&b':') {
            InputParam::String(field.to_vec())
        } else {
            let number = std::str::from_utf8(field).map_err(|_| ())?;
            InputParam::Number(strtonum_(number, 0, i32::MAX).map_err(|_| ())?)
        };
        ictx.param_list[ictx.param_list_len as usize] = param;
        ictx.param_list_len += 1;
        if ictx.param_list_len as usize == INPUT_PARAMS {
            return Err(());
        }
    }

    for (i, param) in ictx.param_list[..ictx.param_list_len as usize]
        .iter()
        .enumerate()
    {
        match param {
            InputParam::Missing => log_debug!("parameter {}: missing", i),
            InputParam::String(s) => log_debug!("parameter {}: string {}", i, _b(s)),
            InputParam::Number(n) => log_debug!("parameter {}: number {}", i, n),
        }
    }

    Ok(())
}

/// Get an argument or return default value.
pub fn input_get(ictx: &input_ctx, validx: u32, minval: i32, defval: i32) -> i32 {
    let (list, len) = (&ictx.param_list, ictx.param_list_len);
    match list.get(validx as usize).filter(|_| validx < len) {
        None | Some(InputParam::Missing) => defval,
        Some(InputParam::String(_)) => -1,
        Some(InputParam::Number(n)) => (*n).max(minval),
    }
}

/// Reply to a terminal query: after the requests that are open (`add`, the
/// usual case), so that the replies are in the order of the queries.
macro_rules! input_reply {
    ($ictx:expr, $($args:expr),* $(,)?) => {
        crate::input::input_reply_($ictx, true, format_args!($($args),*))
    };
}

/// Send reply.
fn input_send_reply(ictx: &input_ctx, reply: &[u8]) {
    log_debug!("input_send_reply: {}", String::from_utf8_lossy(reply));
    input_write(ictx.owner, reply);
}

/// Reply to terminal query.
fn input_reply_(ictx: &mut input_ctx, add: bool, args: std::fmt::Arguments) {
    let reply = args.to_string().into_bytes();

    if add && !ictx.requests.is_empty() {
        let id = input_make_request(ictx, input_request_type::INPUT_REQUEST_QUEUE);
        with_state(|st| st.requests.with_mut(id, |ir| ir.data = Some(reply)));
    } else {
        input_send_reply(ictx, &reply);
    }
}

/// Clear saved state.
fn input_clear(ictx: &mut input_ctx) {
    ictx.ground_timer.del();

    ictx.interm_buf[0] = b'\0';
    ictx.interm_len = 0;

    ictx.param_buf[0] = b'\0';
    ictx.param_len = 0;

    ictx.input_buf.clear();
    ictx.input_buf.push(0);

    ictx.input_end = input_end_type::INPUT_END_ST;

    ictx.flags &= !input_flags::INPUT_DISCARD;
}

/// Reset for ground state.
fn input_ground(ictx: &mut input_ctx) {
    ictx.ground_timer.del();
    ictx.since_ground.clear();
    ictx.since_ground.shrink_to(INPUT_BUF_START);

    if ictx.input_space > INPUT_BUF_START {
        ictx.input_space = INPUT_BUF_START;
        // The string is not read in the ground state (C cuts it with realloc).
        ictx.input_buf.clear();
        ictx.input_buf.push(0);
        ictx.input_buf.shrink_to(INPUT_BUF_START);
    }
}

/// Output this character to the screen.
#[expect(unsafe_code)]
unsafe fn input_print(ictx: &mut input_ctx) -> i32 {
    unsafe {
        let sctx = ictx.sctx();

        input_stop_utf8(ictx); // can't be valid UTF-8

        let set = if ictx.cell.set == 0 {
            ictx.cell.g0set
        } else {
            ictx.cell.g1set
        };
        if set == 1 {
            ictx.cell.cell.attr |= grid_attr::GRID_ATTR_CHARSET;
        } else {
            ictx.cell.cell.attr &= !grid_attr::GRID_ATTR_CHARSET;
        }

        utf8_set(&mut ictx.cell.cell.data, ictx.ch as u8);
        screen_write_collect_add(sctx, &ictx.cell.cell);

        utf8_copy(&mut ictx.last, &ictx.cell.cell.data);
        ictx.flags |= input_flags::INPUT_LAST;

        ictx.cell.cell.attr &= !grid_attr::GRID_ATTR_CHARSET;
    }

    0
}

/// Collect intermediate string.
fn input_intermediate(ictx: &mut input_ctx) -> i32 {
    let sizeof_interm_buf = 4;
    if ictx.interm_len == sizeof_interm_buf - 1 {
        ictx.flags |= input_flags::INPUT_DISCARD;
    } else {
        ictx.interm_buf[ictx.interm_len] = ictx.ch as u8;
        ictx.interm_len += 1;
        ictx.interm_buf[ictx.interm_len] = b'\0';
    }
    0
}

/// Collect parameter string.
fn input_parameter(ictx: &mut input_ctx) -> i32 {
    let sizeof_param_buf = 64;
    if ictx.param_len == sizeof_param_buf - 1 {
        ictx.flags |= input_flags::INPUT_DISCARD;
    } else {
        ictx.param_buf[ictx.param_len] = ictx.ch as u8;
        ictx.param_len += 1;
        ictx.param_buf[ictx.param_len] = b'\0';
    }

    0
}

/// Collect input string.
fn input_input(ictx: &mut input_ctx) -> i32 {
    let mut available: usize = ictx.input_space;
    while ictx.input_len() + 1 >= available {
        available *= 2;
        if available > INPUT_BUFFER_SIZE.load(Ordering::Relaxed) {
            ictx.flags |= input_flags::INPUT_DISCARD;
            return 0;
        }
        ictx.input_space = available;
    }
    // The byte takes the place of the NUL, and a new NUL follows it.
    let buf = &mut ictx.input_buf;
    buf.pop();
    buf.push(ictx.ch as u8);
    buf.push(0);

    0
}

/// Execute C0 control sequence.
#[expect(unsafe_code)]
unsafe fn input_c0_dispatch(ictx: &mut input_ctx) -> i32 {
    let func = "input_c0_dispatch";
    unsafe {
        let sctx = ictx.sctx();
        let wp = ictx.wp;
        let s = (*sctx).s;

        input_stop_utf8(ictx); // can't be valid UTF-8

        log_debug!("{}: '{}'", "input_c0_dispatch", ictx.ch as u8 as char);

        const NUL: u8 = 0o00;
        const BEL: u8 = 0o07;
        const BS: u8 = 0o10;
        const HT: u8 = 0o11;

        const LF: u8 = 0o12;
        const VT: u8 = 0o13;
        const FF: u8 = 0o14;

        const CR: u8 = 0o15;
        const SO: u8 = 0o16;
        const SI: u8 = 0o17;

        match ictx.ch as u8 {
            NUL => (),
            BEL => {
                if !wp.is_null() {
                    events_fire_pane("pane-bell", pane_id_of(wp));
                    alerts_queue_id(window_id_of((*wp).window), window_flag::BELL);
                }
            }
            BS => screen_write_backspace(sctx),
            HT => {
                // Don't tab beyond the end of the line.
                if (*s).cx < screen_size_x(s) - 1 {
                    let mut cx = (*s).cx;
                    let line = (*s).cy + (*screen_grid(s)).hsize;
                    let mut gc: grid_cell = zeroed();
                    let mut has_content = false;

                    // Find the next tab point, or use the last column if none.
                    let first_gc = grid_get_cell(&*screen_grid(s), (*s).cx, line);
                    loop {
                        if !has_content {
                            gc = grid_get_cell(&*screen_grid(s), cx, line);
                            if gc.data.size != 1
                                || gc.data.data[0] != b' '
                                || !grid_cells_look_equal(&gc, &first_gc)
                            {
                                has_content = true;
                            }
                        }
                        cx += 1;
                        if (*s).tabs.as_ref().unwrap().bit_test(cx) || cx >= screen_size_x(s) - 1 {
                            break;
                        }
                    }

                    // A tab over empty cells is stored as one tab cell so it can be copied.
                    let width = cx - (*s).cx;
                    if has_content || width as usize > gc.data.data.len() {
                        (*s).cx = cx;
                    } else {
                        gc = grid_get_cell(&*screen_grid(s), (*s).cx, line);
                        grid_set_tab(&mut gc, width);
                        screen_write_collect_add(sctx, &raw const gc);
                    }
                }
            }

            LF | VT | FF => {
                screen_write_linefeed(sctx, false, ictx.cell.cell.bg as u32);
                if (*s).mode.intersects(mode_flag::MODE_CRLF) {
                    screen_write_carriagereturn(sctx);
                }
            }
            CR => screen_write_carriagereturn(sctx),
            SO => ictx.cell.set = 1,
            SI => ictx.cell.set = 0,
            _ => log_debug!("{}: unknown '{}'", func, ictx.ch),
        }

        ictx.flags &= !input_flags::INPUT_LAST;
        0
    }
}

/// Execute escape sequence.
#[expect(unsafe_code)]
unsafe fn input_esc_dispatch(ictx: &mut input_ctx) -> i32 {
    let __func__ = "input_esc_dispatch";
    unsafe {
        let sctx = ictx.sctx();
        let s = (*sctx).s;

        if ictx.flags.intersects(input_flags::INPUT_DISCARD) {
            return 0;
        }
        log_debug!(
            "{}: '{}', {}",
            __func__,
            ictx.ch as u8 as char,
            _s(ictx.interm_buf.as_ptr().cast::<u8>())
        );

        let Ok(entry) =
            INPUT_ESC_TABLE.binary_search_by(|e| input_table_compare(ictx, e).reverse())
        else {
            log_debug!("{}: unknown '{}'", __func__, ictx.ch);
            return 0;
        };

        match input_esc_type::try_from((INPUT_ESC_TABLE[entry]).type_) {
            Ok(input_esc_type::INPUT_ESC_RIS) => {
                colour_palette_clear(NonNull::new(ictx.palette).map(|e| &mut *e.as_ptr()));
                input_reset_cell(ictx);
                screen_write_reset(sctx);
                screen_write_fullredraw(sctx);
            }
            Ok(input_esc_type::INPUT_ESC_IND) => {
                screen_write_linefeed(sctx, false, ictx.cell.cell.bg as u32);
            }
            Ok(input_esc_type::INPUT_ESC_NEL) => {
                screen_write_carriagereturn(sctx);
                screen_write_linefeed(sctx, false, ictx.cell.cell.bg as u32);
            }
            Ok(input_esc_type::INPUT_ESC_HTS) => {
                if (*s).cx < screen_size_x(s) {
                    (*s).tabs.as_mut().unwrap().bit_set((*s).cx);
                }
            }
            Ok(input_esc_type::INPUT_ESC_RI) => {
                screen_write_reverseindex(sctx, ictx.cell.cell.bg as u32);
            }
            Ok(input_esc_type::INPUT_ESC_DECKPAM) => {
                screen_write_mode_set(sctx, mode_flag::MODE_KKEYPAD);
            }
            Ok(input_esc_type::INPUT_ESC_DECKPNM) => {
                screen_write_mode_clear(sctx, mode_flag::MODE_KKEYPAD);
            }
            Ok(input_esc_type::INPUT_ESC_DECSC) => input_save_state(ictx),
            Ok(input_esc_type::INPUT_ESC_DECRC) => input_restore_state(ictx),
            Ok(input_esc_type::INPUT_ESC_DECALN) => screen_write_alignmenttest(sctx),
            Ok(input_esc_type::INPUT_ESC_SCSG0_ON) => ictx.cell.g0set = 1,
            Ok(input_esc_type::INPUT_ESC_SCSG0_OFF) => ictx.cell.g0set = 0,
            Ok(input_esc_type::INPUT_ESC_SCSG1_ON) => ictx.cell.g1set = 1,
            Ok(input_esc_type::INPUT_ESC_SCSG1_OFF) => ictx.cell.g1set = 0,
            Ok(input_esc_type::INPUT_ESC_ST) => (),
            // ST terminates OSC but the state transition already did it.
            Err(_) => (),
        }

        ictx.flags &= !input_flags::INPUT_LAST;
        0
    }
}

/// Execute control sequence.
#[expect(unsafe_code)]
unsafe fn input_csi_dispatch(ictx: &mut input_ctx) -> i32 {
    let __func__ = "input_csi_dispatch";
    unsafe {
        let sctx = ictx.sctx();
        let s = (*sctx).s;
        // int i, n, m, ek;
        let mut cx: u32;
        let bg: u32 = ictx.cell.cell.bg as u32;

        if ictx.flags.intersects(input_flags::INPUT_DISCARD) {
            return 0;
        }

        log_debug!(
            "{}: '{}' \"{}\" \"{}\"",
            __func__,
            ictx.ch as u8 as char,
            _s((&raw const ictx.interm_buf).cast::<u8>()),
            _s((&raw const ictx.param_buf).cast::<u8>())
        );

        if input_split(&mut *ictx).is_err() {
            return 0;
        }

        let Ok(entry) =
            INPUT_CSI_TABLE.binary_search_by(|e| input_table_compare(ictx, e).reverse())
        else {
            log_debug!("{}: unknown '{}'", __func__, ictx.ch);
            return 0;
        };

        match input_csi_type::try_from(INPUT_CSI_TABLE[entry].type_) {
            Ok(input_csi_type::INPUT_CSI_CBT) => {
                // Find the previous tab point, n times.
                cx = (*s).cx;
                if cx > screen_size_x(s) - 1 {
                    cx = screen_size_x(s) - 1;
                }
                let mut n = input_get(ictx, 0, 1, 1);
                if n != -1 {
                    while cx > 0 && n > 0 {
                        n -= 1;
                        loop {
                            cx -= 1;
                            if cx == 0 || (*s).tabs.as_ref().unwrap().bit_test(cx) {
                                break;
                            }
                        }
                    }
                    (*s).cx = cx;
                }
            }
            Ok(input_csi_type::INPUT_CSI_CUB) => {
                let n = input_get(ictx, 0, 1, 1);
                if n != -1 {
                    screen_write_cursorleft(sctx, n as u32);
                }
            }
            Ok(input_csi_type::INPUT_CSI_CUD) => {
                let n = input_get(ictx, 0, 1, 1);
                if n != -1 {
                    screen_write_cursordown(sctx, n as u32);
                }
            }
            Ok(input_csi_type::INPUT_CSI_CUF) => {
                let n = input_get(ictx, 0, 1, 1);
                if n != -1 {
                    screen_write_cursorright(sctx, n as u32);
                }
            }
            Ok(input_csi_type::INPUT_CSI_CUP) => {
                let n = input_get(ictx, 0, 1, 1);
                let m = input_get(ictx, 1, 1, 1);
                if n != -1 && m != -1 {
                    screen_write_cursormove(sctx, m - 1, n - 1, 1);
                }
            }
            Ok(input_csi_type::INPUT_CSI_MODSET) => {
                let n = input_get(ictx, 0, 0, 0);
                if n == 4 {
                    let m = input_get(ictx, 1, 0, 0);

                    // Set the extended key reporting mode as per the client
                    // request, unless "extended-keys" is set to "off".
                    let ek = options_get_number_(global_options(), "extended-keys");
                    if ek != 0 {
                        screen_write_mode_clear(sctx, EXTENDED_KEY_MODES);
                        if m == 2 {
                            screen_write_mode_set(sctx, mode_flag::MODE_KEYS_EXTENDED_2);
                        } else if m == 1 || ek == 2 {
                            screen_write_mode_set(sctx, mode_flag::MODE_KEYS_EXTENDED);
                        }
                    }
                }
            }
            Ok(input_csi_type::INPUT_CSI_MODOFF) => {
                let n = input_get(ictx, 0, 0, 0);
                if n == 4 {
                    // Clear the extended key reporting mode as per the client
                    // request, unless "extended-keys always" forces into mode 1.
                    screen_write_mode_clear(
                        sctx,
                        mode_flag::MODE_KEYS_EXTENDED | mode_flag::MODE_KEYS_EXTENDED_2,
                    );
                    if options_get_number_(global_options(), "extended-keys") == 2 {
                        screen_write_mode_set(sctx, mode_flag::MODE_KEYS_EXTENDED);
                    }
                }
            }
            Ok(input_csi_type::INPUT_CSI_WINOPS) => input_csi_dispatch_winops(ictx),
            Ok(input_csi_type::INPUT_CSI_CUU) => {
                let n = input_get(ictx, 0, 1, 1);
                if n != -1 {
                    screen_write_cursorup(sctx, n as u32);
                }
            }
            Ok(input_csi_type::INPUT_CSI_CNL) => {
                let n = input_get(ictx, 0, 1, 1);
                if n != -1 {
                    screen_write_carriagereturn(sctx);
                    screen_write_cursordown(sctx, n as u32);
                }
            }
            Ok(input_csi_type::INPUT_CSI_CPL) => {
                let n = input_get(ictx, 0, 1, 1);
                if n != -1 {
                    screen_write_carriagereturn(sctx);
                    screen_write_cursorup(sctx, n as u32);
                }
            }
            Ok(input_csi_type::INPUT_CSI_DA) => match input_get(ictx, 0, 0, 0) {
                -1 => (),
                0 => {
                    #[cfg(feature = "sixel")]
                    {
                        input_reply!(ictx, "\x1b[?1;2;4c");
                    }
                    #[cfg(not(feature = "sixel"))]
                    {
                        input_reply!(ictx, "\x1b[?1;2c");
                    }
                }
                _ => log_debug!("{}: unknown '{}'", __func__, ictx.ch),
            },
            Ok(input_csi_type::INPUT_CSI_DA_TWO) => match input_get(ictx, 0, 0, 0) {
                -1 => (),
                0 => input_reply!(ictx, "\x1b[>84;0;0c"),
                _ => log_debug!("{}: unknown '{}'", __func__, ictx.ch as u8 as char),
            },
            Ok(input_csi_type::INPUT_CSI_ECH) => {
                let n = input_get(ictx, 0, 1, 1);
                if n != -1 {
                    screen_write_clearcharacter(sctx, n as u32, bg);
                }
            }
            Ok(input_csi_type::INPUT_CSI_DCH) => {
                let n = input_get(ictx, 0, 1, 1);
                if n != -1 {
                    screen_write_deletecharacter(sctx, n as u32, bg);
                }
            }
            Ok(input_csi_type::INPUT_CSI_DECSTBM) => {
                let n = input_get(ictx, 0, 1, 1);
                let m = input_get(ictx, 1, 1, screen_size_y(s) as i32);
                if n != -1 && m != -1 {
                    screen_write_scrollregion(sctx, (n - 1) as u32, (m - 1) as u32);
                }
            }
            Ok(input_csi_type::INPUT_CSI_DL) => {
                let n = input_get(ictx, 0, 1, 1);
                if n != -1 {
                    screen_write_deleteline(sctx, n as u32, bg);
                }
            }
            Ok(input_csi_type::INPUT_CSI_DSR_PRIVATE) => {
                if input_get(ictx, 0, 0, 0) == 996 {
                    input_report_current_theme(ictx);
                }
            }
            Ok(input_csi_type::INPUT_CSI_QUERY) => {
                // 1 = set, 2 = reset, 0 = not recognised.
                let m = input_get(ictx, 0, 0, 0);
                let n = match m {
                    4 => {
                        // IRM.
                        if (*s).mode.intersects(mode_flag::MODE_INSERT) {
                            1
                        } else {
                            2
                        }
                    }
                    _ => 0,
                };
                if m > 0 {
                    input_reply!(ictx, "\x1b[{};{}$y", m, n);
                }
            }
            Ok(input_csi_type::INPUT_CSI_QUERY_PRIVATE) => {
                let m = input_get(ictx, 0, 0, 0);
                let set = |flags: mode_flag| if (*s).mode.intersects(flags) { 1 } else { 2 };
                let n = match m {
                    1 => set(mode_flag::MODE_KCURSOR), // DECCKM
                    3 => 4,                            // DECCOLM: always reset
                    6 => set(mode_flag::MODE_ORIGIN),  // DECOM
                    7 => set(mode_flag::MODE_WRAP),    // DECAWM
                    12 => {
                        // Cursor blink: 1 = blink, 2 = steady.
                        if (*s).cstyle != screen_cursor_style::SCREEN_CURSOR_DEFAULT
                            || (*s).mode.intersects(mode_flag::MODE_CURSOR_BLINKING_SET)
                        {
                            set(mode_flag::MODE_CURSOR_BLINKING)
                        } else {
                            let oo = if !ictx.wp.is_null() {
                                (*ictx.wp).options_ptr()
                            } else {
                                global_w_options()
                            };
                            let p = options_get_number_(oo, "cursor-style");

                            // Blink for 1, 3 and 5, steady for 0, 2, 4 and 6.
                            if p == 1 || p == 3 || p == 5 { 1 } else { 2 }
                        }
                    }
                    25 => set(mode_flag::MODE_CURSOR), // DECTCEM
                    // Alternate screen.
                    47 | 1047 | 1049 => {
                        if SCREEN_IS_ALTERNATE(s) {
                            1
                        } else {
                            2
                        }
                    }
                    1000 => set(mode_flag::MODE_MOUSE_STANDARD), // mouse: normal tracking
                    1002 => set(mode_flag::MODE_MOUSE_BUTTON),   // mouse: button-event tracking
                    1003 => set(mode_flag::MODE_MOUSE_ALL),      // mouse: any-event tracking
                    1004 => set(mode_flag::MODE_FOCUSON),        // focus reporting
                    1005 => set(mode_flag::MODE_MOUSE_UTF8),     // mouse: UTF-8
                    1006 => set(mode_flag::MODE_MOUSE_SGR),      // mouse: SGR
                    2004 => set(mode_flag::MODE_BRACKETPASTE),   // bracketed paste
                    2026 => set(mode_flag::MODE_SYNC),           // synchronized output
                    2031 => set(mode_flag::MODE_THEME_UPDATES),  // theme update notifications
                    _ => 0,
                };
                if m > 0 {
                    input_reply!(ictx, "\x1b[?{};{}$y", m, n);
                }
            }
            Ok(input_csi_type::INPUT_CSI_DSR) => match input_get(ictx, 0, 0, 0) {
                -1 => (),
                5 => input_reply!(ictx, "\x1b[0n"),
                6 => input_reply!(ictx, "\x1b[{};{}R", (*s).cy + 1, (*s).cx + 1),
                _ => log_debug!("{}: unknown '{}'", __func__, ictx.ch as u8 as char),
            },
            Ok(input_csi_type::INPUT_CSI_ED) => {
                match input_get(ictx, 0, 0, 0) {
                    -1 => (),
                    0 => screen_write_clearendofscreen(sctx, bg),
                    1 => screen_write_clearstartofscreen(sctx, bg),
                    2 => screen_write_clearscreen(sctx, bg),
                    3 => {
                        if input_get(ictx, 1, 0, 0) == 0 {
                            // Linux console extension to clear history
                            // (for example before locking the screen).
                            screen_write_clearhistory(sctx);
                        }
                    }
                    _ => log_debug!("{}: unknown '{}'", __func__, ictx.ch as u8 as char),
                }
            }
            Ok(input_csi_type::INPUT_CSI_EL) => match input_get(ictx, 0, 0, 0) {
                -1 => (),
                0 => screen_write_clearendofline(sctx, bg),
                1 => screen_write_clearstartofline(sctx, bg),
                2 => screen_write_clearline(sctx, bg),
                _ => log_debug!("{}: unknown '{}'", __func__, ictx.ch as u8 as char),
            },
            Ok(input_csi_type::INPUT_CSI_HPA) => {
                let n = input_get(ictx, 0, 1, 1);
                if n != -1 {
                    screen_write_cursormove(sctx, n - 1, -1, 1);
                }
            }
            Ok(input_csi_type::INPUT_CSI_ICH) => {
                let n = input_get(ictx, 0, 1, 1);
                if n != -1 {
                    screen_write_insertcharacter(sctx, n as u32, bg);
                }
            }
            Ok(input_csi_type::INPUT_CSI_IL) => {
                let n = input_get(ictx, 0, 1, 1);
                if n != -1 {
                    screen_write_insertline(sctx, n as u32, bg);
                }
            }
            Ok(input_csi_type::INPUT_CSI_REP) => {
                let mut n = input_get(ictx, 0, 1, 1);
                if n != -1 {
                    let m = screen_size_x(s) - (*s).cx;
                    if n as u32 > m {
                        n = m as i32;
                    }

                    if ictx.flags.intersects(input_flags::INPUT_LAST) {
                        let set = if ictx.cell.set == 0 {
                            ictx.cell.g0set
                        } else {
                            ictx.cell.g1set
                        };
                        if set == 1 {
                            ictx.cell.cell.attr |= grid_attr::GRID_ATTR_CHARSET;
                        } else {
                            ictx.cell.cell.attr &= !grid_attr::GRID_ATTR_CHARSET;
                        }
                        utf8_copy(&mut ictx.cell.cell.data, &ictx.last);
                        for _ in 0..n {
                            screen_write_collect_add(sctx, &raw const ictx.cell.cell);
                        }
                    }
                }
            }
            Ok(input_csi_type::INPUT_CSI_RCP) => input_restore_state(ictx),
            Ok(input_csi_type::INPUT_CSI_RM) => input_csi_dispatch_rm(ictx),
            Ok(input_csi_type::INPUT_CSI_RM_PRIVATE) => input_csi_dispatch_rm_private(ictx),
            Ok(input_csi_type::INPUT_CSI_SCP) => input_save_state(ictx),
            Ok(input_csi_type::INPUT_CSI_SGR) => input_csi_dispatch_sgr(ictx),
            Ok(input_csi_type::INPUT_CSI_SM) => input_csi_dispatch_sm(ictx),
            Ok(input_csi_type::INPUT_CSI_SM_PRIVATE) => input_csi_dispatch_sm_private(ictx),
            Ok(input_csi_type::INPUT_CSI_SM_GRAPHICS) => input_csi_dispatch_sm_graphics(ictx),
            Ok(input_csi_type::INPUT_CSI_SU) => {
                let n = input_get(ictx, 0, 1, 1);
                if n != -1 {
                    screen_write_scrollup(sctx, n as u32, bg);
                }
            }
            Ok(input_csi_type::INPUT_CSI_SD) => {
                let n = input_get(ictx, 0, 1, 1);
                if n != -1 {
                    screen_write_scrolldown(sctx, n as u32, bg);
                }
            }
            Ok(input_csi_type::INPUT_CSI_TBC) => match input_get(ictx, 0, 0, 0) {
                -1 => (),
                0 => {
                    if (*s).cx < screen_size_x(s) {
                        (*s).tabs.as_mut().unwrap().bit_clear((*s).cx);
                    }
                }
                3 => (*s)
                    .tabs
                    .as_mut()
                    .unwrap()
                    .bit_nclear(0, screen_size_x(s) - 1),
                _ => log_debug!("{}: unknown '{}'", __func__, ictx.ch as u8 as char),
            },
            Ok(input_csi_type::INPUT_CSI_VPA) => {
                let n = input_get(ictx, 0, 1, 1);
                if n != -1 {
                    screen_write_cursormove(sctx, -1, n - 1, 1);
                }
            }
            Ok(input_csi_type::INPUT_CSI_DECSCUSR) => {
                let n = input_get(ictx, 0, 0, 0);
                if n != -1 {
                    screen_set_cursor_style(n as u32, &mut (*s).cstyle, &mut (*s).mode);
                    if n == 0 {
                        // Go back to default blinking state.
                        screen_write_mode_clear(sctx, mode_flag::MODE_CURSOR_BLINKING_SET);
                    }
                }
            }
            Ok(input_csi_type::INPUT_CSI_XDA) => {
                if input_get(ictx, 0, 0, 0) == 0 {
                    input_reply!(ictx, "\x1bP>|tmux {}\x1b\\", getversion());
                }
            }
            Err(_) => (),
        }

        ictx.flags &= !input_flags::INPUT_LAST;
        0
    }
}

/// Handle CSI RM.
#[expect(unsafe_code)]
unsafe fn input_csi_dispatch_rm(ictx: &mut input_ctx) {
    unsafe {
        let sctx = ictx.sctx();

        for i in 0..ictx.param_list_len {
            match input_get(ictx, i, 0, -1) {
                -1 => (),
                4 => screen_write_mode_clear(sctx, mode_flag::MODE_INSERT), // IRM
                34 => screen_write_mode_set(sctx, mode_flag::MODE_CURSOR_VERY_VISIBLE),
                _ => log_debug!("input_csi_dispatch_rm: unknown '{}'", ictx.ch as u8 as char),
            }
        }
    }
}

/// Handle CSI private RM.
#[expect(unsafe_code)]
unsafe fn input_csi_dispatch_rm_private(ictx: &mut input_ctx) {
    unsafe {
        let sctx = ictx.sctx();
        let gc = &raw mut ictx.cell.cell;

        for i in 0..ictx.param_list_len {
            match input_get(ictx, i, 0, -1) {
                -1 => (),

                1 => screen_write_mode_clear(sctx, mode_flag::MODE_KCURSOR), // DECCKM
                3 => {
                    // DECCOLM
                    screen_write_cursormove(sctx, 0, 0, 1);
                    screen_write_clearscreen(sctx, (*gc).bg as u32);
                }
                6 => {
                    // DECOM
                    screen_write_mode_clear(sctx, mode_flag::MODE_ORIGIN);
                    screen_write_cursormove(sctx, 0, 0, 1);
                }
                7 => screen_write_mode_clear(sctx, mode_flag::MODE_WRAP), // DECAWM
                12 => {
                    screen_write_mode_clear(sctx, mode_flag::MODE_CURSOR_BLINKING);
                    screen_write_mode_set(sctx, mode_flag::MODE_CURSOR_BLINKING_SET);
                }
                25 => screen_write_mode_clear(sctx, mode_flag::MODE_CURSOR), // TCEM
                1000..=1003 => screen_write_mode_clear(sctx, ALL_MOUSE_MODES),
                1004 => screen_write_mode_clear(sctx, mode_flag::MODE_FOCUSON),
                1005 => screen_write_mode_clear(sctx, mode_flag::MODE_MOUSE_UTF8),
                1006 => screen_write_mode_clear(sctx, mode_flag::MODE_MOUSE_SGR),
                47 | 1047 => screen_write_alternateoff(sctx, gc, 0),
                1049 => screen_write_alternateoff(sctx, gc, 1),
                2004 => screen_write_mode_clear(sctx, mode_flag::MODE_BRACKETPASTE),
                2031 => {
                    screen_write_mode_clear(sctx, mode_flag::MODE_THEME_UPDATES);
                    if !ictx.wp.is_null() {
                        (*ictx.wp).flags &= !window_pane_flags::PANE_THEMECHANGED;
                    }
                }
                // Synchronized output.
                2026 => screen_write_end_sync(sctx),
                _ => log_debug!(
                    "{}: unknown '{}'",
                    "input_csi_dispatch_rm_private",
                    ictx.ch as u8 as char
                ),
            }
        }
    }
}

/// Handle CSI SM.
#[expect(unsafe_code)]
unsafe fn input_csi_dispatch_sm(ictx: &mut input_ctx) {
    unsafe {
        let sctx = ictx.sctx();

        for i in 0..ictx.param_list_len {
            match input_get(ictx, i, 0, -1) {
                -1 => (),
                4 => screen_write_mode_set(sctx, mode_flag::MODE_INSERT), // IRM
                34 => screen_write_mode_clear(sctx, mode_flag::MODE_CURSOR_VERY_VISIBLE),
                _ => log_debug!(
                    "{}: unknown '{}'",
                    "input_csi_dispatch_sm",
                    ictx.ch as u8 as char
                ),
            }
        }
    }
}

/// Handle CSI private SM.
#[expect(unsafe_code)]
unsafe fn input_csi_dispatch_sm_private(ictx: &mut input_ctx) {
    unsafe {
        let sctx = ictx.sctx();
        let gc = &raw mut ictx.cell.cell;

        for i in 0..ictx.param_list_len {
            match input_get(ictx, i, 0, -1) {
                -1 => (),
                1 => screen_write_mode_set(sctx, mode_flag::MODE_KCURSOR), // DECCKM
                3 => {
                    // DECCOLM
                    screen_write_cursormove(sctx, 0, 0, 1);
                    screen_write_clearscreen(sctx, ictx.cell.cell.bg as u32);
                }
                6 => {
                    // DECOM
                    screen_write_mode_set(sctx, mode_flag::MODE_ORIGIN);
                    screen_write_cursormove(sctx, 0, 0, 1);
                }
                7 => screen_write_mode_set(sctx, mode_flag::MODE_WRAP), // DECAWM
                12 => {
                    screen_write_mode_set(sctx, mode_flag::MODE_CURSOR_BLINKING);
                    screen_write_mode_set(sctx, mode_flag::MODE_CURSOR_BLINKING_SET);
                }
                25 => screen_write_mode_set(sctx, mode_flag::MODE_CURSOR), // TCEM
                1000 => {
                    screen_write_mode_clear(sctx, ALL_MOUSE_MODES);
                    screen_write_mode_set(sctx, mode_flag::MODE_MOUSE_STANDARD);
                }
                1002 => {
                    screen_write_mode_clear(sctx, ALL_MOUSE_MODES);
                    screen_write_mode_set(sctx, mode_flag::MODE_MOUSE_BUTTON);
                }
                1003 => {
                    screen_write_mode_clear(sctx, ALL_MOUSE_MODES);
                    screen_write_mode_set(sctx, mode_flag::MODE_MOUSE_ALL);
                }
                1004 => screen_write_mode_set(sctx, mode_flag::MODE_FOCUSON),
                1005 => screen_write_mode_set(sctx, mode_flag::MODE_MOUSE_UTF8),
                1006 => screen_write_mode_set(sctx, mode_flag::MODE_MOUSE_SGR),
                47 | 1047 => screen_write_alternateon(sctx, gc, 0),
                1049 => screen_write_alternateon(sctx, gc, 1),
                2004 => screen_write_mode_set(sctx, mode_flag::MODE_BRACKETPASTE),
                2031 => {
                    screen_write_mode_set(sctx, mode_flag::MODE_THEME_UPDATES);
                    if !ictx.wp.is_null() {
                        (*ictx.wp).last_theme = window_pane_get_theme(ictx.wp);
                        (*ictx.wp).flags &= !window_pane_flags::PANE_THEMECHANGED;
                    }
                }
                // Synchronized output.
                2026 => screen_write_start_sync(ictx.wp),
                _ => log_debug!(
                    "{}: unknown '{}'",
                    "input_csi_dispatch_sm_private",
                    ictx.ch as u8 as char
                ),
            }
        }
    }
}

/// Handle CSI graphics SM.
#[cfg_attr(not(feature = "sixel"), expect(unused_variables))]
#[cfg_attr(not(feature = "sixel"), expect(clippy::needless_pass_by_ref_mut))]
fn input_csi_dispatch_sm_graphics(ictx: &mut input_ctx) {
    #[cfg(feature = "sixel")]
    {
        use crate::image_sixel::SIXEL_COLOUR_REGISTERS;

        if ictx.param_list_len > 3 {
            return;
        }
        let n = input_get(ictx, 0, 0, 0);
        let m = input_get(ictx, 1, 0, 0);
        let o = input_get(ictx, 2, 0, 0);

        if n == 1 && (m == 1 || m == 2 || m == 4) {
            input_reply!(ictx, "\x1b[?{n};0;{SIXEL_COLOUR_REGISTERS}S");
        } else {
            input_reply!(ictx, "\x1b[?{n};3;{o}S");
        }
    }
}

/// Handle CSI window operations.
#[expect(unsafe_code)]
unsafe fn input_csi_dispatch_winops(ictx: &mut input_ctx) {
    unsafe {
        let s = ictx.sscreen();
        let wp = ictx.wp;
        let mut w: *mut window = null_mut();
        let x: u32 = screen_size_x(s);
        let y: u32 = screen_size_y(s);

        if !wp.is_null() {
            w = (*wp).window;
        }

        let mut n: i32;
        let mut m: i32 = 0;
        while {
            n = input_get(ictx, m as u32, 0, -1);
            n != -1
        } {
            match n {
                1 | 2 | 5 | 6 | 7 | 11 | 13 | 20 | 21 | 24 => (),
                3 | 4 | 8 => {
                    m += 1;
                    if input_get(ictx, m as u32, 0, -1) == -1 {
                        return;
                    }
                    // FALLTHROUGH
                    m += 1;
                    if input_get(ictx, m as u32, 0, -1) == -1 {
                        return;
                    }
                }
                9 | 10 => {
                    m += 1;
                    if input_get(ictx, m as u32, 0, -1) == -1 {
                        return;
                    }
                }
                14 => {
                    if !w.is_null() {
                        input_reply!(ictx, "\x1b[4;{};{}t", y * (*w).ypixel, x * (*w).xpixel);
                    }
                }
                15 => {
                    if !w.is_null() {
                        input_reply!(ictx, "\x1b[5;{};{}t", y * (*w).ypixel, x * (*w).xpixel,);
                    }
                }
                16 => {
                    if !w.is_null() {
                        input_reply!(ictx, "\x1b[6;{};{}t", (*w).ypixel, (*w).xpixel);
                    }
                }
                18 => input_reply!(ictx, "\x1b[8;{};{}t", y, x),
                19 => input_reply!(ictx, "\x1b[9;{};{}t", y, x),
                22 => {
                    m += 1;
                    match input_get(ictx, m as u32, 0, -1) {
                        -1 => return,
                        0 | 2 => screen_push_title(&mut *s),
                        _ => (),
                    }
                }
                23 => {
                    m += 1;
                    match input_get(ictx, m as u32, 0, -1) {
                        -1 => return,
                        0 | 2 => {
                            screen_pop_title(&mut *s);
                            if !wp.is_null() {
                                input_fire_pane_title_changed(
                                    pane_id_of(wp),
                                    CStr::from_ptr((*s).title_ptr().cast()).to_bytes(),
                                );
                                server_redraw_window_borders(w);
                                server_status_window(w);
                            }
                        }
                        _ => (),
                    }
                }
                _ => log_debug!(
                    "{}: unknown '{}'",
                    "input_csi_dispatch_winops",
                    ictx.ch as u8 as char
                ),
            }
            m += 1;
        }
    }
}

/// Helper for 256 colour SGR.
#[expect(unsafe_code)]
unsafe fn input_csi_dispatch_sgr_256_do(ictx: &mut input_ctx, fgbg: i32, c: i32) -> i32 {
    unsafe {
        let gc = &raw mut ictx.cell.cell;

        if c == -1 || c > 255 {
            match fgbg {
                38 => (*gc).fg = 8,
                48 => (*gc).bg = 8,
                _ => (),
            }
        } else {
            match fgbg {
                38 => (*gc).fg = c | COLOUR_FLAG_256,
                48 => (*gc).bg = c | COLOUR_FLAG_256,
                58 => (*gc).us = c | COLOUR_FLAG_256,
                _ => (),
            }
        }

        1
    }
}

/// Handle CSI SGR for 256 colours.
#[expect(unsafe_code)]
unsafe fn input_csi_dispatch_sgr_256(ictx: &mut input_ctx, fgbg: i32, i: *mut u32) {
    unsafe {
        let c = input_get(ictx, (*i) + 1, 0, -1);
        if input_csi_dispatch_sgr_256_do(ictx, fgbg, c) != 0 {
            (*i) += 1;
        }
    }
}

/// Helper for RGB colour SGR.
#[expect(unsafe_code)]
unsafe fn input_csi_dispatch_sgr_rgb_do(
    ictx: &mut input_ctx,
    fgbg: i32,
    r: i32,
    g: i32,
    b: i32,
) -> i32 {
    unsafe {
        let gc = &raw mut ictx.cell.cell;

        if r == -1 || r > 255 || g == -1 || g > 255 || b == -1 || b > 255 {
            return 0;
        }

        match fgbg {
            38 => (*gc).fg = colour_join_rgb(r as u8, g as u8, b as u8),
            48 => (*gc).bg = colour_join_rgb(r as u8, g as u8, b as u8),
            58 => (*gc).us = colour_join_rgb(r as u8, g as u8, b as u8),
            _ => (),
        }

        1
    }
}

/// Handle CSI SGR for RGB colours.
#[expect(unsafe_code)]
unsafe fn input_csi_dispatch_sgr_rgb(ictx: &mut input_ctx, fgbg: i32, i: *mut u32) {
    unsafe {
        let r = input_get(ictx, (*i) + 1, 0, -1);
        let g = input_get(ictx, (*i) + 2, 0, -1);
        let b = input_get(ictx, (*i) + 3, 0, -1);
        if input_csi_dispatch_sgr_rgb_do(ictx, fgbg, r, g, b) != 0 {
            (*i) += 3;
        }
    }
}

/// The fields of a colon list as numbers (-1 for an empty field) and how many there are. None if a
/// field is not a number, or if the list has eight fields or more: SGR does nothing then.
fn input_sgr_colon_fields(s: &[u8]) -> Option<([i32; 8], usize)> {
    let mut n = 0;
    let mut p: [i32; 8] = [-1; 8];

    for field in s.split(|&b| b == b':') {
        if !field.is_empty() {
            let number = std::str::from_utf8(field).ok()?;
            p[n] = strtonum_(number, 0, i32::MAX).ok()?;
        }
        n += 1;
        if n == p.len() {
            return None;
        }
        log_debug!("input_csi_dispatch_sgr_colon: {} = {}", n - 1, p[n - 1]);
    }
    Some((p, n))
}

/// Handle CSI SGR with a ISO parameter.
#[expect(unsafe_code)]
unsafe fn input_csi_dispatch_sgr_colon(ictx: &mut input_ctx, mut i: u32) {
    unsafe {
        let gc = &raw mut ictx.cell.cell;
        let InputParam::String(s) = &ictx.param_list[i as usize] else {
            return;
        };
        let Some((p, n)) = input_sgr_colon_fields(s) else {
            return;
        };

        if n == 0 {
            return;
        }
        if p[0] == 4 {
            if n != 2 {
                return;
            }
            match p[1] {
                0 => (*gc).attr &= !GRID_ATTR_ALL_UNDERSCORE,
                1 => {
                    (*gc).attr &= !GRID_ATTR_ALL_UNDERSCORE;
                    (*gc).attr |= grid_attr::GRID_ATTR_UNDERSCORE;
                }
                2 => {
                    (*gc).attr &= !GRID_ATTR_ALL_UNDERSCORE;
                    (*gc).attr |= grid_attr::GRID_ATTR_UNDERSCORE_2;
                }
                3 => {
                    (*gc).attr &= !GRID_ATTR_ALL_UNDERSCORE;
                    (*gc).attr |= grid_attr::GRID_ATTR_UNDERSCORE_3;
                }
                4 => {
                    (*gc).attr &= !GRID_ATTR_ALL_UNDERSCORE;
                    (*gc).attr |= grid_attr::GRID_ATTR_UNDERSCORE_4;
                }
                5 => {
                    (*gc).attr &= !GRID_ATTR_ALL_UNDERSCORE;
                    (*gc).attr |= grid_attr::GRID_ATTR_UNDERSCORE_5;
                }
                _ => (),
            }
            return;
        }
        if n < 2 || (p[0] != 38 && p[0] != 48 && p[0] != 58) {
            return;
        }
        match p[1] {
            2 => {
                if n >= 3 {
                    if n == 5 {
                        i = 2;
                    } else {
                        i = 3;
                    }
                    if n >= i as usize + 3 {
                        input_csi_dispatch_sgr_rgb_do(
                            ictx,
                            p[0],
                            p[i as usize],
                            p[i as usize + 1],
                            p[i as usize + 2],
                        );
                    }
                }
            }
            5 if n >= 3 => {
                input_csi_dispatch_sgr_256_do(ictx, p[0], p[2]);
            }
            _ => (),
        }
    }
}

/// Handle CSI SGR.
#[expect(unsafe_code)]
unsafe fn input_csi_dispatch_sgr(ictx: &mut input_ctx) {
    unsafe {
        let gc = &raw mut ictx.cell.cell;

        if ictx.param_list_len == 0 {
            memcpy__(gc, &raw const GRID_DEFAULT_CELL);
            return;
        }

        let mut i: u32 = 0;
        while i < ictx.param_list_len {
            if matches!(ictx.param_list[i as usize], InputParam::String(_)) {
                input_csi_dispatch_sgr_colon(ictx, i);
                i += 1;
                continue;
            }
            let n = input_get(ictx, i, 0, 0);
            if n == -1 {
                i += 1;
                continue;
            }

            if n == 38 || n == 48 || n == 58 {
                i += 1;
                match input_get(ictx, i, 0, -1) {
                    2 => input_csi_dispatch_sgr_rgb(ictx, n, &raw mut i),
                    5 => input_csi_dispatch_sgr_256(ictx, n, &raw mut i),
                    _ => (),
                }
                i += 1;
                continue;
            }

            match n {
                0 => {
                    let link = (*gc).link;
                    memcpy__(gc, &raw const GRID_DEFAULT_CELL);
                    (*gc).link = link;
                }
                1 => (*gc).attr |= grid_attr::GRID_ATTR_BRIGHT,
                2 => (*gc).attr |= grid_attr::GRID_ATTR_DIM,
                3 => (*gc).attr |= grid_attr::GRID_ATTR_ITALICS,
                4 => {
                    (*gc).attr &= !GRID_ATTR_ALL_UNDERSCORE;
                    (*gc).attr |= grid_attr::GRID_ATTR_UNDERSCORE;
                }
                5 | 6 => (*gc).attr |= grid_attr::GRID_ATTR_BLINK,
                7 => (*gc).attr |= grid_attr::GRID_ATTR_REVERSE,
                8 => (*gc).attr |= grid_attr::GRID_ATTR_HIDDEN,
                9 => (*gc).attr |= grid_attr::GRID_ATTR_STRIKETHROUGH,
                21 => {
                    (*gc).attr &= !GRID_ATTR_ALL_UNDERSCORE;
                    (*gc).attr |= grid_attr::GRID_ATTR_UNDERSCORE_2;
                }
                22 => (*gc).attr &= !(grid_attr::GRID_ATTR_BRIGHT | grid_attr::GRID_ATTR_DIM),
                23 => (*gc).attr &= !grid_attr::GRID_ATTR_ITALICS,
                24 => (*gc).attr &= !GRID_ATTR_ALL_UNDERSCORE,
                25 => (*gc).attr &= !grid_attr::GRID_ATTR_BLINK,
                27 => (*gc).attr &= !grid_attr::GRID_ATTR_REVERSE,
                28 => (*gc).attr &= !grid_attr::GRID_ATTR_HIDDEN,
                29 => (*gc).attr &= !grid_attr::GRID_ATTR_STRIKETHROUGH,
                30..=37 => (*gc).fg = n - 30,
                39 => (*gc).fg = 8,
                40..=47 => (*gc).bg = n - 40,
                49 => (*gc).bg = 8,
                53 => (*gc).attr |= grid_attr::GRID_ATTR_OVERLINE,
                55 => (*gc).attr &= !grid_attr::GRID_ATTR_OVERLINE,
                59 => (*gc).us = 8,
                90..=97 => (*gc).fg = n,
                100..=107 => (*gc).bg = n - 10,
                _ => (),
            }
            i += 1;
        }
    }
}

/// End of input with BEL.
fn input_end_bel(ictx: &mut input_ctx) -> i32 {
    log_debug!("input_end_bel");

    ictx.input_end = input_end_type::INPUT_END_BEL;

    0
}

/// DCS string started.
fn input_enter_dcs(ictx: &mut input_ctx) {
    log_debug!("input_enter_dcs");

    input_clear(ictx);
    input_start_ground_timer(ictx);
    ictx.flags &= !input_flags::INPUT_LAST;
}

/// Handle DECRQSS query.
#[expect(unsafe_code)]
unsafe fn input_handle_decrqss(ictx: &mut input_ctx, data: &[u8]) -> i32 {
    unsafe {
        let wp = ictx.wp;
        let s = ictx.sscreen();

        if data.len() < 3 || data[1] != b' ' || data[2] != b'q' {
            // Unrecognized DECRQSS: send DCS 0 $ r Pt ST.
            input_reply!(ictx, "\x1bP0$r\x1b\\");
            return 0;
        }

        // Cursor style query: DCS $ q SP q
        // Reply: DCS 1 $ r SP q <Ps> SP q ST
        let ps = if matches!(
            (*s).cstyle,
            screen_cursor_style::SCREEN_CURSOR_BLOCK
                | screen_cursor_style::SCREEN_CURSOR_UNDERLINE
                | screen_cursor_style::SCREEN_CURSOR_BAR
        ) {
            let blinking = (*s).mode.intersects(mode_flag::MODE_CURSOR_BLINKING);
            match (*s).cstyle {
                screen_cursor_style::SCREEN_CURSOR_BLOCK => {
                    if blinking {
                        1
                    } else {
                        2
                    }
                }
                screen_cursor_style::SCREEN_CURSOR_UNDERLINE => {
                    if blinking {
                        3
                    } else {
                        4
                    }
                }
                _ => {
                    if blinking {
                        5
                    } else {
                        6
                    }
                }
            }
        } else {
            // No explicit runtime style: fall back to the configured cursor-style option (integer
            // Ps 0..6). Pane options inherit.
            let oo = if !wp.is_null() {
                (*wp).options_ptr()
            } else {
                global_w_options()
            };
            let opt_ps = options_get_number_(oo, "cursor-style");

            // Sanity clamp: valid Ps are 0..6 per DECSCUSR.
            if !(0..=6).contains(&opt_ps) {
                0
            } else {
                opt_ps
            }
        };

        log_debug!(
            "input_handle_decrqss: DECRQSS cursor -> Ps={} (cstyle={} mode={:#x})",
            ps,
            (*s).cstyle as i32,
            (*s).mode.bits()
        );

        input_reply!(ictx, "\x1bP1$r q{} q\x1b\\", ps);
        0
    }
}

/// DCS terminator (ST) received. The handler reads the string that was collected as bytes, so the
/// string leaves the parser for the call.
#[expect(unsafe_code)]
unsafe fn input_dcs_dispatch(ictx: &mut input_ctx) -> i32 {
    let buf = std::mem::take(&mut ictx.input_buf);
    // SAFETY: the caller gives a parser with a started screen write context.
    let rc = unsafe { input_dcs_bytes(ictx, buf.split_last().map_or(&[][..], |(_, s)| s)) };
    ictx.input_buf = buf;
    rc
}

/// DCS terminator (ST) received, with the string that was collected.
#[expect(unsafe_code)]
unsafe fn input_dcs_bytes(ictx: &mut input_ctx, data: &[u8]) -> i32 {
    unsafe {
        let func = "input_dcs_dispatch";

        let wp = ictx.wp;
        let len = data.len();

        let oo = if wp.is_null() {
            global_w_options()
        } else {
            (*wp).options_ptr()
        };

        if ictx.flags.intersects(input_flags::INPUT_DISCARD) {
            log_debug!("{}: {} bytes (discard)", func, len);
            return 0;
        }

        // DCS sequences with intermediate byte '$' (includes DECRQSS). DCS '$' is currently only
        // used by DECRQSS: DCS $ q Pt ST.
        if ictx.interm_len == 1 && ictx.interm_buf[0] == b'$' && data.first() == Some(&b'q') {
            return input_handle_decrqss(ictx, data);
        }

        #[cfg(feature = "sixel")]
        {
            use crate::image_sixel::sixel_parse;
            use crate::screen_write::screen_write_sixelimage;

            if !wp.is_null() && data.first() == Some(&b'q') && ictx.interm_len == 0 {
                let w = (*wp).window;
                if input_split(&mut *ictx).is_err() {
                    return 0;
                }
                let p2 = input_get(ictx, 1, 0, 0).max(0) as u32;
                if let Some(si) = sixel_parse(data, p2, (*w).xpixel, (*w).ypixel) {
                    screen_write_sixelimage(ictx.sctx(), si, ictx.cell.cell.bg as _);
                }
            }
        }

        let allow_passthrough = options_get_number_(oo, "allow-passthrough");
        if allow_passthrough == 0 {
            return 0;
        }
        log_debug!("{}: \"{}\"", func, _b(data));

        if let Some(rest) = data.strip_prefix(b"tmux;") {
            screen_write_rawstring(
                ictx.sctx(),
                rest.as_ptr().cast_mut(), // read only
                rest.len() as u32,
                (allow_passthrough == 2) as i32,
            );
        }

        0
    }
}

/// OSC string started.
fn input_enter_osc(ictx: &mut input_ctx) {
    log_debug!("input_enter_osc");

    input_clear(ictx);
    input_start_ground_timer(ictx);
    ictx.flags &= !input_flags::INPUT_LAST;
}

/// Fire the event for a new title of a pane, with the title that was set.
pub(crate) fn input_fire_pane_title_changed(wp: PaneId, title: &[u8]) {
    let mut ep = events_pane_payload(wp);
    event_payload_set_string(&mut ep, "new_title", title);
    events_fire("pane-title-changed", ep);
}

/// OSC terminator (ST) received.
#[expect(unsafe_code)]
unsafe fn input_exit_osc(ictx: &mut input_ctx) {
    if ictx.flags.intersects(input_flags::INPUT_DISCARD) {
        return;
    }
    // The handlers read the string that was collected as bytes, so the string leaves the parser
    // for the call.
    let buf = std::mem::take(&mut ictx.input_buf);
    // SAFETY: the caller gives a parser with a started screen write context.
    unsafe { input_osc_bytes(ictx, buf.split_last().map_or(&[][..], |(_, s)| s)) };
    ictx.input_buf = buf;
}

/// OSC terminator (ST) received, with the string that was collected: the number of the sequence,
/// then (after a semicolon, or nothing) the argument.
#[expect(unsafe_code)]
unsafe fn input_osc_bytes(ictx: &mut input_ctx, data: &[u8]) {
    unsafe {
        let wp = ictx.wp;

        if !data.first().is_some_and(u8::is_ascii_digit) {
            return;
        }

        log_debug!(
            "{}: \"{}\" (end {})",
            "input_exit_osc",
            _b(data),
            if ictx.input_end == input_end_type::INPUT_END_ST {
                "ST"
            } else {
                "BEL"
            }
        );

        let digits = data.iter().take_while(|b| b.is_ascii_digit()).count();
        let option = data[..digits].iter().fold(0u32, |option, b| {
            option.saturating_mul(10).saturating_add((b - b'0') as u32)
        });
        let p = match data.get(digits) {
            Some(b';') => &data[digits + 1..],
            None => &[][..],
            Some(_) => return,
        };

        match option {
            0 | 2 => {
                if !wp.is_null()
                    && options_get_number_((*wp).options_ptr(), "allow-set-title") != 0
                    && screen_set_title(&mut *ictx.sscreen(), p, true)
                {
                    input_fire_pane_title_changed(pane_id_of(wp), p);
                    server_redraw_window_borders((*wp).window);
                    server_status_window((*wp).window);
                }
            }
            4 => input_osc_4(ictx, p),
            7 => {
                if !wp.is_null() && screen_set_path(&mut *ictx.sscreen(), p, true) {
                    server_redraw_window_borders((*wp).window);
                    server_status_window((*wp).window);
                }
            }
            8 => input_osc_8(ictx, p),
            9 => input_osc_9(ictx, p),
            10 => input_osc_10(ictx, p),
            11 => input_osc_11(ictx, p),
            12 => input_osc_12(ictx, p),
            52 => input_osc_52(ictx, p),
            104 => input_osc_104(ictx, p),
            110 => input_osc_110(ictx, p),
            111 => input_osc_111(ictx, p),
            112 => input_osc_112(ictx, p),
            133 => input_osc_133(ictx, p),
            7501 => input_osc_7501(ictx, p),
            _ => log_debug!("{}: unknown '{}'", "input_exit_osc", option),
        }
    }
}

/// APC string started.
fn input_enter_apc(ictx: &mut input_ctx) {
    log_debug!("input_enter_apc");

    input_clear(ictx);
    input_start_ground_timer(ictx);
    ictx.flags &= !input_flags::INPUT_LAST;
}

/// APC terminator (ST) received.
#[expect(unsafe_code)]
unsafe fn input_exit_apc(ictx: &mut input_ctx) {
    if ictx.flags.intersects(input_flags::INPUT_DISCARD) {
        return;
    }
    let buf = std::mem::take(&mut ictx.input_buf);
    // SAFETY: the caller gives a parser with a started screen write context.
    unsafe { input_apc_bytes(ictx, buf.split_last().map_or(&[][..], |(_, s)| s)) };
    ictx.input_buf = buf;
}

/// APC terminator (ST) received, with the string that was collected: it is the title.
#[expect(unsafe_code)]
unsafe fn input_apc_bytes(ictx: &mut input_ctx, title: &[u8]) {
    unsafe {
        let wp = ictx.wp;

        log_debug!("input_exit_apc: \"{}\"", _b(title));

        if !wp.is_null()
            && options_get_number_((*wp).options_ptr(), "allow-set-title") != 0
            && screen_set_title(&mut *ictx.sscreen(), title, true)
        {
            input_fire_pane_title_changed(pane_id_of(wp), title);
            server_redraw_window_borders((*wp).window);
            server_status_window((*wp).window);
        }
    }
}

/// Rename string started.
fn input_enter_rename(ictx: &mut input_ctx) {
    log_debug!("input_enter_rename");

    input_clear(ictx);
    input_start_ground_timer(ictx);
    ictx.flags &= !input_flags::INPUT_LAST;
}

/// Rename terminator (ST) received.
#[expect(unsafe_code)]
unsafe fn input_exit_rename(ictx: &mut input_ctx) {
    unsafe {
        let wp = ictx.wp;

        if wp.is_null() {
            return;
        }
        if ictx.flags.intersects(input_flags::INPUT_DISCARD) {
            return;
        }
        if options_get_number_((*ictx.wp).options_ptr(), "allow-rename") == 0 {
            return;
        }
        log_debug!(
            "{}: \"{}\"",
            "input_exit_rename",
            _s(ictx.input_buf.as_ptr())
        );

        if !utf8_isvalid(CStr::from_ptr(ictx.input_buf.as_ptr().cast()).to_bytes()) {
            return;
        }
        let w = (*wp).window;

        if ictx.input_len() == 0 {
            if let Some(o) = NonNull::new(options_get_only((*w).options_ptr(), "automatic-rename"))
            {
                _ = options_remove_or_default(o.as_ptr(), None);
            }
            if options_get_number_((*w).options_ptr(), "automatic-rename") == 0 {
                window_set_name(w, c!(""), true);
            }
        } else {
            options_set_number((*w).options_ptr(), "automatic-rename", 0);
            window_set_name(w, ictx.input_buf.as_ptr(), true);
        }
        server_redraw_window_borders(w);
        server_status_window(w);
    }
}

/// Open UTF-8 character.
#[expect(unsafe_code)]
unsafe fn input_top_bit_set(ictx: &mut input_ctx) -> i32 {
    unsafe {
        let sctx = ictx.sctx();
        let ud = &raw mut ictx.utf8data;

        ictx.flags &= !input_flags::INPUT_LAST;

        if ictx.utf8started == 0 {
            ictx.utf8started = 1;
            if utf8_open(&mut *ud, ictx.ch as u8) != utf8_state::UTF8_MORE {
                input_stop_utf8(ictx);
            }
            return 0;
        }

        match utf8_append(&mut *ud, ictx.ch as u8) {
            utf8_state::UTF8_MORE => return 0,
            utf8_state::UTF8_ERROR => {
                input_stop_utf8(ictx);
                return 0;
            }
            utf8_state::UTF8_DONE => (),
        }
        ictx.utf8started = 0;

        // log_debug!("input_top_bit_set {} '%*s' (width {})", (*ud).size, (int)(*ud).size, (*ud).data, (*ud).width);

        utf8_copy(&mut ictx.cell.cell.data, &*ud);
        screen_write_collect_add(sctx, &raw mut ictx.cell.cell);

        utf8_copy(&mut ictx.last, &ictx.cell.cell.data);
        ictx.flags |= input_flags::INPUT_LAST;

        0
    }
}

/// Reply to a colour request.
#[expect(unsafe_code)]
unsafe fn input_osc_colour_reply(
    ictx: &mut input_ctx,
    add: bool,
    n: u32,
    idx: i32,
    mut c: i32,
    end_type: input_end_type,
) {
    unsafe {
        if c != -1 {
            c = colour_force_rgb(c);
        }
        if c == -1 {
            return;
        }
        let (r, g, b) = colour_split_rgb(c);

        let end = if end_type == input_end_type::INPUT_END_BEL {
            c!("\x07")
        } else {
            c!("\x1b\\")
        };

        if n == 4 {
            input_reply_(
                ictx,
                add,
                format_args!(
                    "\x1b]{};{};rgb:{:02x}{:02x}/{:02x}{:02x}/{:02x}{:02x}{}",
                    n,
                    idx,
                    r,
                    r,
                    g,
                    g,
                    b,
                    b,
                    _s(end),
                ),
            );
        } else {
            input_reply_(
                ictx,
                add,
                format_args!(
                    "\x1b]{};rgb:{:02x}{:02x}/{:02x}{:02x}/{:02x}{:02x}{}",
                    n,
                    r,
                    r,
                    g,
                    g,
                    b,
                    b,
                    _s(end),
                ),
            );
        }
    }
}

/// Handle the OSC 4 sequence for setting (multiple) palette entries.
#[expect(unsafe_code)]
unsafe fn input_osc_4(ictx: &mut input_ctx, p: &[u8]) {
    unsafe {
        let mut c;
        let mut bad = false;
        let mut redraw = false;

        let mut rest = Some(p);
        while let Some(s) = rest.filter(|s| !s.is_empty()) {
            let (idx, used) = input_strtol(s);

            let after = &s[used..];
            if after.first() != Some(&b';') {
                bad = true;
                break;
            }
            if !(0..256).contains(&idx) {
                bad = true;
                break;
            }

            // The colour is up to the next semicolon, and the next entry follows it.
            let after = &after[1..];
            let (token, next) = match after.iter().position(|&b| b == b';') {
                Some(i) => (&after[..i], Some(&after[i + 1..])),
                None => (after, None),
            };
            rest = next;
            if token == b"?" {
                c = colour_palette_get(ptr_to_ref(ictx.palette), idx as i32 | COLOUR_FLAG_256);
                if c != -1 {
                    input_osc_colour_reply(ictx, true, 4, idx as i32, c, ictx.input_end);
                    continue;
                }
                input_add_request(ictx, input_request_type::INPUT_REQUEST_PALETTE, idx as i32);
                continue;
            }
            c = colour_parse_x11(token);
            if c == -1 {
                continue;
            }
            if colour_palette_set(ptr_to_mut_ref(ictx.palette), idx as i32, c) != 0 {
                redraw = true;
            }
        }
        if bad {
            log_debug!("bad OSC 4: {}", _b(p));
        }
        if redraw {
            screen_write_fullredraw(ictx.sctx());
        }
    }
}

/// Read a decimal number from the start of `s` as C `strtol` with base 10 does: it skips the white
/// space before it, takes a sign, saturates at the ends of the range, and gives the number of bytes
/// that it used (none if there are no digits).
fn input_strtol(s: &[u8]) -> (i64, usize) {
    let mut i = s
        .iter()
        .take_while(|b| b.is_ascii_whitespace() || **b == 0x0b)
        .count();
    let negative = match s.get(i) {
        Some(b'-') => {
            i += 1;
            true
        }
        Some(b'+') => {
            i += 1;
            false
        }
        _ => false,
    };
    let digits = s[i..].iter().take_while(|b| b.is_ascii_digit()).count();
    if digits == 0 {
        return (0, 0);
    }
    let mut n: i64 = 0;
    for &d in &s[i..i + digits] {
        let d = i64::from(d - b'0');
        n = if negative {
            n.saturating_mul(10).saturating_sub(d)
        } else {
            n.saturating_mul(10).saturating_add(d)
        };
    }
    (n, i + digits)
}

/// Handle the OSC 8 sequence for embedding hyperlinks.
#[expect(unsafe_code)]
unsafe fn input_osc_8(ictx: &mut input_ctx, p: &[u8]) {
    unsafe {
        let hl: Option<HyperlinksId> = (*ictx.sscreen()).hyperlinks;
        let gc = &raw mut ictx.cell.cell;

        let mut id: Option<&[u8]> = None;

        'bad: {
            let mut start = p;
            let mut uri = None;
            while let Some(end) = start.iter().position(|&b| b == b':' || b == b';') {
                if end >= 4 && start.starts_with(b"id=") {
                    if id.is_some() {
                        break 'bad;
                    }
                    id = Some(&start[3..end]);
                }

                // The first ; is the end of parameters and start of the URI.
                if start[end] == b';' {
                    uri = Some(&start[end + 1..]);
                    break;
                }
                start = &start[end + 1..];
            }
            let Some(uri) = uri else {
                break 'bad;
            };
            if uri.is_empty() {
                (*gc).link = 0;
                return;
            }
            (*gc).link = hl.map_or(0, |hl| hyperlinks_put(hl, uri, id));
            match id {
                None => log_debug!("hyperlink (anonymous) {} = {}", _b(uri), (*gc).link),
                Some(id) => log_debug!("hyperlink (id={}) {} = {}", _b(id), _b(uri), (*gc).link),
            }
            return;
        }
        // bad:
        log_debug!("bad OSC 8 {}", _b(p));
    }
}

/// Set the progress bar of the screen and redraw the borders and the status line.
#[expect(unsafe_code)]
unsafe fn input_set_progress_bar(ictx: &mut input_ctx, state: progress_bar_state, p: i32) {
    unsafe {
        screen_set_progress_bar(&mut *ictx.sscreen(), state, p);
        if !ictx.wp.is_null() {
            server_redraw_window_borders((*ictx.wp).window);
            server_status_window((*ictx.wp).window);
        }
    }
}

/// Parse the argument of OSC 9 as a progress bar: `4;state[;progress]`. The state is 0 to 4 and
/// the progress 0 to 100 (-1 if it is not there). None if it is not a progress bar or is bad.
fn input_osc_9_parse(p: &[u8]) -> Option<(progress_bar_state, i32)> {
    let rest = p.strip_prefix(b"4")?;
    if rest.is_empty() || rest == b";" {
        return None;
    }
    let (&digit, rest) = rest.strip_prefix(b";")?.split_first()?;
    let state = match digit {
        b'0' => progress_bar_state::PROGRESS_BAR_HIDDEN,
        b'1' => progress_bar_state::PROGRESS_BAR_NORMAL,
        b'2' => progress_bar_state::PROGRESS_BAR_ERROR,
        b'3' => progress_bar_state::PROGRESS_BAR_INDETERMINATE,
        b'4' => progress_bar_state::PROGRESS_BAR_PAUSED,
        _ => return None,
    };
    if rest.is_empty() || rest == b";" {
        return Some((state, -1));
    }

    let digits = rest.strip_prefix(b";")?;
    let mut progress: i32 = 0;
    for &d in digits {
        if !d.is_ascii_digit() || progress > 100 {
            return None;
        }
        progress = progress * 10 + i32::from(d - b'0');
    }
    if progress > 100 {
        return None;
    }
    Some((state, progress))
}

/// Handle the OSC 9;4 sequence for progress bars.
#[expect(unsafe_code)]
unsafe fn input_osc_9(ictx: &mut input_ctx, arg: &[u8]) {
    match input_osc_9_parse(arg) {
        Some((state, progress)) => unsafe { input_set_progress_bar(ictx, state, progress) },
        None => log_debug!("bad OSC 9;4 {}", String::from_utf8_lossy(arg)),
    }
}

/// Handle the OSC 10 sequence for setting and querying foreground colour.
#[expect(unsafe_code)]
unsafe fn input_osc_10(ictx: &mut input_ctx, p: &[u8]) {
    unsafe {
        let wp = ictx.wp;
        let mut defaults: grid_cell = zeroed();
        let mut c;

        if p == b"?" {
            if wp.is_null() {
                return;
            }
            c = window_pane_get_fg_control_client(wp);
            if c == -1 {
                tty_default_colours(&raw mut defaults, wp, null_mut());
                if COLOUR_DEFAULT(defaults.fg) {
                    c = window_pane_get_fg(wp);
                } else {
                    c = defaults.fg;
                }
            }
            input_osc_colour_reply(ictx, true, 10, 0, c, ictx.input_end);
            return;
        }

        c = colour_parse_x11(p);
        if c == -1 {
            log_debug!("bad OSC 10: {}", _b(p));
            return;
        }
        if !ictx.palette.is_null() {
            (*ictx.palette).fg = c;
            if !wp.is_null() {
                (*wp).flags |= window_pane_flags::PANE_STYLECHANGED;
            }
            screen_write_fullredraw(ictx.sctx());
        }
    }
}

/// Handle the OSC 110 sequence for resetting foreground colour.
#[expect(unsafe_code)]
unsafe fn input_osc_110(ictx: &mut input_ctx, p: &[u8]) {
    unsafe {
        let wp = ictx.wp;

        if !p.is_empty() {
            return;
        }

        if !ictx.palette.is_null() {
            (*ictx.palette).fg = 8;
            if !wp.is_null() {
                (*wp).flags |= window_pane_flags::PANE_STYLECHANGED;
            }
            screen_write_fullredraw(ictx.sctx());
        }
    }
}

/// Handle the OSC 11 sequence for setting and querying background colour.
#[expect(unsafe_code)]
unsafe fn input_osc_11(ictx: &mut input_ctx, p: &[u8]) {
    unsafe {
        let wp = ictx.wp;

        if p == b"?" {
            if wp.is_null() {
                return;
            }
            input_osc_colour_reply(ictx, true, 11, 0, window_pane_get_bg(wp), ictx.input_end);
            return;
        }

        let c = colour_parse_x11(p);
        if c == -1 {
            log_debug!("bad OSC 11: {}", _b(p));
            return;
        }
        if !ictx.palette.is_null() {
            (*ictx.palette).bg = c;
            if !wp.is_null() {
                (*wp).flags |=
                    window_pane_flags::PANE_STYLECHANGED | window_pane_flags::PANE_THEMECHANGED;
            }
            screen_write_fullredraw(ictx.sctx());
        }
    }
}

/// Handle the OSC 111 sequence for resetting background colour.
#[expect(unsafe_code)]
unsafe fn input_osc_111(ictx: &mut input_ctx, p: &[u8]) {
    unsafe {
        let wp = ictx.wp;

        if !p.is_empty() {
            return;
        }
        if !ictx.palette.is_null() {
            (*ictx.palette).bg = 8;
            if !wp.is_null() {
                (*wp).flags |=
                    window_pane_flags::PANE_STYLECHANGED | window_pane_flags::PANE_THEMECHANGED;
            }
            screen_write_fullredraw(ictx.sctx());
        }
    }
}

/// Handle the OSC 12 sequence for setting and querying cursor colour.
#[expect(unsafe_code)]
unsafe fn input_osc_12(ictx: &mut input_ctx, p: &[u8]) {
    unsafe {
        let wp = ictx.wp;
        let mut c;

        if p == b"?" {
            if !wp.is_null() {
                c = (*ictx.sscreen()).ccolour;
                if c == -1 {
                    c = (*ictx.sscreen()).default_ccolour;
                }
                input_osc_colour_reply(ictx, true, 12, 0, c, ictx.input_end);
            }
            return;
        }

        c = colour_parse_x11(p);
        if c == -1 {
            log_debug!("bad OSC 12: {}", _b(p));
            return;
        }
        screen_set_cursor_colour(&mut *ictx.sscreen(), c);
    }
}

/// Handle the OSC 112 sequence for resetting cursor colour.
#[expect(unsafe_code)]
unsafe fn input_osc_112(ictx: &mut input_ctx, p: &[u8]) {
    unsafe {
        if p.is_empty() {
            // no arguments allowed
            screen_set_cursor_colour(&mut *ictx.sscreen(), -1);
        }
    }
}

/// Fire an OSC 133 command event, with the status, the times and the duration of the command.
#[expect(unsafe_code)]
unsafe fn input_fire_command_event(wp: *mut window_pane, name: &str) {
    unsafe {
        let tstart = (*wp).cmd_start_time;
        let tend = (*wp).cmd_end_time;
        let mut ep = event_payload_create();
        let mut fs = cmd_find_state::default();

        cmd_find_from_pane(&raw mut fs, wp, cmd_find_flags::empty());
        event_payload_set_target(&mut ep, &fs);
        if !fs.s_ptr().is_null() {
            event_payload_set_session(&mut ep, "session", fs.s_ptr());
        }
        if !fs.wl_ptr().is_null() {
            event_payload_set_int(&mut ep, "window_index", (*fs.wl_ptr()).idx);
        }
        event_payload_set_window(&mut ep, "window", (*wp).window);
        event_payload_set_pane(&mut ep, "pane", wp);

        if (*wp).cmd_status != -1 {
            event_payload_set_int(&mut ep, "command_status", (*wp).cmd_status);
        }
        if tstart != 0 {
            event_payload_set_time(&mut ep, "command_start_time", tstart);
        }
        if tend != 0 {
            event_payload_set_time(&mut ep, "command_end_time", tend);
        }

        if tstart != 0 {
            let mut end = if (*wp).flags.intersects(window_pane_flags::PANE_CMDRUNNING) {
                libc::time(null_mut())
            } else {
                tend
            };
            if end < tstart {
                end = tstart;
            }
            // C converts the time_t to an unsigned int, which wraps.
            event_payload_set_uint(&mut ep, "command_duration", (end - tstart) as u32);
        }

        events_fire(name, ep);
    }
}

/// Parse the OSC 133 D exit status.
fn input_osc_133_exit_status(s: &[u8]) -> i32 {
    if s.get(1) != Some(&b';') || s.len() < 3 {
        return 0;
    }
    let arg = &s[2..];
    let arg = &arg[..arg.iter().position(|&b| b == b';').unwrap_or(arg.len())];
    if arg.is_empty() || arg.contains(&b'=') {
        return 0;
    }
    match std::str::from_utf8(arg).map(|arg| crate::compat::strtonum_(arg, 0, 255)) {
        Ok(Ok(status)) => status,
        _ => 255,
    }
}

/// Handle the OSC 133 sequence.
#[expect(unsafe_code)]
unsafe fn input_osc_133(ictx: &mut input_ctx, p: &[u8]) {
    unsafe {
        let wp = ictx.wp;
        let s = ictx.sscreen();
        let gd = screen_grid(s);
        let line = (*s).cy + (*gd).hsize;
        let mut gl = null_mut();

        if line < (*gd).hsize + (*gd).sy {
            gl = grid_get_line(&mut *gd, line);
        }

        match p.first().copied().unwrap_or(0) {
            b'A' | b'N' => {
                if !gl.is_null() {
                    (*gl).osc133_data = osc133_data::default();
                    (*gl).osc133_data.prompt_col = (*s).cx as u16;
                    (*gl).flags |= grid_line_flag::START_PROMPT;
                }
                if !wp.is_null() {
                    (*wp).last_prompt_time = libc::time(null_mut());
                    events_fire_pane("pane-shell-prompt", pane_id_of(wp));
                }
            }
            b'P' => {
                if !gl.is_null() {
                    match p.windows(4).position(|w| w == b";k=s") {
                        Some(i) if matches!(p.get(i + 4), None | Some(b';')) => {
                            (*gl).flags |= grid_line_flag::SECOND_PROMPT;
                        }
                        _ => (*gl).flags |= grid_line_flag::START_PROMPT,
                    }
                    (*gl).osc133_data.prompt_col = (*s).cx as u16;
                }
            }
            b'B' | b'I' => {
                if !gl.is_null() {
                    (*gl).flags |= grid_line_flag::START_COMMAND;
                    (*gl).osc133_data.cmd_col = (*s).cx as u16;
                }
            }
            b'C' => {
                if !gl.is_null() {
                    (*gl).flags |= grid_line_flag::START_OUTPUT;
                    (*gl).osc133_data.out_start_col = (*s).cx as u16;
                }
                if !wp.is_null() {
                    (*wp).cmd_start_time = libc::time(null_mut());
                    (*wp).cmd_end_time = 0;
                    (*wp).flags |= window_pane_flags::PANE_CMDRUNNING;
                    (*wp).cmd_status = -1;
                    input_fire_command_event(wp, "pane-command-started");
                }
            }
            b'D' => {
                let status = input_osc_133_exit_status(p);
                if !wp.is_null() {
                    (*wp).cmd_end_time = libc::time(null_mut());
                    (*wp).flags &= !window_pane_flags::PANE_CMDRUNNING;
                    (*wp).cmd_status = status;
                    input_fire_command_event(wp, "pane-command-finished");
                }
                if !gl.is_null() {
                    (*gl).flags |= grid_line_flag::END_OUTPUT;
                    (*gl).osc133_data.out_end_col = (*s).cx as u16;
                    (*gl).osc133_data.exit_status = status as u8;
                }
            }
            _ => (),
        }
    }
}

/// Handle the OSC 7501 sequence (Program Status, retmux only): "?" asks if the terminal knows the
/// protocol, and the reply is the same query with the terminator of the query (all five states
/// and all three kinds). Else the program reports its state to the agents of the pane.
#[expect(unsafe_code)]
unsafe fn input_osc_7501(ictx: &mut input_ctx, payload: &[u8]) {
    // SAFETY: the pane is null or valid.
    unsafe {
        if payload == b"?" {
            let end = if ictx.input_end == input_end_type::INPUT_END_BEL {
                c!("\x07")
            } else {
                c!("\x1b\\")
            };
            input_reply_(ictx, true, format_args!("\x1b]7501;?{}", _s(end)));
        } else if !ictx.wp.is_null() {
            agents_program_status(ictx.wp, payload);
        }
    }
}

/// Handle OSC 52 reply.
#[expect(unsafe_code)]
unsafe fn input_osc_52_reply(ictx: &mut input_ctx, clip: u8) {
    unsafe {
        let state = options_get_number_(global_options(), "get-clipboard");
        if state == 0 {
            return;
        }
        if state == 1 {
            let pb = paste_get_top(null_mut());
            if pb.is_null() {
                return;
            }
            let mut len: usize = 0;
            let buf = paste_buffer_data(pb, &raw mut len);
            if ictx.input_end == input_end_type::INPUT_END_BEL {
                input_reply_clipboard(ictx.owner, buf, len, b"\x07", clip);
            } else {
                input_reply_clipboard(ictx.owner, buf, len, b"\x1b\\", clip);
            }
            return;
        }
        input_add_request(
            ictx,
            input_request_type::INPUT_REQUEST_CLIPBOARD,
            ictx.input_end as i32,
        );
    }
}

/// Parse and decode OSC 52 clipboard data. Returns None on failure or if handled as a query. On
/// success, returns the decoded data and its length (the caller owns the allocation) and fills
/// clip.
#[expect(unsafe_code)]
unsafe fn input_osc_52_parse(
    ictx: &mut input_ctx,
    p: &[u8],
    clip: &mut [u8; 13],
) -> Option<(*mut u8, i32)> {
    let __func__ = "input_osc_52_parse";

    unsafe {
        let allow = b"cpqs01234567";
        let mut j = 0;

        if options_get_number_(global_options(), "set-clipboard") != 2 {
            return None;
        }

        // The clipboards are before the first semicolon, and the data is after it.
        let semi = p.iter().position(|&b| b == b';')?;
        let end = &p[semi + 1..];
        if end.is_empty() {
            return None;
        }
        log_debug!("{}: {}", __func__, _b(end));

        for &b in &p[..=semi] {
            if allow.contains(&b) && !clip[..j].contains(&b) {
                clip[j] = b;
                j += 1;
            }
        }
        // log_debug("%s: %.*s %s", __func__, (int)(end - p - 1), p, clip);

        if end == b"?" {
            input_osc_52_reply(ictx, clip[0]);
            return None;
        }

        let decoded = b64_pton(end)?;
        let outlen = decoded.len() as i32;
        Some((xstrdup_bytes(&decoded).as_ptr(), outlen))
    }
}

/// Handle the OSC 52 sequence for setting the clipboard.
#[expect(unsafe_code)]
unsafe fn input_osc_52(ictx: &mut input_ctx, p: &[u8]) {
    unsafe {
        let wp = ictx.wp;
        let mut clip: [u8; 13] = [0; 13];

        let Some((out, outlen)) = input_osc_52_parse(ictx, p, &mut clip) else {
            return;
        };

        if wp.is_null() {
            // Popup window.
            if ictx.c.is_null() {
                free_(out);
                return;
            }
            tty_set_selection(&raw mut (*ictx.c).tty, clip.as_ptr(), out, outlen as usize);
            paste_add(null(), out, outlen as usize);
        } else {
            // Normal window.
            let mut ctx = screen_write_start_pane(wp, null_mut());
            screen_write_setselection(&raw mut ctx, clip.as_ptr(), out, outlen as u32);
            screen_write_stop(&raw mut ctx);
            events_fire_pane("pane-set-clipboard", pane_id_of(wp));
            paste_add(null(), out, outlen as usize);
        }
    }
}

/// Handle the OSC 104 sequence for unsetting (multiple) palette entries.
#[expect(unsafe_code)]
unsafe fn input_osc_104(ictx: &mut input_ctx, p: &[u8]) {
    unsafe {
        let mut bad = false;
        let mut redraw = false;

        if p.is_empty() {
            colour_palette_clear(NonNull::new(ictx.palette).map(|e| &mut *e.as_ptr()));
            screen_write_fullredraw(ictx.sctx());
            return;
        }

        let mut s = p;
        while !s.is_empty() {
            let (idx, used) = input_strtol(s);
            s = &s[used..];
            if !s.is_empty() && s[0] != b';' {
                bad = true;
                break;
            }
            if !(0..256).contains(&idx) {
                bad = true;
                break;
            }
            if colour_palette_set(ptr_to_mut_ref(ictx.palette), idx as i32, -1) != 0 {
                redraw = true;
            }
            if let Some(rest) = s.strip_prefix(b";") {
                s = rest;
            }
        }
        if bad {
            log_debug!("bad OSC 104: {}", _b(p));
        }
        if redraw {
            screen_write_fullredraw(ictx.sctx());
        }
    }
}

#[expect(unsafe_code)]
pub unsafe fn input_reply_clipboard(
    owner: InputOwner,
    buf: *const u8,
    len: usize,
    end: &[u8],
    clip: u8,
) {
    let mut reply = b"\x1b]52;".to_vec();

    let mut encoded = Vec::new();
    if !buf.is_null() && len != 0 {
        if len >= (i32::MAX as usize * 3 / 4) - 1 {
            return;
        }
        // SAFETY: the caller gives len bytes at buf.
        encoded = b64_ntop(unsafe { std::slice::from_raw_parts(buf, len) });
    }

    if clip != 0 {
        reply.push(clip);
    }
    reply.push(b';');
    reply.extend_from_slice(&encoded);
    reply.extend_from_slice(end);
    input_write(owner, &reply);
}

/// Write a reply to what the owner of the parser reads from: the pty of a pane or the job of a
/// popup. A view mode has no program to write to, and an owner that is gone gets nothing.
fn input_write(owner: InputOwner, reply: &[u8]) {
    match owner {
        InputOwner::Pane(id) => window_pane_write_id(id, reply),
        InputOwner::Popup(id) => {
            if let Some(Some(job)) = with_state(|st| st.popups.with(id, |pd| pd.job)) {
                job_write_id(job, reply);
            }
        }
        InputOwner::Copy(_) => (),
    }
}

/// Set input buffer size.
pub fn input_set_buffer_size(buffer_size: usize) {
    log_debug!(
        "input_set_buffer_size: {} -> {}",
        INPUT_BUFFER_SIZE.load(Ordering::Relaxed),
        buffer_size,
    );
    INPUT_BUFFER_SIZE.store(buffer_size, Ordering::Relaxed);
}

/// The request timer of a pane fired: remove the requests that are too old.
#[expect(unsafe_code)]
extern "C-unwind" fn input_request_timer_pane(_fd: c_int, _events: c_short, arg: *mut c_void) {
    if let Some(ictx) = input_of_pane(id_from_bits(arg)) {
        // SAFETY: the pane holds the parser and keeps it where it is. The loop calls a timer with
        // no scope of a table open.
        unsafe { input_request_timer_callback(&mut *ictx) };
    }
}

/// Request timer. Remove any requests that are too old.
#[expect(unsafe_code)]
unsafe fn input_request_timer_callback(ictx: &mut input_ctx) {
    unsafe {
        let t = get_timer();

        for id in ictx.requests.clone() {
            let Some(ir) = input_request_fields(id) else {
                continue;
            };
            if ir.t >= t.saturating_sub(INPUT_REQUEST_TIMEOUT) {
                continue;
            }
            if ir.type_ == input_request_type::INPUT_REQUEST_QUEUE {
                input_send_queued_reply(ictx, id);
            }
            input_free_request_in(ictx, id);
        }
        if !ictx.requests.is_empty() {
            input_start_request_timer(ictx);
        }
    }
}

/// The fields of a request that a reader needs (a copy: the request is not borrowed).
#[derive(Clone, Copy)]
struct InputRequestFields {
    type_: input_request_type,
    idx: i32,
    t: u64,
    end: input_end_type,
    owner: InputOwner,
}

fn input_request_fields(id: RequestId) -> Option<InputRequestFields> {
    with_state(|st| {
        st.requests.with(id, |ir| InputRequestFields {
            type_: ir.type_,
            idx: ir.idx,
            t: ir.t,
            end: ir.end,
            owner: ir.owner,
        })
    })
}

/// Send the reply that the request `id` holds (type `INPUT_REQUEST_QUEUE`).
fn input_send_queued_reply(ictx: &input_ctx, id: RequestId) {
    let data = with_state(|st| st.requests.with_mut(id, |ir| ir.data.take())).flatten();
    if let Some(data) = data {
        input_send_reply(ictx, &data);
    }
}

/// The parser of an owner, if the owner has one (the owner holds it at the same address).
fn input_of_owner(owner: InputOwner) -> Option<*mut input_ctx> {
    match owner {
        InputOwner::Pane(id) => input_of_pane(id),
        InputOwner::Popup(id) => input_of_popup(id),
        InputOwner::Copy(id) => window_copy_input_ptr(id),
    }
}

/// Start the request timer.
fn input_start_request_timer(ictx: &input_ctx) {
    let tv = timeval {
        tv_sec: 0,
        tv_usec: 100000,
    };

    ictx.request_timer.del();
    ictx.request_timer.add(Some(&tv));
}

/// Create a request.
#[expect(unsafe_code)]
fn input_make_request(ictx: &mut input_ctx, type_: input_request_type) -> RequestId {
    {
        let id = take_next_request_id();
        let ir = Box::new(input_request {
            c: None,
            owner: ictx.owner,
            type_,
            idx: 0,
            // SAFETY: `get_timer` reads the clock.
            t: unsafe { get_timer() },
            end: input_end_type::INPUT_END_ST,
            data: None,
        });
        with_state(|st| st.requests.insert(id, ir, 0));

        ictx.requests.push(id);
        if ictx.requests.len() == 1 {
            input_start_request_timer(ictx);
        }

        id
    }
}

/// Take a request out of the table and out of the list of its client (not out of the list of its
/// parser).
fn input_remove_request(id: RequestId) -> Option<Box<input_request>> {
    with_state(|st| st.requests.remove(id))
}

/// The requests that wait for a reply of a client, the oldest first (the IDs only grow, so their
/// order is the order in which the requests were made).
#[expect(unsafe_code)]
fn input_client_requests(cid: ClientId) -> Vec<RequestId> {
    let mut list = Vec::new();
    with_state(|st| {
        let mut after = None;
        while let Some((id, p)) = st.requests.next_live(after) {
            // SAFETY: a request is valid while it is in the table, and nothing writes it here.
            if unsafe { p.as_ref() }.c == Some(cid) {
                list.push(id);
            }
            after = Some(id);
        }
    });
    list
}

/// True if a request waits for a reply of the client.
pub fn input_client_has_requests(cid: ClientId) -> bool {
    !input_client_requests(cid).is_empty()
}

/// Free a request.
#[expect(unsafe_code)]
fn input_free_request(id: RequestId) {
    let Some(ir) = input_remove_request(id) else {
        return;
    };
    if let Some(ictx) = input_of_owner(ir.owner) {
        // SAFETY: the owner holds the parser and keeps it where it is. The caller has no reference
        // to the parser (the callers that have one use `input_free_request_in`).
        unsafe { (*ictx).requests.retain(|r| *r != id) };
    }
}

/// Free a request of the parser that the caller holds.
fn input_free_request_in(ictx: &mut input_ctx, id: RequestId) {
    if input_remove_request(id).is_some() {
        ictx.requests.retain(|r| *r != id);
    }
}

/// Add a request.
#[expect(unsafe_code)]
unsafe fn input_add_request(ictx: &mut input_ctx, type_: input_request_type, idx: i32) -> i32 {
    unsafe {
        let wp = ictx.wp;
        let mut c: *mut client = null_mut();

        if wp.is_null() {
            return -1;
        }
        let w = (*wp).window;

        for loop_ in all_clients().map(NonNull::as_ptr) {
            if (*loop_).flags.intersects(CLIENT_UNATTACHEDFLAGS) {
                continue;
            }
            if (*loop_).session.is_null() || !session_has((*loop_).session, w) {
                continue;
            }
            if !(*loop_).tty.flags.intersects(tty_flags::TTY_STARTED) {
                continue;
            }
            if c.is_null()
                || timer::new(&raw const (*loop_).activity_time)
                    > timer::new(&raw const (*c).activity_time)
            {
                c = loop_;
            }
        }
        if c.is_null() {
            return -1;
        }

        let id = input_make_request(ictx, type_);
        let end = ictx.input_end;
        with_state(|st| {
            st.requests.with_mut(id, |ir| {
                ir.c = Some(client_id_of(c));
                ir.idx = idx;
                ir.end = end;
            })
        });

        match type_ {
            input_request_type::INPUT_REQUEST_PALETTE => {
                let s = format!("\x1b]4;{idx};?\x1b\\");
                tty_puts_(&mut (*c).tty, s.as_bytes());
            }
            input_request_type::INPUT_REQUEST_CLIPBOARD => {
                tty_putcode_ss(&mut (*c).tty, tty_code_code::TTYC_MS, b"", b"?");
            }
            input_request_type::INPUT_REQUEST_QUEUE => (),
        }

        0
    }
}

/// Handle a palette reply.
#[expect(unsafe_code)]
unsafe fn input_request_palette_reply(
    ictx: &mut input_ctx,
    ir: InputRequestFields,
    data: *mut c_void,
) {
    unsafe {
        let pd = data as *mut input_request_palette_data;

        input_osc_colour_reply(ictx, false, 4, (*pd).idx, (*pd).c, ir.end);
    }
}

/// Handle a clipboard reply.
#[expect(unsafe_code)]
unsafe fn input_request_clipboard_reply(ir: InputRequestFields, data: *mut c_void) {
    unsafe {
        let cd = data as *mut input_request_clipboard_data;

        let state = options_get_number_(global_options(), "get-clipboard");
        if state == 0 || state == 1 {
            return;
        }
        if state == 3 {
            let copy: *mut u8 = xmalloc((*cd).len).as_ptr().cast();
            libc::memcpy(copy.cast(), (*cd).buf.cast(), (*cd).len);
            paste_add(null(), copy, (*cd).len);
        }

        if ir.idx == input_end_type::INPUT_END_BEL as i32 {
            input_reply_clipboard(ir.owner, (*cd).buf, (*cd).len, b"\x07", (*cd).clip);
        } else {
            input_reply_clipboard(ir.owner, (*cd).buf, (*cd).len, b"\x1b\\", (*cd).clip);
        }
    }
}

/// Handle a reply to a request.
#[expect(unsafe_code)]
pub unsafe fn input_request_reply(c: *mut client, type_: input_request_type, data: *mut c_void) {
    unsafe {
        let pd = data as *mut input_request_palette_data;
        let mut found: Option<(RequestId, InputRequestFields)> = None;

        // Requests of the client before the one that is answered are dropped.
        for id in input_client_requests(client_id_of(c)) {
            let Some(ir) = input_request_fields(id) else {
                continue;
            };
            if ir.type_ != type_ {
                input_free_request(id);
                continue;
            }
            if type_ == input_request_type::INPUT_REQUEST_PALETTE {
                if (*pd).idx != ir.idx {
                    input_free_request(id);
                    continue;
                }
                found = Some((id, ir));
                break;
            }
            if type_ == input_request_type::INPUT_REQUEST_CLIPBOARD {
                found = Some((id, ir));
                break;
            }
        }
        let Some((found, found_fields)) = found else {
            return;
        };
        // The parser that holds a request is alive: it frees its requests when it goes.
        let Some(ptr) = input_of_owner(found_fields.owner) else {
            return;
        };
        let ictx = &mut *ptr;

        // Send the queued replies before it, then its own reply and the queued
        // replies that follow it.
        let mut complete = false;
        for id in ictx.requests.clone() {
            let Some(ir) = input_request_fields(id) else {
                continue;
            };
            if complete && ir.type_ != input_request_type::INPUT_REQUEST_QUEUE {
                break;
            }
            if ir.type_ == input_request_type::INPUT_REQUEST_QUEUE {
                input_send_queued_reply(ictx, id);
            } else if id == found {
                if ir.type_ == input_request_type::INPUT_REQUEST_PALETTE {
                    input_request_palette_reply(ictx, ir, data);
                } else if ir.type_ == input_request_type::INPUT_REQUEST_CLIPBOARD {
                    input_request_clipboard_reply(ir, data);
                }
                complete = true;
            }
            input_free_request_in(ictx, id);
        }
    }
}

/// Cancel pending requests for client.
#[expect(unsafe_code)]
pub unsafe fn input_cancel_requests(c: *mut client) {
    // SAFETY: the caller gives a valid client.
    for id in input_client_requests(unsafe { client_id_of(c) }) {
        input_free_request(id);
    }
}

/// Reply to CSI ? 996 n with the current theme of the pane, if there is one.
#[expect(unsafe_code)]
unsafe fn input_report_current_theme(ictx: &mut input_ctx) {
    unsafe {
        let wp = ictx.wp;

        if wp.is_null() {
            return;
        }
        (*wp).last_theme = window_pane_get_theme(wp);
        (*wp).flags &= !window_pane_flags::PANE_THEMECHANGED;

        match (*wp).last_theme {
            client_theme::THEME_DARK => {
                log_debug!("input_report_current_theme: %{} dark theme", (*wp).id);
                input_reply_(ictx, false, format_args!("\x1b[?997;1n"));
            }
            client_theme::THEME_LIGHT => {
                log_debug!("input_report_current_theme: %{} light theme", (*wp).id);
                input_reply_(ictx, false, format_args!("\x1b[?997;2n"));
            }
            client_theme::THEME_UNKNOWN => {
                log_debug!("input_report_current_theme: %{} unknown theme", (*wp).id);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use progress_bar_state::*;

    use super::*;

    #[test]
    fn osc_133_exit_status() {
        for (seq, want) in [
            (&b"D"[..], 0),
            (b"D;", 0),
            (b"D;0", 0),
            (b"D;7", 7),
            (b"D;255", 255),
            (b"D;7;aid=1", 7),
            (b"D;;x", 0),
            (b"D;=1", 0),
            (b"D;7=1", 0),
            (b"D;aid=1", 0),
            (b"D;256", 255),
            (b"D;-1", 255),
            (b"D;x", 255),
            (b"D;\xff", 255),
            (b"Dx7", 0),
        ] {
            assert_eq!(input_osc_133_exit_status(seq), want, "{seq:?}");
        }
    }

    #[test]
    fn osc_9_4_good() {
        assert_eq!(
            input_osc_9_parse(b"4;1;50"),
            Some((PROGRESS_BAR_NORMAL, 50))
        );
        assert_eq!(input_osc_9_parse(b"4;0;0"), Some((PROGRESS_BAR_HIDDEN, 0)));
        assert_eq!(
            input_osc_9_parse(b"4;2;100"),
            Some((PROGRESS_BAR_ERROR, 100))
        );
        assert_eq!(
            input_osc_9_parse(b"4;3;007"),
            Some((PROGRESS_BAR_INDETERMINATE, 7))
        );
        assert_eq!(
            input_osc_9_parse(b"4;4;75"),
            Some((PROGRESS_BAR_PAUSED, 75))
        );
        // No progress: the old one is kept.
        assert_eq!(input_osc_9_parse(b"4;2"), Some((PROGRESS_BAR_ERROR, -1)));
        assert_eq!(input_osc_9_parse(b"4;2;"), Some((PROGRESS_BAR_ERROR, -1)));
    }

    #[test]
    fn osc_9_4_bad() {
        for bad in [
            &b""[..],
            b"3;1;10",
            b"40;1;10",
            b"4",
            b"4;",
            b"4;;",
            b"4;5;10",
            b"4;x",
            b"4;1x",
            b"4;1;;",
            b"4;1;x",
            b"4;1;5x",
            b"4;1;101",
            b"4;1;1000",
            b"4;1;99999999999999999999999",
            b"4;1;-1",
            b"4;1;1;",
        ] {
            assert_eq!(
                input_osc_9_parse(bad),
                None,
                "{}",
                String::from_utf8_lossy(bad)
            );
        }
    }

    /// A parser with no pane, client or screen: only the parameter and string code runs on it. Its
    /// owner is a mode that is not in the table, so a timer of it would find nothing.
    #[expect(unsafe_code)]
    fn parser() -> Box<input_ctx> {
        // SAFETY: all the pointers are null: nothing reads a pane, a client or a palette.
        unsafe {
            input_init(
                null_mut(),
                null_mut(),
                null_mut(),
                InputOwner::Copy(ModeId(0)),
            )
        }
    }

    #[derive(Debug, PartialEq)]
    enum Param {
        Missing,
        Number(i32),
        Text(Vec<u8>),
    }
    use Param::*;

    /// Split `text` as the parameters of a sequence. Gives the result of the split (0 or -1) and
    /// the parameters that the parser holds after it.
    fn split(ictx: &mut input_ctx, text: &[u8]) -> (i32, Vec<Param>) {
        ictx.param_buf[..text.len()].copy_from_slice(text);
        ictx.param_buf[text.len()] = 0;
        ictx.param_len = text.len();
        let rc = if input_split(ictx).is_ok() { 0 } else { -1 };
        let list = ictx.param_list[..ictx.param_list_len as usize]
            .iter()
            .map(|ip| match ip {
                InputParam::Missing => Missing,
                InputParam::Number(n) => Number(*n),
                InputParam::String(s) => Text(s.clone()),
            })
            .collect();
        (rc, list)
    }

    #[test]
    fn split_numbers_and_missing() {
        let mut ictx = parser();
        assert_eq!(split(&mut ictx, b""), (0, vec![]));
        assert_eq!(
            split(&mut ictx, b"1;22;333"),
            (0, vec![Number(1), Number(22), Number(333)])
        );
        assert_eq!(split(&mut ictx, b";"), (0, vec![Missing, Missing]));
        assert_eq!(split(&mut ictx, b"1;"), (0, vec![Number(1), Missing]));
        assert_eq!(split(&mut ictx, b";5"), (0, vec![Missing, Number(5)]));
        assert_eq!(split(&mut ictx, b"007"), (0, vec![Number(7)]));
        assert_eq!(split(&mut ictx, b"2147483647"), (0, vec![Number(i32::MAX)]));
    }

    #[test]
    fn split_strings() {
        let mut ictx = parser();
        assert_eq!(split(&mut ictx, b"4:3"), (0, vec![Text(b"4:3".to_vec())]));
        assert_eq!(
            split(&mut ictx, b"38:2::1:2:3;1"),
            (0, vec![Text(b"38:2::1:2:3".to_vec()), Number(1)])
        );
        assert_eq!(
            split(&mut ictx, b"1;4:3;"),
            (0, vec![Number(1), Text(b"4:3".to_vec()), Missing])
        );
        // A new split drops the strings of the one before.
        assert_eq!(split(&mut ictx, b""), (0, vec![]));
    }

    #[test]
    fn split_errors() {
        let mut ictx = parser();
        // A number that is too large stops the split: the parameters before it stay.
        assert_eq!(split(&mut ictx, b"2147483648"), (-1, vec![]));
        assert_eq!(split(&mut ictx, b"1;99999999999"), (-1, vec![Number(1)]));

        // 23 parameters fit. The 24th is stored, and then the split stops with an error.
        let ones = |n: usize| vec!["1"; n].join(";").into_bytes();
        let (rc, list) = split(&mut ictx, &ones(23));
        assert_eq!((rc, list.len()), (0, 23));
        let (rc, list) = split(&mut ictx, &ones(24));
        assert_eq!((rc, list.len()), (-1, 24));
        assert!(list.iter().all(|p| *p == Number(1)));
    }

    #[test]
    fn get_values() {
        let mut ictx = parser();
        assert_eq!(split(&mut ictx, b"5;;4:3;0").0, 0);
        let get = |i, min, def| input_get(&ictx, i, min, def);
        assert_eq!(get(0, 1, 9), 5);
        assert_eq!(get(0, 7, 9), 7);
        assert_eq!(get(1, 0, 9), 9);
        assert_eq!(get(2, 0, 9), -1);
        assert_eq!(get(3, 0, 9), 0);
        assert_eq!(get(3, 1, 9), 1);
        assert_eq!(get(4, 0, 9), 9);
    }

    /// The fields of the cell that SGR `text` makes from the default cell, with the attributes as
    /// bits.
    #[expect(unsafe_code)]
    fn sgr(text: &[u8]) -> (u16, i32, i32, i32) {
        let mut parsed = parser();
        assert_eq!(split(&mut parsed, text).0, 0);
        let ictx: &mut input_ctx = &mut parsed;
        // SAFETY: `ictx` is a parser that `input_init` made.
        unsafe {
            input_csi_dispatch_sgr(ictx);
            let gc = &ictx.cell.cell;
            (gc.attr.bits(), gc.fg, gc.bg, gc.us)
        }
    }

    #[test]
    fn sgr_with_colons() {
        let none = sgr(b"");
        assert_eq!(none, (0, 8, 8, 8));
        let attr = |a: grid_attr| (a.bits(), 8, 8, 8);
        assert_eq!(sgr(b"4:0"), none);
        assert_eq!(sgr(b"4:1"), attr(grid_attr::GRID_ATTR_UNDERSCORE));
        assert_eq!(sgr(b"4:2"), attr(grid_attr::GRID_ATTR_UNDERSCORE_2));
        assert_eq!(sgr(b"4:3"), attr(grid_attr::GRID_ATTR_UNDERSCORE_3));
        assert_eq!(sgr(b"4:4"), attr(grid_attr::GRID_ATTR_UNDERSCORE_4));
        assert_eq!(sgr(b"4:5"), attr(grid_attr::GRID_ATTR_UNDERSCORE_5));
        assert_eq!(sgr(b"4:9"), none);
        assert_eq!(sgr(b"4:1:2"), none);

        let rgb = colour_join_rgb(10, 20, 30);
        assert_eq!(sgr(b"38:2::10:20:30"), (0, rgb, 8, 8));
        assert_eq!(sgr(b"38:2:10:20:30"), (0, rgb, 8, 8));
        assert_eq!(sgr(b"48:2::10:20:30"), (0, 8, rgb, 8));
        assert_eq!(sgr(b"58:2::10:20:30"), (0, 8, 8, rgb));
        assert_eq!(sgr(b"38:5:200"), (0, 200 | COLOUR_FLAG_256, 8, 8));
        assert_eq!(sgr(b"48:5:200"), (0, 8, 200 | COLOUR_FLAG_256, 8));
        assert_eq!(sgr(b"58:5:200"), (0, 8, 8, 200 | COLOUR_FLAG_256));
        assert_eq!(sgr(b"38:5:300"), none);
        assert_eq!(sgr(b"38:5"), none);
        assert_eq!(sgr(b"38:2:1:2"), none);
        assert_eq!(sgr(b"38:2:300:2:3"), none);
        // Eight fields or more, a field that is not a number: nothing changes.
        assert_eq!(sgr(b"38:2::1:2:3:4:5"), none);
        assert_eq!(sgr(b"1:2:3:4:5:6:7:8:9"), none);
        assert_eq!(sgr(b"4:x"), none);
        assert_eq!(sgr(b"4:-1"), none);
        // Colons and plain parameters mix.
        assert_eq!(
            sgr(b"1;4:3;31"),
            (
                (grid_attr::GRID_ATTR_BRIGHT | grid_attr::GRID_ATTR_UNDERSCORE_3).bits(),
                1,
                8,
                8
            )
        );
        assert_eq!(sgr(b"38;2;10;20;30"), (0, rgb, 8, 8));
        assert_eq!(sgr(b"48;5;7"), (0, 8, 7 | COLOUR_FLAG_256, 8));
    }

    #[test]
    fn strtol_reads_a_number_like_c() {
        assert_eq!(input_strtol(b"12;3"), (12, 2));
        assert_eq!(input_strtol(b"  +7x"), (7, 4));
        assert_eq!(input_strtol(b"-5"), (-5, 2));
        assert_eq!(input_strtol(b"x1"), (0, 0));
        assert_eq!(input_strtol(b""), (0, 0));
        assert_eq!(input_strtol(b"-"), (0, 0));
        assert_eq!(input_strtol(b";"), (0, 0));
        assert_eq!(input_strtol(b"99999999999999999999;"), (i64::MAX, 20));
        assert_eq!(input_strtol(b"-99999999999999999999"), (i64::MIN, 21));
    }

    /// The bytes that the string collector of the parser holds, and the byte after them.
    fn collected(ictx: &input_ctx) -> (Vec<u8>, u8) {
        let len = ictx.input_len();
        (ictx.input_buf[..len].to_vec(), ictx.input_buf[len])
    }

    #[test]
    fn collected_string_ends_with_nul_and_ground_shrinks() {
        let mut ictx = parser();
        assert_eq!(collected(&ictx), (vec![], 0));
        for b in b"abc" {
            ictx.ch = *b as i32;
            assert_eq!(input_input(&mut ictx), 0);
        }
        assert_eq!(collected(&ictx), (b"abc".to_vec(), 0));

        input_clear(&mut ictx);
        assert_eq!(collected(&ictx), (vec![], 0));
        assert_eq!(ictx.input_space, INPUT_BUF_START);

        // The buffer doubles for 40 bytes, and the ground state makes it small again.
        for _ in 0..40 {
            ictx.ch = b'x' as i32;
            assert_eq!(input_input(&mut ictx), 0);
        }
        assert_eq!(collected(&ictx), (vec![b'x'; 40], 0));
        assert_eq!(ictx.input_space, 64);
        input_ground(&mut ictx);
        assert_eq!(ictx.input_space, INPUT_BUF_START);
    }
}

/// A parse of generated bytes does not panic, and does not stop the process. The parser has no pane
/// and no client (as the parser of a view mode has), on screens of small and odd sizes.
///
/// The parse needs the global options and the base of libevent, which other tests set too. So each
/// test runs its own binary again as a child process that has them to itself.
#[cfg(test)]
mod no_panic_tests {
    use std::process::Command;

    use super::*;
    use crate::options_::{options_create, options_default};

    /// The variable that makes a run the child. Its value is the number of byte streams.
    const STREAMS: &str = "RETMUX_INPUT_NO_PANIC_STREAMS";

    /// A fixed generator (splitmix64), so that a failure comes again with the same bytes.
    struct Rng(u64);

    impl Rng {
        fn next(&mut self) -> u64 {
            self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
            let mut z = self.0;
            z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
            z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
            z ^ (z >> 31)
        }

        fn below(&mut self, n: usize) -> usize {
            (self.next() % n as u64) as usize
        }

        fn pick<T: Copy>(&mut self, list: &[T]) -> T {
            list[self.below(list.len())]
        }
    }

    /// Text of a string sequence: a word that a handler knows, or printable bytes.
    fn payload(rng: &mut Rng, out: &mut Vec<u8>) {
        const WORDS: [&[u8]; 18] = [
            b"?",
            b"rgb:10/20/30",
            b"#aabbcc",
            b"1;2;3;?",
            b"200;?;201;rgb:1/2/3",
            b"c;?",
            b"c;Y2xpcA==",
            b"pc;!!!",
            b"id=a:b;http://x",
            b";",
            b"4;1;50",
            b"D;7",
            b"A",
            b"tmux;\x1b\x1b[1m",
            b"m",
            b" q",
            b"$q",
            b"q#0;2;0;0;0#0~~@@~~",
        ];
        for _ in 0..rng.below(3) {
            if rng.below(3) == 0 {
                for _ in 0..rng.below(20) {
                    out.push(0x20 + rng.below(0x5f) as u8);
                }
            } else {
                out.extend_from_slice(rng.pick(&WORDS));
            }
        }
    }

    /// The end of a string sequence: BEL or ST.
    fn terminator(rng: &mut Rng, out: &mut Vec<u8>) {
        out.extend_from_slice(if rng.below(2) == 0 {
            b"\x07"
        } else {
            b"\x1b\\"
        });
    }

    /// Some bytes of at least `len`: random bytes, and sequences of all the kinds with random
    /// parts, so that the parser reaches all its states.
    fn stream(rng: &mut Rng, len: usize) -> Vec<u8> {
        const NUMBERS: [&str; 17] = [
            "0",
            "2",
            "4",
            "7",
            "8",
            "9",
            "10",
            "11",
            "12",
            "52",
            "104",
            "110",
            "111",
            "112",
            "133",
            "7501",
            "99999999999999999999",
        ];
        let mut out = Vec::new();
        while out.len() < len {
            match rng.below(10) {
                0..=2 => out.push(rng.next() as u8),
                3 => {
                    out.extend_from_slice(b"\x1b[");
                    if rng.below(3) == 0 {
                        out.push(rng.pick(b"?>=<"));
                    }
                    for _ in 0..rng.below(12) {
                        out.push(rng.pick(b"0123456789;:"));
                    }
                    if rng.below(4) == 0 {
                        out.push(0x20 + rng.below(0x10) as u8);
                    }
                    out.push(0x40 + rng.below(0x3f) as u8);
                }
                4 => {
                    out.extend_from_slice(b"\x1b]");
                    out.extend_from_slice(rng.pick(&NUMBERS).as_bytes());
                    out.push(b';');
                    payload(rng, &mut out);
                    terminator(rng, &mut out);
                }
                5 => {
                    out.extend_from_slice(b"\x1bP");
                    out.extend_from_slice(rng.pick(&[&b""[..], b"q", b"$q", b"tmux;", b"1;2;3q"]));
                    payload(rng, &mut out);
                    out.extend_from_slice(b"\x1b\\");
                }
                6 => {
                    out.extend_from_slice(if rng.below(2) == 0 {
                        b"\x1b_"
                    } else {
                        b"\x1bk"
                    });
                    payload(rng, &mut out);
                    out.extend_from_slice(b"\x1b\\");
                }
                7 => out.extend_from_slice(&[0x1b, rng.next() as u8]),
                8 => {
                    if rng.below(2) == 0 {
                        for _ in 0..rng.below(8) {
                            out.push(0x20 + rng.below(0x5f) as u8);
                        }
                    } else {
                        // A lead byte with continuation bytes: it may be a bad sequence.
                        out.push(0xc2 + rng.below(0x33) as u8);
                        for _ in 0..rng.below(4) {
                            out.push(0x80 + rng.below(0x40) as u8);
                        }
                    }
                }
                _ => out.push(rng.below(0x20) as u8),
            }
        }
        out
    }

    /// Parse `streams` byte streams, each in pieces, on a new parser and a new screen.
    #[expect(unsafe_code)]
    fn parse_streams(streams: usize) {
        // SAFETY: this is the child process: nothing else sets the globals or uses libevent. The
        // entries of the options table live as long as the process.
        unsafe {
            event_init();
            set_global_options(options_create(null_mut()));
            set_global_s_options(options_create(null_mut()));
            set_global_w_options(options_create(null_mut()));
            for oe in &OPTIONS_TABLE {
                if oe.scope & OPTIONS_TABLE_SERVER != 0 {
                    options_default(global_options(), oe);
                }
                if oe.scope & OPTIONS_TABLE_SESSION != 0 {
                    options_default(global_s_options(), oe);
                }
                if oe.scope & OPTIONS_TABLE_WINDOW != 0 {
                    options_default(global_w_options(), oe);
                }
            }
        }

        let mut rng = Rng(0x2545_f491_4f6c_dd1d);
        for _ in 0..streams {
            let len = 1 + rng.below(600);
            let data = stream(&mut rng, len);
            let (sx, sy, limit) = (
                1 + rng.below(30) as u32,
                1 + rng.below(10) as u32,
                rng.below(50) as u32,
            );
            let mut palette = colour_palette_init();
            let with_palette = rng.below(2) == 0;
            // SAFETY: all zero bytes are a valid screen before `screen_init`. The parser has no
            // pane and no client, so the parse reads only its screen, its palette (which lives
            // until the end of the stream) and the globals above. Each piece of bytes is a started
            // and stopped screen write.
            unsafe {
                let mut s: screen = zeroed();
                screen_init(&raw mut s, sx, sy, limit);
                let mut ictx = input_init(
                    null_mut(),
                    if with_palette {
                        &raw mut palette
                    } else {
                        null_mut()
                    },
                    null_mut(),
                    InputOwner::Copy(ModeId(0)),
                );
                let mut rest = &data[..];
                while !rest.is_empty() {
                    let (piece, after) = rest.split_at((1 + rng.below(64)).min(rest.len()));
                    ictx.ctx = Some(screen_write_start_target(&raw mut s, WriteTarget::None));
                    input_parse(&mut ictx, piece);
                    screen_write_stop(ictx.sctx());
                    rest = after;
                }
                drop(ictx);
                screen_free(&mut s);
            }
        }
    }

    /// Run the test `name` again as a child that parses `streams` streams, and check that it ends
    /// well.
    fn in_child(name: &str, streams: usize, ignored: bool) {
        let name = format!(
            "{}::{name}",
            module_path!().split_once("::").map_or("", |(_, rest)| rest)
        );
        let mut command = Command::new(std::env::current_exe().unwrap());
        command
            .args(["--exact", &name, "--test-threads=1", "--nocapture"])
            .env(STREAMS, streams.to_string());
        if ignored {
            command.arg("--ignored");
        }
        let out = command.output().unwrap();
        let stdout = String::from_utf8_lossy(&out.stdout);
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert!(out.status.success(), "{stdout}{stderr}");
        // A wrong name would run no test and still end well.
        assert!(stdout.contains(" 1 passed;"), "{stdout}{stderr}");
    }

    #[test]
    fn generated_bytes_do_not_panic() {
        match std::env::var(STREAMS) {
            Ok(streams) => parse_streams(streams.parse().unwrap()),
            Err(_) => in_child("generated_bytes_do_not_panic", 300, false),
        }
    }

    #[test]
    #[ignore = "takes long: run it with --ignored after a change of the parser"]
    fn many_generated_bytes_do_not_panic() {
        match std::env::var(STREAMS) {
            Ok(streams) => parse_streams(streams.parse().unwrap()),
            Err(_) => in_child("many_generated_bytes_do_not_panic", 20_000, true),
        }
    }
}
