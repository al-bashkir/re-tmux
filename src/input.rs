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
//! The file has no unsafe code. The parser finds the palette of its pane by the ID of its owner,
//! when it needs it. A view mode has no palette, and the parser of the test that parses random
//! streams holds a palette of its own. The view mode gives the screen to write to as a borrow that
//! it takes out of its owner for the parse.
#![forbid(unsafe_code)]

use std::collections::{BTreeMap, BTreeSet};
use std::sync::atomic::{AtomicUsize, Ordering};

use crate::compat::b64::{b64_ntop, b64_pton};
use crate::options_::{
    OptionsOwner, options_global_number, options_global_w_number, options_read,
    options_remove_or_default_name, options_write,
};
use crate::*;

/// Type of request to client.
#[repr(i32)]
#[derive(Copy, Clone, Eq, PartialEq, PartialOrd, Ord)]
pub enum input_request_type {
    INPUT_REQUEST_PALETTE,
    INPUT_REQUEST_CLIPBOARD,
    INPUT_REQUEST_QUEUE,
}

/// Request sent by a pane. It is in the store of requests (see `RequestStore`), and its parser
/// lists its ID.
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
    /// The view mode of a pane (an entry of the modes).
    Copy(ModeId),
}

/// Input parser context.
#[repr(C)]
pub struct input_ctx {
    /// A palette that the parser holds itself. A parser that has none finds the palette of its
    /// owner when it needs it (`input_with_palette`).
    own_palette: Option<colour_palette>,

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
    requests: BTreeSet<RequestId>,
    request_timer: Timer,

    /// All input received since we were last in the ground state. Sent to control clients on connection.
    since_ground: Vec<u8>,

    /// The Kitty images of the program: made at its first command, gone with the parser.
    #[cfg(feature = "images")]
    kitty: Option<crate::image_kitty::KittyRef>,
}

impl input_ctx {
    /// The number of bytes in the collected string.
    fn input_len(&self) -> usize {
        self.input_buf.len().saturating_sub(1)
    }

    /// The pane of the parser (none for the parser of a view mode).
    fn pane(&self) -> Option<PaneId> {
        match self.owner {
            InputOwner::Pane(id) => Some(id),
            InputOwner::Copy(_) => None,
        }
    }
}

/// The value of a number option of the pane of the parser (it inherits from its window and
/// session), or of the global window options for a parser with no pane.
fn input_pane_number(ictx: &input_ctx, name: &str) -> i64 {
    ictx.pane()
        .and_then(|id| options_read(&[OptionsOwner::Pane(id)], |sets| sets[0].number(name)))
        .unwrap_or_else(|| options_global_w_number(name))
}

/// Run a function on the palette of the parser: the one that it holds, else the one of its owner
/// (none for a view mode, which has no palette, or for an owner that is gone). The palette of the
/// owner is out of the owner while the function runs, so the function must call no code that reads
/// the palette by another way (it is only the code that sets and gets the colours).
fn input_with_palette<R>(
    ictx: &mut input_ctx,
    f: impl FnOnce(Option<&mut colour_palette>) -> R,
) -> R {
    if let Some(palette) = ictx.own_palette.as_mut() {
        return f(Some(palette));
    }
    let mut palette = input_palette_take(ictx.owner);
    let result = f(palette.as_mut());
    if let Some(palette) = palette {
        input_palette_put(ictx.owner, palette);
    }
    result
}

/// Take the palette out of the pane that owns a parser: an empty palette stays in its place. Nothing for a view mode, or an owner that is gone.
fn input_palette_take(owner: InputOwner) -> Option<colour_palette> {
    match owner {
        InputOwner::Pane(id) => with_state(|st| {
            st.panes.with_mut_any(id, |p| {
                std::mem::replace(&mut p.palette, colour_palette_init())
            })
        }),
        InputOwner::Copy(_) => None,
    }
}

/// Give the palette back to the pane that owns a parser (see `input_palette_take`).
fn input_palette_put(owner: InputOwner, palette: colour_palette) {
    match owner {
        InputOwner::Pane(id) => {
            with_state(|st| st.panes.with_mut_any(id, |p| p.palette = palette));
        }
        InputOwner::Copy(_) => (),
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
    INPUT_CSI_CHT,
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
static INPUT_CSI_TABLE: [input_table_entry; 44] = [
    input_table_entry::new_csi('@', c"", input_csi_type::INPUT_CSI_ICH),
    input_table_entry::new_csi('A', c"", input_csi_type::INPUT_CSI_CUU),
    input_table_entry::new_csi('B', c"", input_csi_type::INPUT_CSI_CUD),
    input_table_entry::new_csi('C', c"", input_csi_type::INPUT_CSI_CUF),
    input_table_entry::new_csi('D', c"", input_csi_type::INPUT_CSI_CUB),
    input_table_entry::new_csi('E', c"", input_csi_type::INPUT_CSI_CNL),
    input_table_entry::new_csi('F', c"", input_csi_type::INPUT_CSI_CPL),
    input_table_entry::new_csi('G', c"", input_csi_type::INPUT_CSI_HPA),
    input_table_entry::new_csi('H', c"", input_csi_type::INPUT_CSI_CUP),
    input_table_entry::new_csi('I', c"", input_csi_type::INPUT_CSI_CHT),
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

/// The handler of a transition: it gets the parser and the writer of the parse that runs. A
/// non-zero result keeps the state.
type InputHandler = fn(&mut input_ctx, &mut screen_write_ctx<'_>) -> i32;

/// The exit function of a state: it gets the parser and the writer of the parse that runs.
type InputExit = fn(&mut input_ctx, &mut screen_write_ctx<'_>);

/// Input transition.
#[repr(C)]
#[derive(Copy, Clone)]
pub struct input_transition {
    first: i32,
    last: i32,

    handler: Option<InputHandler>,
    handler_is_input_print: bool,
    state: Option<&'static input_state>,
}
impl input_transition {
    const fn new(
        first: i32,
        last: i32,
        handler: Option<InputHandler>,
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
    enter: Option<fn(&mut input_ctx)>,
    exit: Option<InputExit>,
    transitions: Option<&'static [input_transition]>,
}

impl input_state {
    const fn new(
        name: &'static CStr,
        enter: Option<fn(&mut input_ctx)>,
        exit: Option<InputExit>,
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
    Some(|ictx, _| input_exit_rename(ictx)),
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
            Some(|ictx, _| input_intermediate(ictx)),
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
        input_transition::new(0x20, 0x2f, Some(|ictx, _| input_intermediate(ictx)), None),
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
            Some(|ictx, _| input_intermediate(ictx)),
            Some(&INPUT_STATE_CSI_INTERMEDIATE),
        ),
        input_transition::new(
            0x30,
            0x39,
            Some(|ictx, _| input_parameter(ictx)),
            Some(&INPUT_STATE_CSI_PARAMETER),
        ),
        input_transition::new(
            0x3a,
            0x3a,
            Some(|ictx, _| input_parameter(ictx)),
            Some(&INPUT_STATE_CSI_PARAMETER),
        ),
        input_transition::new(
            0x3b,
            0x3b,
            Some(|ictx, _| input_parameter(ictx)),
            Some(&INPUT_STATE_CSI_PARAMETER),
        ),
        input_transition::new(
            0x3c,
            0x3f,
            Some(|ictx, _| input_intermediate(ictx)),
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
            Some(|ictx, _| input_intermediate(ictx)),
            Some(&INPUT_STATE_CSI_INTERMEDIATE),
        ),
        input_transition::new(0x30, 0x39, Some(|ictx, _| input_parameter(ictx)), None),
        input_transition::new(0x3a, 0x3a, Some(|ictx, _| input_parameter(ictx)), None),
        input_transition::new(0x3b, 0x3b, Some(|ictx, _| input_parameter(ictx)), None),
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
        input_transition::new(0x20, 0x2f, Some(|ictx, _| input_intermediate(ictx)), None),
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
            Some(|ictx, _| input_intermediate(ictx)),
            Some(&INPUT_STATE_DCS_INTERMEDIATE),
        ),
        input_transition::new(
            0x30,
            0x39,
            Some(|ictx, _| input_parameter(ictx)),
            Some(&INPUT_STATE_DCS_PARAMETER),
        ),
        input_transition::new(0x3a, 0x3a, None, Some(&INPUT_STATE_DCS_IGNORE)),
        input_transition::new(
            0x3b,
            0x3b,
            Some(|ictx, _| input_parameter(ictx)),
            Some(&INPUT_STATE_DCS_PARAMETER),
        ),
        input_transition::new(
            0x3c,
            0x3f,
            Some(|ictx, _| input_intermediate(ictx)),
            Some(&INPUT_STATE_DCS_PARAMETER),
        ),
        input_transition::new(
            0x40,
            0x7e,
            Some(|ictx, _| input_input(ictx)),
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
            Some(|ictx, _| input_intermediate(ictx)),
            Some(&INPUT_STATE_DCS_INTERMEDIATE),
        ),
        input_transition::new(0x30, 0x39, Some(|ictx, _| input_parameter(ictx)), None),
        input_transition::new(0x3a, 0x3a, None, Some(&INPUT_STATE_DCS_IGNORE)),
        input_transition::new(0x3b, 0x3b, Some(|ictx, _| input_parameter(ictx)), None),
        input_transition::new(0x3c, 0x3f, None, Some(&INPUT_STATE_DCS_IGNORE)),
        input_transition::new(
            0x40,
            0x7e,
            Some(|ictx, _| input_input(ictx)),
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
        input_transition::new(0x20, 0x2f, Some(|ictx, _| input_intermediate(ictx)), None),
        input_transition::new(0x30, 0x3f, None, Some(&INPUT_STATE_DCS_IGNORE)),
        input_transition::new(
            0x40,
            0x7e,
            Some(|ictx, _| input_input(ictx)),
            Some(&INPUT_STATE_DCS_HANDLER),
        ),
        input_transition::new(0x7f, 0xff, None, None),
    ],
);

static INPUT_STATE_DCS_HANDLER_TABLE: [input_transition; 3] = [
    // No INPUT_STATE_ANYWHERE
    input_transition::new(0x00, 0x1a, Some(|ictx, _| input_input(ictx)), None),
    input_transition::new(0x1b, 0x1b, None, Some(&INPUT_STATE_DCS_ESCAPE)),
    input_transition::new(0x1c, 0xff, Some(|ictx, _| input_input(ictx)), None),
];

static INPUT_STATE_DCS_ESCAPE_TABLE: [input_transition; 3] = [
    // No INPUT_STATE_ANYWHERE
    input_transition::new(
        0x00,
        0x5b,
        Some(|ictx, _| input_input(ictx)),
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
        Some(|ictx, _| input_input(ictx)),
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
        input_transition::new(
            0x07,
            0x07,
            Some(|ictx, _| input_end_bel(ictx)),
            Some(&INPUT_STATE_GROUND),
        ),
        input_transition::new(0x08, 0x17, None, None),
        input_transition::new(0x19, 0x19, None, None),
        input_transition::new(0x1c, 0x1f, None, None),
        input_transition::new(0x20, 0xff, Some(|ictx, _| input_input(ictx)), None),
    ],
);

static INPUT_STATE_APC_STRING_TABLE: [input_transition; 7] = concat_array(
    INPUT_STATE_ANYWHERE!(),
    [
        input_transition::new(0x00, 0x17, None, None),
        input_transition::new(0x19, 0x19, None, None),
        input_transition::new(0x1c, 0x1f, None, None),
        input_transition::new(0x20, 0xff, Some(|ictx, _| input_input(ictx)), None),
    ],
);

static INPUT_STATE_RENAME_STRING_TABLE: [input_transition; 7] = concat_array(
    INPUT_STATE_ANYWHERE!(),
    [
        input_transition::new(0x00, 0x17, None, None),
        input_transition::new(0x19, 0x19, None, None),
        input_transition::new(0x1c, 0x1f, None, None),
        input_transition::new(0x20, 0xff, Some(|ictx, _| input_input(ictx)), None),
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

fn input_table_compare(ictx: &input_ctx, entry: &input_table_entry) -> std::cmp::Ordering {
    // The buffer of the intermediates has a NUL after its bytes (the collector keeps one).
    ictx.ch
        .cmp(&entry.ch)
        .then_with(|| until_nul(&ictx.interm_buf).cmp(entry.interm.0.to_bytes()))
}

/// Stop UTF-8 and enter an invalid character.
fn input_stop_utf8(ictx: &mut input_ctx, sctx: &mut screen_write_ctx<'_>) {
    static REPLACEMENT_CHARACTER: utf8_data = utf8_data::new(*b"\xef\xbf\xbd", 3, 3, 1);

    if ictx.utf8started != 0 {
        utf8_copy(&mut ictx.cell.cell.data, &REPLACEMENT_CHARACTER);
        sctx.collect_add(&ictx.cell.cell);
    }
    ictx.utf8started = 0;
}

/// Timer
///
/// if this expires then have been waiting for a terminator for too long, so reset to ground.
fn input_ground_timer_callback(owner: InputOwner) {
    // The owner is gone if the parser is: the timer goes with the parser, so this is only a check.
    input_with_owner(owner, |ictx| {
        log_debug!(
            "{}: {} expired",
            "input_ground_timer_callback",
            _b(ictx.state.name.0.to_bytes())
        );
        input_reset(ictx, 0);
    });
}

/// The parser of a pane or a view mode. The timer of each kind of owner has its own small
/// callback, which gets the ID of the owner.
extern "C-unwind" fn input_ground_timer_pane(_fd: c_int, _events: c_short, arg: *mut c_void) {
    input_ground_timer_callback(InputOwner::Pane(id_from_bits(arg)));
}

extern "C-unwind" fn input_ground_timer_copy(_fd: c_int, _events: c_short, arg: *mut c_void) {
    input_ground_timer_callback(InputOwner::Copy(id_from_bits(arg)));
}

/// Run a function on the parser of an owner, if the owner has one. The parser is out of the owner
/// while the function runs (see `input_take`), so the function reaches no parser of this owner by
/// another way.
fn input_with_owner(owner: InputOwner, f: impl FnOnce(&mut input_ctx)) {
    if let Some(mut ictx) = input_take(owner) {
        f(&mut ictx);
        input_put(owner, ictx);
    }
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
fn input_save_state(ictx: &mut input_ctx, sctx: &screen_write_ctx<'_>) {
    let s = sctx.screen();

    ictx.old_cell = ictx.cell;
    ictx.old_cx = s.cx;
    ictx.old_cy = s.cy;
    ictx.old_mode = s.mode;
}

/// Restore screen state.
fn input_restore_state(ictx: &mut input_ctx, sctx: &mut screen_write_ctx<'_>) {
    ictx.cell = ictx.old_cell;
    if ictx.old_mode.intersects(mode_flag::MODE_ORIGIN) {
        sctx.mode_set(mode_flag::MODE_ORIGIN);
    } else {
        sctx.mode_clear(mode_flag::MODE_ORIGIN);
    }
    sctx.cursormove(ictx.old_cx as i32, ictx.old_cy as i32, 0);
}

/// A parser cell of all zero bytes, the state of a zeroed C allocation: `input_reset` sets the cells to the
/// default cell.
const INPUT_ZERO_CELL: input_cell = input_cell {
    cell: grid_cell::ZERO,
    set: 0,
    g0set: 0,
    g1set: 0,
};

/// Make an input parser. The owner (a pane or a copy mode) holds the box, and drops it to
/// destroy the parser; its address stays the same while the owner holds it. The parser finds the
/// palette of its pane by the ID of the owner, when it needs it.
pub fn input_new(owner: InputOwner) -> Box<input_ctx> {
    let mut ictx = Box::new(input_ctx {
        own_palette: None,
        cell: INPUT_ZERO_CELL,
        old_cell: INPUT_ZERO_CELL,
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
        utf8data: utf8_data::new(*b"", 0, 0, 0),
        utf8started: 0,
        ch: 0,
        last: utf8_data::new(*b"", 0, 0, 0),
        flags: input_flags::empty(),
        state: &INPUT_STATE_GROUND,
        owner,
        ground_timer: Timer::new(),
        requests: BTreeSet::new(),
        request_timer: Timer::new(),
        since_ground: Vec::new(),
        #[cfg(feature = "images")]
        kitty: None,
    });

    // Only a pane asks the terminal of a client for something (a request), so only a pane has a
    // request timer.
    match owner {
        InputOwner::Pane(id) => {
            ictx.ground_timer.set(input_ground_timer_pane, id_bits(id));
            ictx.request_timer
                .set(input_request_timer_pane, id_bits(id));
        }
        InputOwner::Copy(id) => ictx.ground_timer.set(input_ground_timer_copy, id_bits(id)),
    }

    input_reset(&mut ictx, 0);
    ictx
}

/// Destroy input parser: its requests, its timers and its buffers go, and a sync mode of its pane
/// stops.
impl Drop for input_ctx {
    fn drop(&mut self) {
        // The requests of the parser go: out of the table and out of the list of their client.
        for id in std::mem::take(&mut self.requests) {
            with_requests_mut(|store| store.remove(id));
        }
        // The timers delete their events when they are dropped with the parser.

        // A pane that is gone has no sync mode to stop.
        if let Some(pane) = self.pane() {
            screen_write_stop_sync_id(pane);
        }
    }
}

// Reset input state and clear screen.

fn input_reset(ictx: &mut input_ctx, clear: i32) {
    input_reset_cell(ictx);

    if clear != 0
        && let Some(mut sctx) = ictx.pane().and_then(screen_write_start_input_id)
    {
        sctx.reset();
        sctx.stop();
    }

    input_clear(ictx);

    ictx.state = &INPUT_STATE_GROUND;
    input_ground(ictx);
    ictx.flags = input_flags::empty();
}

/// Reset the parser of a pane (no parser, nothing to reset).
pub fn input_reset_pane(id: PaneId, clear: i32) {
    input_with_owner(InputOwner::Pane(id), |ictx| input_reset(ictx, clear));
}

/// Return pending data: the input since the parser was last in the ground state.
pub fn input_pending(ictx: &input_ctx) -> &[u8] {
    &ictx.since_ground
}

/// Leave the state of the parser and enter the state of the transition (a transition without a
/// state keeps the state, and enters it again).
fn input_set_state(
    ictx: &mut input_ctx,
    sctx: &mut screen_write_ctx<'_>,
    itr: &'static input_transition,
) {
    if let Some(exit) = ictx.state.exit {
        exit(ictx, sctx);
    }

    if let Some(state) = itr.state {
        ictx.state = state;
    }

    if let Some(enter) = ictx.state.enter {
        enter(ictx);
    }
}

/// The parser of an owner, taken out of the owner for a parse. The owner has no parser while the
/// parse runs, so nothing else reaches the parser then: the readers of the parser of an owner (the
/// timers of the parser, `input_pending` for `capture-pane -P`, `input_reset_pane` for `send-keys
/// -R`, the free of the pane and the view mode, and the respawn of a pane) all run from
/// the event loop or the command queue, and a parse does not return to either: it runs the
/// handlers of the parser, and these call only the sinks of events, the tty and the screen. The
/// parser of an owner that has none (a pane that has no pty) gives none.
fn input_take(owner: InputOwner) -> Option<Box<input_ctx>> {
    match owner {
        InputOwner::Pane(id) => {
            with_state(|st| st.panes.with_mut_any(id, |p| p.ictx.take())).flatten()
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
        InputOwner::Copy(id) => window_copy_input_put(id, ictx),
    };
    if let Some(ictx) = rest {
        log_debug!("input_put: the owner of the parser is gone");
        Box::leak(ictx);
    }
}

/// Collect a run of printable ASCII characters at the start of `buf` in one step. Returns the
/// number of bytes taken: 0 if the first byte must go the normal way.
fn input_try_multiple(ictx: &mut input_ctx, sctx: &mut screen_write_ctx<'_>, buf: &[u8]) -> usize {
    let set = if ictx.cell.set == 0 {
        ictx.cell.g0set
    } else {
        ictx.cell.g1set
    };
    if ictx.utf8started != 0 || set == 1 {
        return 0;
    }

    let n = sctx.collect_multiple(&ictx.cell.cell, buf);
    let Some(&last) = n.checked_sub(1).and_then(|i| buf.get(i)) else {
        return 0;
    };
    ictx.ch = i32::from(last);
    utf8_set(&mut ictx.cell.cell.data, last);
    utf8_copy(&mut ictx.last, &ictx.cell.cell.data);
    ictx.flags |= input_flags::INPUT_LAST;
    n
}

/// Parse data. The writer of the parse is made for the buffer by the caller, and the caller stops it
/// after the parse.
fn input_parse(ictx: &mut input_ctx, sctx: &mut screen_write_ctx<'_>, buf: &[u8]) {
    // The state of the last search, and the transition that it found.
    let mut state: Option<&'static input_state> = None;
    let mut found: Option<&'static input_transition> = None;

    // Parse the input.
    let mut off = 0;
    while let Some(&byte) = buf.get(off) {
        off += 1;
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

        if itr.handler_is_input_print {
            let n = input_try_multiple(ictx, sctx, &buf[off - 1..]);
            if n != 0 {
                off += n - 1;
                continue;
            }
        }

        // Any state except print stops the current collection. This is
        // an optimization to avoid checking if the attributes have
        // changed for every character. It will stop unnecessarily for
        // sequences that don't make a terminal change, but they should
        // be the minority. A collection starts only in the ground state, so it
        // is stopped where the parser leaves it.
        if !itr.handler_is_input_print && std::ptr::eq(current, &raw const INPUT_STATE_GROUND) {
            sctx.collect_end();

            // A sequence that is all here, with numbers only, is parsed at once.
            if ch == 0x1b
                && let Some([b'[', rest @ ..]) = buf.get(off..)
                && !rest.is_empty()
            {
                let n = input_csi_parse(ictx, sctx, rest);
                if n != 0 {
                    off += n + 1;
                    continue;
                }
            }
        }

        // Execute the handler, if any. Don't switch state if it
        // returns non-zero.
        if let Some(handler) = itr.handler
            && handler(ictx, sctx) != 0
        {
            continue;
        }

        // And switch state, if necessary.
        if itr.state.is_some() {
            input_set_state(ictx, sctx, itr);
        }

        // If not in ground state, save input.
        if !std::ptr::eq(ictx.state, &raw const INPUT_STATE_GROUND)
            && ictx.since_ground.len() < INPUT_BUFFER_SIZE.load(Ordering::Relaxed)
        {
            ictx.since_ground.push(ictx.ch as u8);
        }
    }
}

/// Parse input from pane.
pub fn input_parse_pane(id: PaneId) {
    window_pane_with_new_data(id, |data| input_parse_buffer(id, data));
}

/// Parse given input.
pub fn input_parse_buffer(id: PaneId, buf: &[u8]) {
    let owner = InputOwner::Pane(id);
    // A pane without a parser has no pty: there is nothing to parse (C reads a null pointer).
    let Some(mut boxed) = input_take(owner) else {
        return;
    };
    if !buf.is_empty() {
        server_set_busy();
        input_parse_pane_buffer(&mut boxed, buf);
    }
    input_put(owner, boxed);
}

/// Parse the input of a pane with its parser (taken out of the pane).
fn input_parse_pane_buffer(ictx: &mut input_ctx, buf: &[u8]) {
    // The pane of the parser is live: the parser is taken out of a live pane, and nothing frees the
    // pane in the parse (see `input_take`).
    let Some(id) = ictx.pane() else {
        return;
    };

    with_state(|st| {
        st.panes.with_mut_any(id, |wp| {
            wp.output_generation = wp.output_generation.wrapping_add(1);
        })
    });
    if let Some(w) = pane_window_id(id) {
        window_update_activity(w);
    }
    let first_activity = with_state(|st| {
        st.panes.with_mut_any(id, |wp| {
            let first = !wp.flags.intersects(window_pane_flags::PANE_ACTIVITY);
            wp.flags |= window_pane_flags::PANE_ACTIVITY;
            first
        })
    });
    if first_activity == Some(true) {
        events_fire_pane("pane-activity", id);
    }
    // Flag new input while in a mode.
    let in_mode = window_pane_mode_first_id(id).is_some();
    with_state(|st| {
        st.panes.with_mut_any(id, |wp| {
            wp.flags |= window_pane_flags::PANE_CHANGED;
            if in_mode {
                wp.flags |= window_pane_flags::PANE_UNSEENCHANGES;
            }
        })
    });

    // The writer has no pane if there is a mode set, as the tty is not to update.
    let Some(mut sctx) = screen_write_start_input_id(id) else {
        return;
    };

    input_parse(ictx, &mut sctx, buf);
    sctx.stop();
}

/// Parse given input for the screen `s` of an owner (a view mode). `target` starts the
/// screen write context. The caller takes the screen out of its owner and puts it back after the
/// parse, so no table is open while the parser writes (the target finds the owner by its ID).
pub fn input_parse_screen(owner: InputOwner, s: &mut screen, target: WriteTarget, buf: &[u8]) {
    if buf.is_empty() {
        return;
    }
    let Some(mut ictx) = input_take(owner) else {
        return;
    };
    let mut sctx = screen_write_start_screen(s, target);
    input_parse(&mut ictx, &mut sctx, buf);
    sctx.stop();
    input_put(owner, ictx);
}

/// The number of a parameter, None if it is not all digits or is too large: as C, a number that
/// is `INT_MAX / 10` or more takes no further digit.
fn input_number(field: &[u8]) -> Option<i32> {
    if field.is_empty() {
        return None;
    }
    let mut n: i32 = 0;
    for &b in field {
        if !b.is_ascii_digit() || n >= i32::MAX / 10 {
            return None;
        }
        n = n * 10 + i32::from(b - b'0');
    }
    Some(n)
}

/// Forget the parameters of the last sequence (their strings go).
fn input_clear_params(ictx: &mut input_ctx) {
    let old = ictx.param_list_len as usize;
    ictx.param_list[..old].fill_with(|| InputParam::Missing);
    ictx.param_list_len = 0;
}

/// Split the parameter list (if any). An error stops the split: the parameters before it stay.
fn input_split(ictx: &mut input_ctx) -> Result<(), ()> {
    input_clear_params(ictx);
    if ictx.param_len == 0 {
        return Ok(());
    }

    // The collector stores the bytes of the parameters (digits, `:` and `;`) and a NUL after them.
    for field in ictx.param_buf[..ictx.param_len].split(|&b| b == b';') {
        let param = if field.is_empty() {
            InputParam::Missing
        } else if let Some(number) = input_number(field) {
            InputParam::Number(number)
        } else if field.contains(&b':') {
            InputParam::String(field.to_vec())
        } else {
            return Err(());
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

/// Reply to a terminal query: after the requests that are open, so that the
/// replies are in the order of the queries.
macro_rules! input_reply {
    ($ictx:expr, $($args:expr),* $(,)?) => {
        crate::input::input_reply_($ictx, format_args!($($args),*))
    };
}

/// Send reply.
fn input_send_reply(ictx: &input_ctx, reply: &[u8]) {
    log_debug!("input_send_reply: {}", String::from_utf8_lossy(reply));
    input_write(ictx.owner, reply);
}

/// Send a reply now, or queue it behind the requests that are open.
fn input_queue_reply(ictx: &mut input_ctx, reply: Vec<u8>) {
    if ictx.requests.is_empty() {
        input_send_reply(ictx, &reply);
    } else {
        let type_ = input_request_type::INPUT_REQUEST_QUEUE;
        input_make_request(ictx, type_, None, 0, Some(reply));
    }
}

/// Reply to terminal query.
fn input_reply_(ictx: &mut input_ctx, args: std::fmt::Arguments) {
    input_queue_reply(ictx, args.to_string().into_bytes());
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
fn input_print(ictx: &mut input_ctx, sctx: &mut screen_write_ctx<'_>) -> i32 {
    input_stop_utf8(ictx, sctx); // can't be valid UTF-8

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
    sctx.collect_add(&ictx.cell.cell);

    utf8_copy(&mut ictx.last, &ictx.cell.cell.data);
    ictx.flags |= input_flags::INPUT_LAST;

    ictx.cell.cell.attr &= !grid_attr::GRID_ATTR_CHARSET;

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
fn input_c0_dispatch(ictx: &mut input_ctx, sctx: &mut screen_write_ctx<'_>) -> i32 {
    let func = "input_c0_dispatch";

    input_stop_utf8(ictx, sctx); // can't be valid UTF-8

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
            if let Some(pane) = ictx.pane() {
                events_fire_pane("pane-bell", pane);
                if let Some(w) = pane_window_id(pane) {
                    alerts_queue_id(w, window_flag::BELL);
                }
            }
        }
        BS => sctx.backspace(),
        HT => input_tab(sctx),
        LF | VT | FF => {
            sctx.linefeed(false, ictx.cell.cell.bg as u32);
            if sctx.screen().mode.intersects(mode_flag::MODE_CRLF) {
                sctx.carriagereturn();
            }
        }
        CR => sctx.carriagereturn(),
        SO => ictx.cell.set = 1,
        SI => ictx.cell.set = 0,
        _ => log_debug!("{}: unknown '{}'", func, ictx.ch),
    }

    ictx.flags &= !input_flags::INPUT_LAST;
    0
}

/// Move the cursor to the next tab stop (HT), or write a tab cell over empty cells.
fn input_tab(sctx: &mut screen_write_ctx<'_>) {
    let s = sctx.screen();
    let sx = s.grid().sx;

    // Don't tab beyond the end of the line.
    if s.cx >= sx - 1 {
        return;
    }
    let mut cx = s.cx;
    let line = s.cy + s.grid().hsize;
    // The first pass of the loop sets the cell.
    let mut gc = GRID_DEFAULT_CELL;
    let mut has_content = false;

    // Find the next tab point, or use the last column if none.
    let first_gc = grid_get_cell(s.grid(), s.cx, line);
    loop {
        if !has_content {
            gc = grid_get_cell(s.grid(), cx, line);
            if gc.data.size != 1
                || gc.data.data[0] != b' '
                || !grid_cells_look_equal(&gc, &first_gc)
            {
                has_content = true;
            }
        }
        cx += 1;
        if s.tabs.as_ref().unwrap().bit_test(cx) || cx >= sx - 1 {
            break;
        }
    }

    // A tab over empty cells is stored as one tab cell so it can be copied.
    let width = cx - s.cx;
    if has_content || width as usize > gc.data.data.len() {
        sctx.screen_mut().cx = cx;
    } else {
        gc = grid_get_cell(sctx.screen().grid(), sctx.screen().cx, line);
        grid_set_tab(&mut gc, width);
        sctx.collect_add(&gc);
    }
}

/// Execute escape sequence.
fn input_esc_dispatch(ictx: &mut input_ctx, sctx: &mut screen_write_ctx<'_>) -> i32 {
    let __func__ = "input_esc_dispatch";

    if ictx.flags.intersects(input_flags::INPUT_DISCARD) {
        return 0;
    }
    log_debug!(
        "{}: '{}', {}",
        __func__,
        ictx.ch as u8 as char,
        _b(&ictx.interm_buf)
    );

    let Ok(entry) = INPUT_ESC_TABLE.binary_search_by(|e| input_table_compare(ictx, e).reverse())
    else {
        log_debug!("{}: unknown '{}'", __func__, ictx.ch);
        return 0;
    };

    match input_esc_type::try_from((INPUT_ESC_TABLE[entry]).type_) {
        Ok(input_esc_type::INPUT_ESC_RIS) => {
            if let Some(pane) = ictx.pane()
                && window_pane_clear_program_status(pane, true)
            {
                input_redraw_pane_window(pane);
            }
            input_with_palette(ictx, colour_palette_clear);
            input_reset_cell(ictx);
            sctx.reset();
            sctx.fullredraw();
        }
        Ok(input_esc_type::INPUT_ESC_IND) => {
            sctx.linefeed(false, ictx.cell.cell.bg as u32);
        }
        Ok(input_esc_type::INPUT_ESC_NEL) => {
            sctx.carriagereturn();
            sctx.linefeed(false, ictx.cell.cell.bg as u32);
        }
        Ok(input_esc_type::INPUT_ESC_HTS) => {
            let s = sctx.screen_mut();
            if s.cx < s.grid().sx {
                s.tabs.as_mut().unwrap().bit_set(s.cx);
            }
        }
        Ok(input_esc_type::INPUT_ESC_RI) => {
            sctx.reverseindex(ictx.cell.cell.bg as u32);
        }
        Ok(input_esc_type::INPUT_ESC_DECKPAM) => {
            sctx.mode_set(mode_flag::MODE_KKEYPAD);
        }
        Ok(input_esc_type::INPUT_ESC_DECKPNM) => {
            sctx.mode_clear(mode_flag::MODE_KKEYPAD);
        }
        Ok(input_esc_type::INPUT_ESC_DECSC) => input_save_state(ictx, sctx),
        Ok(input_esc_type::INPUT_ESC_DECRC) => input_restore_state(ictx, sctx),
        Ok(input_esc_type::INPUT_ESC_DECALN) => sctx.alignmenttest(),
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

/// Execute a control sequence that the state machine collected.
fn input_csi_dispatch(ictx: &mut input_ctx, sctx: &mut screen_write_ctx<'_>) -> i32 {
    let __func__ = "input_csi_dispatch";

    if ictx.flags.intersects(input_flags::INPUT_DISCARD) {
        return 0;
    }

    log_debug!(
        "{}: '{}' \"{}\" \"{}\"",
        __func__,
        ictx.ch as u8 as char,
        _b(&ictx.interm_buf),
        _b(&ictx.param_buf)
    );

    if input_split(&mut *ictx).is_err() {
        return 0;
    }
    input_csi_execute(ictx, sctx);
    0
}

/// Parse a whole control sequence whose parameters are all numbers or empty, from `buf` (the
/// bytes after `ESC [`), without the state machine, and execute it. Returns the number of bytes
/// used; 0 if it is not such a sequence or is not all there, so the state machine takes it.
fn input_csi_parse(ictx: &mut input_ctx, sctx: &mut screen_write_ctx<'_>, buf: &[u8]) -> usize {
    // With logging on, the state machine logs each step.
    if log_get_level() != 0 {
        return 0;
    }
    input_clear_params(ictx);

    let mut nparams = 0;
    let mut n: Option<i32> = None;
    // The parameters fit in the buffer of the collector, as they must there.
    for (i, &ch) in buf.iter().take(ictx.param_buf.len()).enumerate() {
        match ch {
            b'0'..=b'9' => {
                let v = n.unwrap_or(0);
                if v >= i32::MAX / 10 {
                    return 0;
                }
                n = Some(v * 10 + i32::from(ch - b'0'));
                continue;
            }
            b';' | b'@'..=b'~' => {}
            _ => return 0,
        }
        if i != 0 || ch == b';' {
            if nparams == INPUT_PARAMS - 1 {
                return 0;
            }
            ictx.param_list[nparams] = n.map_or(InputParam::Missing, InputParam::Number);
            nparams += 1;
        }
        if ch != b';' {
            input_clear(ictx);
            ictx.ch = i32::from(ch);
            ictx.param_list_len = nparams as u32;
            input_csi_execute(ictx, sctx);
            input_ground(ictx);
            return i + 1;
        }
        n = None;
    }
    0
}

/// Execute a control sequence: the final byte is in `ch`, the intermediates and the parameters are
/// collected.
fn input_csi_execute(ictx: &mut input_ctx, sctx: &mut screen_write_ctx<'_>) {
    let __func__ = "input_csi_execute";
    let bg: u32 = ictx.cell.cell.bg as u32;

    let Ok(entry) = INPUT_CSI_TABLE.binary_search_by(|e| input_table_compare(ictx, e).reverse())
    else {
        log_debug!("{}: unknown '{}'", __func__, ictx.ch);
        return;
    };

    match input_csi_type::try_from(INPUT_CSI_TABLE[entry].type_) {
        Ok(input_csi_type::INPUT_CSI_CBT) => {
            // Find the previous tab point, n times.
            let s = sctx.screen_mut();
            let mut cx = s.cx;
            if cx > s.grid().sx - 1 {
                cx = s.grid().sx - 1;
            }
            let mut n = input_get(ictx, 0, 1, 1);
            if n != -1 {
                while cx > 0 && n > 0 {
                    n -= 1;
                    loop {
                        cx -= 1;
                        if cx == 0 || s.tabs.as_ref().unwrap().bit_test(cx) {
                            break;
                        }
                    }
                }
                s.cx = cx;
            }
        }
        Ok(input_csi_type::INPUT_CSI_CHT) => {
            // Find the next tab point, n times (the last column stops it).
            let s = sctx.screen_mut();
            let last = s.grid().sx - 1;
            let mut cx = s.cx.min(last);
            let mut n = input_get(ictx, 0, 1, 1);
            if n != -1 {
                while cx < last && n > 0 {
                    n -= 1;
                    loop {
                        cx += 1;
                        if cx >= last || s.tabs.as_ref().is_some_and(|tabs| tabs.bit_test(cx)) {
                            break;
                        }
                    }
                }
                s.cx = cx;
            }
        }
        Ok(input_csi_type::INPUT_CSI_CUB) => {
            let n = input_get(ictx, 0, 1, 1);
            if n != -1 {
                sctx.cursorleft(n as u32);
            }
        }
        Ok(input_csi_type::INPUT_CSI_CUD) => {
            let n = input_get(ictx, 0, 1, 1);
            if n != -1 {
                sctx.cursordown(n as u32);
            }
        }
        Ok(input_csi_type::INPUT_CSI_CUF) => {
            let n = input_get(ictx, 0, 1, 1);
            if n != -1 {
                sctx.cursorright(n as u32);
            }
        }
        Ok(input_csi_type::INPUT_CSI_CUP) => {
            let n = input_get(ictx, 0, 1, 1);
            let m = input_get(ictx, 1, 1, 1);
            if n != -1 && m != -1 {
                sctx.cursormove(m - 1, n - 1, 1);
            }
        }
        Ok(input_csi_type::INPUT_CSI_MODSET) => {
            let n = input_get(ictx, 0, 0, 0);
            if n == 4 {
                let m = input_get(ictx, 1, 0, 0);

                // Set the extended key reporting mode as per the client
                // request, unless "extended-keys" is set to "off".
                let ek = options_global_number("extended-keys");
                if ek != 0 {
                    sctx.mode_clear(EXTENDED_KEY_MODES);
                    if m == 2 {
                        sctx.mode_set(mode_flag::MODE_KEYS_EXTENDED_2);
                    } else if m == 1 || ek == 2 {
                        sctx.mode_set(mode_flag::MODE_KEYS_EXTENDED);
                    }
                }
            }
        }
        Ok(input_csi_type::INPUT_CSI_MODOFF) => {
            let n = input_get(ictx, 0, 0, 0);
            if n == 4 {
                // Clear the extended key reporting mode as per the client
                // request, unless "extended-keys always" forces into mode 1.
                sctx.mode_clear(mode_flag::MODE_KEYS_EXTENDED | mode_flag::MODE_KEYS_EXTENDED_2);
                if options_global_number("extended-keys") == 2 {
                    sctx.mode_set(mode_flag::MODE_KEYS_EXTENDED);
                }
            }
        }
        Ok(input_csi_type::INPUT_CSI_WINOPS) => input_csi_dispatch_winops(ictx, sctx),
        Ok(input_csi_type::INPUT_CSI_CUU) => {
            let n = input_get(ictx, 0, 1, 1);
            if n != -1 {
                sctx.cursorup(n as u32);
            }
        }
        Ok(input_csi_type::INPUT_CSI_CNL) => {
            let n = input_get(ictx, 0, 1, 1);
            if n != -1 {
                sctx.carriagereturn();
                sctx.cursordown(n as u32);
            }
        }
        Ok(input_csi_type::INPUT_CSI_CPL) => {
            let n = input_get(ictx, 0, 1, 1);
            if n != -1 {
                sctx.carriagereturn();
                sctx.cursorup(n as u32);
            }
        }
        Ok(input_csi_type::INPUT_CSI_DA) => match input_get(ictx, 0, 0, 0) {
            -1 => (),
            0 => {
                // With set-clipboard on, the reply names OSC 52 support.
                let clip = if options_global_number("set-clipboard") == 2 {
                    ";52"
                } else {
                    ""
                };
                #[cfg(feature = "images")]
                {
                    input_reply!(ictx, "\x1b[?1;2;4{clip}c");
                }
                #[cfg(not(feature = "images"))]
                {
                    input_reply!(ictx, "\x1b[?1;2{clip}c");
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
                sctx.clearcharacter(n as u32, bg);
            }
        }
        Ok(input_csi_type::INPUT_CSI_DCH) => {
            let n = input_get(ictx, 0, 1, 1);
            if n != -1 {
                sctx.deletecharacter(n as u32, bg);
            }
        }
        Ok(input_csi_type::INPUT_CSI_DECSTBM) => {
            let n = input_get(ictx, 0, 1, 1);
            let m = input_get(ictx, 1, 1, sctx.screen().grid().sy as i32);
            if n != -1 && m != -1 {
                sctx.scrollregion((n - 1) as u32, (m - 1) as u32);
            }
        }
        Ok(input_csi_type::INPUT_CSI_DL) => {
            let n = input_get(ictx, 0, 1, 1);
            if n != -1 {
                sctx.deleteline(n as u32, bg);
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
                    if sctx.screen().mode.intersects(mode_flag::MODE_INSERT) {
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
            let s = sctx.screen();
            let set = |flags: mode_flag| if s.mode.intersects(flags) { 1 } else { 2 };
            let n = match m {
                1 => set(mode_flag::MODE_KCURSOR), // DECCKM
                3 => 4,                            // DECCOLM: always reset
                6 => set(mode_flag::MODE_ORIGIN),  // DECOM
                7 => set(mode_flag::MODE_WRAP),    // DECAWM
                12 => {
                    // Cursor blink: 1 = blink, 2 = steady.
                    if s.cstyle != screen_cursor_style::SCREEN_CURSOR_DEFAULT
                        || s.mode.intersects(mode_flag::MODE_CURSOR_BLINKING_SET)
                    {
                        set(mode_flag::MODE_CURSOR_BLINKING)
                    } else {
                        let p = input_pane_number(ictx, "cursor-style");

                        // Blink for 1, 3 and 5, steady for 0, 2, 4 and 6.
                        if p == 1 || p == 3 || p == 5 { 1 } else { 2 }
                    }
                }
                25 => set(mode_flag::MODE_CURSOR), // DECTCEM
                // Alternate screen.
                47 | 1047 | 1049 => {
                    if s.saved_grid.is_some() {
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
            6 => {
                let s = sctx.screen();
                input_reply!(ictx, "\x1b[{};{}R", s.cy + 1, s.cx + 1);
            }
            _ => log_debug!("{}: unknown '{}'", __func__, ictx.ch as u8 as char),
        },
        Ok(input_csi_type::INPUT_CSI_ED) => {
            match input_get(ictx, 0, 0, 0) {
                -1 => (),
                0 => sctx.clearendofscreen(bg),
                1 => sctx.clearstartofscreen(bg),
                2 => sctx.clearscreen(bg),
                3 => {
                    if input_get(ictx, 1, 0, 0) == 0 {
                        // Linux console extension to clear history
                        // (for example before locking the screen).
                        sctx.clearhistory();
                    }
                }
                _ => log_debug!("{}: unknown '{}'", __func__, ictx.ch as u8 as char),
            }
        }
        Ok(input_csi_type::INPUT_CSI_EL) => match input_get(ictx, 0, 0, 0) {
            -1 => (),
            0 => sctx.clearendofline(bg),
            1 => sctx.clearstartofline(bg),
            2 => sctx.clearline(bg),
            _ => log_debug!("{}: unknown '{}'", __func__, ictx.ch as u8 as char),
        },
        Ok(input_csi_type::INPUT_CSI_HPA) => {
            let n = input_get(ictx, 0, 1, 1);
            if n != -1 {
                sctx.cursormove(n - 1, -1, 1);
            }
        }
        Ok(input_csi_type::INPUT_CSI_ICH) => {
            let n = input_get(ictx, 0, 1, 1);
            if n != -1 {
                sctx.insertcharacter(n as u32, bg);
            }
        }
        Ok(input_csi_type::INPUT_CSI_IL) => {
            let n = input_get(ictx, 0, 1, 1);
            if n != -1 {
                sctx.insertline(n as u32, bg);
            }
        }
        Ok(input_csi_type::INPUT_CSI_REP) => {
            let mut n = input_get(ictx, 0, 1, 1);
            if n != -1 {
                let mut end = sctx.screen().grid().sx;
                if sctx.screen().mode.intersects(mode_flag::MODE_WRAP) {
                    end *= 2;
                }
                // After a resize in the alternate screen the cursor can be past the last column.
                let m = end.saturating_sub(sctx.screen().cx);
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
                        sctx.collect_add(&ictx.cell.cell);
                    }
                }
            }
        }
        Ok(input_csi_type::INPUT_CSI_RCP) => input_restore_state(ictx, sctx),
        Ok(input_csi_type::INPUT_CSI_RM) => input_csi_dispatch_rm(ictx, sctx),
        Ok(input_csi_type::INPUT_CSI_RM_PRIVATE) => input_csi_dispatch_rm_private(ictx, sctx),
        Ok(input_csi_type::INPUT_CSI_SCP) => input_save_state(ictx, sctx),
        Ok(input_csi_type::INPUT_CSI_SGR) => input_csi_dispatch_sgr(ictx),
        Ok(input_csi_type::INPUT_CSI_SM) => input_csi_dispatch_sm(ictx, sctx),
        Ok(input_csi_type::INPUT_CSI_SM_PRIVATE) => input_csi_dispatch_sm_private(ictx, sctx),
        Ok(input_csi_type::INPUT_CSI_SM_GRAPHICS) => input_csi_dispatch_sm_graphics(ictx),
        Ok(input_csi_type::INPUT_CSI_SU) => {
            let n = input_get(ictx, 0, 1, 1);
            if n != -1 {
                sctx.scrollup(n as u32, bg);
            }
        }
        Ok(input_csi_type::INPUT_CSI_SD) => {
            let n = input_get(ictx, 0, 1, 1);
            if n != -1 {
                sctx.scrolldown(n as u32, bg);
            }
        }
        Ok(input_csi_type::INPUT_CSI_TBC) => match input_get(ictx, 0, 0, 0) {
            -1 => (),
            0 => {
                let s = sctx.screen_mut();
                if s.cx < s.grid().sx {
                    s.tabs.as_mut().unwrap().bit_clear(s.cx);
                }
            }
            3 => {
                let s = sctx.screen_mut();
                let sx = s.grid().sx;
                s.tabs.as_mut().unwrap().bit_nclear(0, sx - 1);
            }
            _ => log_debug!("{}: unknown '{}'", __func__, ictx.ch as u8 as char),
        },
        Ok(input_csi_type::INPUT_CSI_VPA) => {
            let n = input_get(ictx, 0, 1, 1);
            if n != -1 {
                sctx.cursormove(-1, n - 1, 1);
            }
        }
        Ok(input_csi_type::INPUT_CSI_DECSCUSR) => {
            let n = input_get(ictx, 0, 0, 0);
            if n != -1 {
                let s = sctx.screen_mut();
                screen_set_cursor_style(n as u32, &mut s.cstyle, &mut s.mode);
                if n == 0 {
                    // Go back to default blinking state.
                    sctx.mode_clear(mode_flag::MODE_CURSOR_BLINKING_SET);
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
}

/// Handle CSI RM.
fn input_csi_dispatch_rm(ictx: &input_ctx, sctx: &mut screen_write_ctx<'_>) {
    for i in 0..ictx.param_list_len {
        match input_get(ictx, i, 0, -1) {
            -1 => (),
            4 => sctx.mode_clear(mode_flag::MODE_INSERT), // IRM
            34 => sctx.mode_set(mode_flag::MODE_CURSOR_VERY_VISIBLE),
            _ => log_debug!("input_csi_dispatch_rm: unknown '{}'", ictx.ch as u8 as char),
        }
    }
}

/// Handle CSI private RM.
fn input_csi_dispatch_rm_private(ictx: &mut input_ctx, sctx: &mut screen_write_ctx<'_>) {
    for i in 0..ictx.param_list_len {
        match input_get(ictx, i, 0, -1) {
            -1 => (),

            1 => sctx.mode_clear(mode_flag::MODE_KCURSOR), // DECCKM
            3 => {
                // DECCOLM
                sctx.cursormove(0, 0, 1);
                sctx.clearscreen(ictx.cell.cell.bg as u32);
            }
            6 => {
                // DECOM
                sctx.mode_clear(mode_flag::MODE_ORIGIN);
                sctx.cursormove(0, 0, 1);
            }
            7 => sctx.mode_clear(mode_flag::MODE_WRAP), // DECAWM
            12 => {
                sctx.mode_clear(mode_flag::MODE_CURSOR_BLINKING);
                sctx.mode_set(mode_flag::MODE_CURSOR_BLINKING_SET);
            }
            25 => sctx.mode_clear(mode_flag::MODE_CURSOR), // TCEM
            1000..=1003 => sctx.mode_clear(ALL_MOUSE_MODES),
            1004 => sctx.mode_clear(mode_flag::MODE_FOCUSON),
            1005 => sctx.mode_clear(mode_flag::MODE_MOUSE_UTF8),
            1006 => sctx.mode_clear(mode_flag::MODE_MOUSE_SGR),
            47 | 1047 => sctx.alternateoff(Some(&mut ictx.cell.cell), false),
            1049 => sctx.alternateoff(Some(&mut ictx.cell.cell), true),
            2004 => sctx.mode_clear(mode_flag::MODE_BRACKETPASTE),
            2031 => {
                sctx.mode_clear(mode_flag::MODE_THEME_UPDATES);
                if let Some(pane) = ictx.pane() {
                    window_pane_clear_flags_id(pane, window_pane_flags::PANE_THEMECHANGED);
                }
            }
            // Synchronized output.
            2026 => sctx.end_sync(),
            _ => log_debug!(
                "{}: unknown '{}'",
                "input_csi_dispatch_rm_private",
                ictx.ch as u8 as char
            ),
        }
    }
}

/// Handle CSI SM.
fn input_csi_dispatch_sm(ictx: &input_ctx, sctx: &mut screen_write_ctx<'_>) {
    for i in 0..ictx.param_list_len {
        match input_get(ictx, i, 0, -1) {
            -1 => (),
            4 => sctx.mode_set(mode_flag::MODE_INSERT), // IRM
            34 => sctx.mode_clear(mode_flag::MODE_CURSOR_VERY_VISIBLE),
            _ => log_debug!(
                "{}: unknown '{}'",
                "input_csi_dispatch_sm",
                ictx.ch as u8 as char
            ),
        }
    }
}

/// Handle CSI private SM.
fn input_csi_dispatch_sm_private(ictx: &input_ctx, sctx: &mut screen_write_ctx<'_>) {
    for i in 0..ictx.param_list_len {
        match input_get(ictx, i, 0, -1) {
            -1 => (),
            1 => sctx.mode_set(mode_flag::MODE_KCURSOR), // DECCKM
            3 => {
                // DECCOLM
                sctx.cursormove(0, 0, 1);
                sctx.clearscreen(ictx.cell.cell.bg as u32);
            }
            6 => {
                // DECOM
                sctx.mode_set(mode_flag::MODE_ORIGIN);
                sctx.cursormove(0, 0, 1);
            }
            7 => sctx.mode_set(mode_flag::MODE_WRAP), // DECAWM
            12 => {
                sctx.mode_set(mode_flag::MODE_CURSOR_BLINKING);
                sctx.mode_set(mode_flag::MODE_CURSOR_BLINKING_SET);
            }
            25 => sctx.mode_set(mode_flag::MODE_CURSOR), // TCEM
            1000 => {
                sctx.mode_clear(ALL_MOUSE_MODES);
                sctx.mode_set(mode_flag::MODE_MOUSE_STANDARD);
            }
            1002 => {
                sctx.mode_clear(ALL_MOUSE_MODES);
                sctx.mode_set(mode_flag::MODE_MOUSE_BUTTON);
            }
            1003 => {
                sctx.mode_clear(ALL_MOUSE_MODES);
                sctx.mode_set(mode_flag::MODE_MOUSE_ALL);
            }
            1004 => sctx.mode_set(mode_flag::MODE_FOCUSON),
            1005 => sctx.mode_set(mode_flag::MODE_MOUSE_UTF8),
            1006 => sctx.mode_set(mode_flag::MODE_MOUSE_SGR),
            47 | 1047 => sctx.alternateon(&ictx.cell.cell, false),
            1049 => sctx.alternateon(&ictx.cell.cell, true),
            2004 => sctx.mode_set(mode_flag::MODE_BRACKETPASTE),
            2031 => {
                sctx.mode_set(mode_flag::MODE_THEME_UPDATES);
                if let Some(pane) = ictx.pane() {
                    input_update_last_theme(pane);
                }
            }
            // Synchronized output.
            2026 => {
                if let Some(pane) = ictx.pane() {
                    screen_write_start_sync_id(pane);
                    sctx.update_batch();
                }
            }
            _ => log_debug!(
                "{}: unknown '{}'",
                "input_csi_dispatch_sm_private",
                ictx.ch as u8 as char
            ),
        }
    }
}

/// Handle CSI graphics SM.
#[cfg_attr(not(feature = "images"), expect(unused_variables))]
#[cfg_attr(not(feature = "images"), expect(clippy::needless_pass_by_ref_mut))]
fn input_csi_dispatch_sm_graphics(ictx: &mut input_ctx) {
    #[cfg(feature = "images")]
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
fn input_csi_dispatch_winops(ictx: &mut input_ctx, sctx: &mut screen_write_ctx<'_>) {
    let (x, y) = {
        let gd = sctx.screen().grid();
        (gd.sx, gd.sy)
    };
    // The window of the pane, and the size of a cell in pixels (none for a parser with no pane).
    let w = ictx.pane().and_then(pane_window_id);
    let pixels = w.and_then(window_size_id);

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
                if let Some((_, _, xpixel, ypixel)) = pixels {
                    input_reply!(ictx, "\x1b[4;{};{}t", y * ypixel, x * xpixel);
                }
            }
            15 => {
                if let Some((_, _, xpixel, ypixel)) = pixels {
                    input_reply!(ictx, "\x1b[5;{};{}t", y * ypixel, x * xpixel,);
                }
            }
            16 => {
                if let Some((_, _, xpixel, ypixel)) = pixels {
                    input_reply!(ictx, "\x1b[6;{};{}t", ypixel, xpixel);
                }
            }
            18 => input_reply!(ictx, "\x1b[8;{};{}t", y, x),
            19 => input_reply!(ictx, "\x1b[9;{};{}t", y, x),
            22 => {
                m += 1;
                match input_get(ictx, m as u32, 0, -1) {
                    -1 => return,
                    0 | 2 => screen_push_title(sctx.screen_mut()),
                    _ => (),
                }
            }
            23 => {
                m += 1;
                match input_get(ictx, m as u32, 0, -1) {
                    -1 => return,
                    0 | 2 => {
                        screen_pop_title(sctx.screen_mut());
                        if let Some(pane) = ictx.pane() {
                            // A copy: a hook of the event can set the title of the screen.
                            let title = sctx.screen().title().to_vec();
                            input_fire_pane_title_changed(pane, &title);
                            if let Some(w) = w {
                                server_redraw_window_borders_id(w);
                                server_status_window_id(w);
                            }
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

/// Helper for 256 colour SGR.
fn input_csi_dispatch_sgr_256_do(ictx: &mut input_ctx, fgbg: i32, c: i32) -> i32 {
    let gc = &mut ictx.cell.cell;

    if c == -1 || c > 255 {
        match fgbg {
            38 => gc.fg = 8,
            48 => gc.bg = 8,
            _ => (),
        }
    } else {
        match fgbg {
            38 => gc.fg = c | COLOUR_FLAG_256,
            48 => gc.bg = c | COLOUR_FLAG_256,
            58 => gc.us = c | COLOUR_FLAG_256,
            _ => (),
        }
    }

    1
}

/// Handle CSI SGR for 256 colours.
fn input_csi_dispatch_sgr_256(ictx: &mut input_ctx, fgbg: i32, i: &mut u32) {
    let c = input_get(ictx, *i + 1, 0, -1);
    if input_csi_dispatch_sgr_256_do(ictx, fgbg, c) != 0 {
        *i += 1;
    }
}

/// Helper for RGB colour SGR.
fn input_csi_dispatch_sgr_rgb_do(ictx: &mut input_ctx, fgbg: i32, r: i32, g: i32, b: i32) -> i32 {
    let gc = &mut ictx.cell.cell;

    if r == -1 || r > 255 || g == -1 || g > 255 || b == -1 || b > 255 {
        return 0;
    }

    match fgbg {
        38 => gc.fg = colour_join_rgb(r as u8, g as u8, b as u8),
        48 => gc.bg = colour_join_rgb(r as u8, g as u8, b as u8),
        58 => gc.us = colour_join_rgb(r as u8, g as u8, b as u8),
        _ => (),
    }

    1
}

/// Handle CSI SGR for RGB colours.
fn input_csi_dispatch_sgr_rgb(ictx: &mut input_ctx, fgbg: i32, i: &mut u32) {
    let r = input_get(ictx, *i + 1, 0, -1);
    let g = input_get(ictx, *i + 2, 0, -1);
    let b = input_get(ictx, *i + 3, 0, -1);
    if input_csi_dispatch_sgr_rgb_do(ictx, fgbg, r, g, b) != 0 {
        *i += 3;
    }
}

/// The fields of a colon list as numbers (-1 for an empty field) and how many there are. None if a
/// field is not a number, or if the list has eight fields or more: SGR does nothing then.
fn input_sgr_colon_fields(s: &[u8]) -> Option<([i32; 8], usize)> {
    let mut n = 0;
    let mut p: [i32; 8] = [-1; 8];

    for field in s.split(|&b| b == b':') {
        if !field.is_empty() {
            p[n] = input_number(field)?;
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
fn input_csi_dispatch_sgr_colon(ictx: &mut input_ctx, mut i: u32) {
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
        let gc = &mut ictx.cell.cell;
        match p[1] {
            0 => gc.attr &= !GRID_ATTR_ALL_UNDERSCORE,
            1 => {
                gc.attr &= !GRID_ATTR_ALL_UNDERSCORE;
                gc.attr |= grid_attr::GRID_ATTR_UNDERSCORE;
            }
            2 => {
                gc.attr &= !GRID_ATTR_ALL_UNDERSCORE;
                gc.attr |= grid_attr::GRID_ATTR_UNDERSCORE_2;
            }
            3 => {
                gc.attr &= !GRID_ATTR_ALL_UNDERSCORE;
                gc.attr |= grid_attr::GRID_ATTR_UNDERSCORE_3;
            }
            4 => {
                gc.attr &= !GRID_ATTR_ALL_UNDERSCORE;
                gc.attr |= grid_attr::GRID_ATTR_UNDERSCORE_4;
            }
            5 => {
                gc.attr &= !GRID_ATTR_ALL_UNDERSCORE;
                gc.attr |= grid_attr::GRID_ATTR_UNDERSCORE_5;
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

/// Handle CSI SGR.
fn input_csi_dispatch_sgr(ictx: &mut input_ctx) {
    if ictx.param_list_len == 0 {
        ictx.cell.cell = GRID_DEFAULT_CELL;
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
                2 => input_csi_dispatch_sgr_rgb(ictx, n, &mut i),
                5 => input_csi_dispatch_sgr_256(ictx, n, &mut i),
                _ => (),
            }
            i += 1;
            continue;
        }

        let gc = &mut ictx.cell.cell;
        match n {
            0 => {
                let link = gc.link;
                *gc = GRID_DEFAULT_CELL;
                gc.link = link;
            }
            1 => gc.attr |= grid_attr::GRID_ATTR_BRIGHT,
            2 => gc.attr |= grid_attr::GRID_ATTR_DIM,
            3 => gc.attr |= grid_attr::GRID_ATTR_ITALICS,
            4 => {
                gc.attr &= !GRID_ATTR_ALL_UNDERSCORE;
                gc.attr |= grid_attr::GRID_ATTR_UNDERSCORE;
            }
            5 | 6 => gc.attr |= grid_attr::GRID_ATTR_BLINK,
            7 => gc.attr |= grid_attr::GRID_ATTR_REVERSE,
            8 => gc.attr |= grid_attr::GRID_ATTR_HIDDEN,
            9 => gc.attr |= grid_attr::GRID_ATTR_STRIKETHROUGH,
            21 => {
                gc.attr &= !GRID_ATTR_ALL_UNDERSCORE;
                gc.attr |= grid_attr::GRID_ATTR_UNDERSCORE_2;
            }
            22 => gc.attr &= !(grid_attr::GRID_ATTR_BRIGHT | grid_attr::GRID_ATTR_DIM),
            23 => gc.attr &= !grid_attr::GRID_ATTR_ITALICS,
            24 => gc.attr &= !GRID_ATTR_ALL_UNDERSCORE,
            25 => gc.attr &= !grid_attr::GRID_ATTR_BLINK,
            27 => gc.attr &= !grid_attr::GRID_ATTR_REVERSE,
            28 => gc.attr &= !grid_attr::GRID_ATTR_HIDDEN,
            29 => gc.attr &= !grid_attr::GRID_ATTR_STRIKETHROUGH,
            30..=37 => gc.fg = n - 30,
            39 => gc.fg = 8,
            40..=47 => gc.bg = n - 40,
            49 => gc.bg = 8,
            53 => gc.attr |= grid_attr::GRID_ATTR_OVERLINE,
            55 => gc.attr &= !grid_attr::GRID_ATTR_OVERLINE,
            59 => gc.us = 8,
            90..=97 => gc.fg = n,
            100..=107 => gc.bg = n - 10,
            _ => (),
        }
        i += 1;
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
fn input_handle_decrqss(ictx: &mut input_ctx, sctx: &screen_write_ctx<'_>, data: &[u8]) -> i32 {
    let s = sctx.screen();

    if data.len() < 3 || data[1] != b' ' || data[2] != b'q' {
        // Unrecognized DECRQSS: send DCS 0 $ r Pt ST.
        input_reply!(ictx, "\x1bP0$r\x1b\\");
        return 0;
    }

    // Cursor style query: DCS $ q SP q
    // Reply: DCS 1 $ r SP q <Ps> SP q ST
    let ps = if matches!(
        s.cstyle,
        screen_cursor_style::SCREEN_CURSOR_BLOCK
            | screen_cursor_style::SCREEN_CURSOR_UNDERLINE
            | screen_cursor_style::SCREEN_CURSOR_BAR
    ) {
        let blinking = s.mode.intersects(mode_flag::MODE_CURSOR_BLINKING);
        match s.cstyle {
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
        let opt_ps = input_pane_number(ictx, "cursor-style");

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
        s.cstyle as i32,
        s.mode.bits()
    );

    input_reply!(ictx, "\x1bP1$r q{} q\x1b\\", ps);
    0
}

/// DCS terminator (ST) received. The handler reads the string that was collected as bytes, so the
/// string leaves the parser for the call.
fn input_dcs_dispatch(ictx: &mut input_ctx, sctx: &mut screen_write_ctx<'_>) -> i32 {
    let buf = std::mem::take(&mut ictx.input_buf);
    let rc = input_dcs_bytes(ictx, sctx, buf.split_last().map_or(&[][..], |(_, s)| s));
    ictx.input_buf = buf;
    rc
}

/// DCS terminator (ST) received, with the string that was collected.
fn input_dcs_bytes(ictx: &mut input_ctx, sctx: &mut screen_write_ctx<'_>, data: &[u8]) -> i32 {
    let func = "input_dcs_dispatch";

    let len = data.len();

    if ictx.flags.intersects(input_flags::INPUT_DISCARD) {
        log_debug!("{}: {} bytes (discard)", func, len);
        return 0;
    }

    // DCS sequences with intermediate byte '$' (includes DECRQSS). DCS '$' is currently only
    // used by DECRQSS: DCS $ q Pt ST.
    if ictx.interm_len == 1 && ictx.interm_buf[0] == b'$' && data.first() == Some(&b'q') {
        return input_handle_decrqss(ictx, sctx, data);
    }

    #[cfg(feature = "images")]
    {
        use crate::image_grid::image_write;
        use crate::image_sixel::{sixel_parse, sixel_to_image};
        use crate::image_store::Limits;

        if let Some(pane) = ictx.pane()
            && data.first() == Some(&b'q')
            && ictx.interm_len == 0
        {
            let pixels = pane_window_id(pane).and_then(window_size_id);
            if input_split(&mut *ictx).is_err() {
                return 0;
            }
            let p2 = input_get(ictx, 1, 0, 0).max(0) as u32;
            if let Some((_, _, xpixel, ypixel)) = pixels {
                let limits = Limits::from_options();
                let image = sixel_parse(data, p2, xpixel, ypixel, limits.size)
                    .and_then(|si| sixel_to_image(&si, &limits));
                if let Some(image) = image {
                    image_write(sctx, &image, ictx.cell.cell.bg as _, false);
                }
            }
        }
    }

    let allow_passthrough = input_pane_number(ictx, "allow-passthrough");
    if allow_passthrough == 0 {
        return 0;
    }
    log_debug!("{}: \"{}\"", func, _b(data));

    if let Some(rest) = data.strip_prefix(b"tmux;") {
        sctx.rawstring(rest, allow_passthrough == 2);
    }

    0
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
fn input_exit_osc(ictx: &mut input_ctx, sctx: &mut screen_write_ctx<'_>) {
    if ictx.flags.intersects(input_flags::INPUT_DISCARD) {
        return;
    }
    // The handlers read the string that was collected as bytes, so the string leaves the parser
    // for the call.
    let buf = std::mem::take(&mut ictx.input_buf);
    input_osc_bytes(ictx, sctx, buf.split_last().map_or(&[][..], |(_, s)| s));
    ictx.input_buf = buf;
}

/// OSC terminator (ST) received, with the string that was collected: the number of the sequence,
/// then (after a semicolon, or nothing) the argument.
fn input_osc_bytes(ictx: &mut input_ctx, sctx: &mut screen_write_ctx<'_>, data: &[u8]) {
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
        0 | 2 => input_set_title(ictx, sctx, p),
        4 => input_osc_4(ictx, sctx, p),
        7 => input_osc_7(ictx, sctx, p),
        8 => input_osc_8(ictx, sctx, p),
        9 => input_osc_9(ictx, sctx, p),
        10 => input_osc_10(ictx, sctx, p),
        11 => input_osc_11(ictx, sctx, p),
        12 => input_osc_12(ictx, sctx, p),
        52 => input_osc_52(ictx, p),
        104 => input_osc_104(ictx, sctx, p),
        110 => input_osc_110(ictx, sctx, p),
        111 => input_osc_111(ictx, sctx, p),
        112 => input_osc_112(sctx, p),
        133 => input_osc_133(ictx, sctx, p),
        7501 => input_osc_7501(ictx, p),
        _ => log_debug!("{}: unknown '{}'", "input_exit_osc", option),
    }
}

/// Redraw the borders and the status lines of the window of a pane.
fn input_redraw_pane_window(pane: PaneId) {
    if let Some(w) = pane_window_id(pane) {
        server_redraw_window_borders_id(w);
        server_status_window_id(w);
    }
}

/// Set the title of the screen, if the pane of the parser allows it (OSC 0, OSC 2 and APC): fire
/// the event and redraw the borders and the status lines if the title changed.
fn input_set_title(ictx: &input_ctx, sctx: &mut screen_write_ctx<'_>, title: &[u8]) {
    if let Some(pane) = ictx.pane()
        && input_pane_number(ictx, "allow-set-title") != 0
        && screen_set_title(sctx.screen_mut(), title, true)
    {
        input_fire_pane_title_changed(pane, title);
        input_redraw_pane_window(pane);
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
fn input_exit_apc(ictx: &mut input_ctx, sctx: &mut screen_write_ctx<'_>) {
    if ictx.flags.intersects(input_flags::INPUT_DISCARD) {
        return;
    }
    let buf = std::mem::take(&mut ictx.input_buf);
    input_apc_bytes(ictx, sctx, buf.split_last().map_or(&[][..], |(_, s)| s));
    ictx.input_buf = buf;
}

/// APC terminator (ST) received, with the string that was collected: it is the title, except for
/// a command of the Kitty graphics protocol.
#[cfg_attr(not(feature = "images"), expect(clippy::needless_pass_by_ref_mut))]
fn input_apc_bytes(ictx: &mut input_ctx, sctx: &mut screen_write_ctx<'_>, title: &[u8]) {
    log_debug!("input_exit_apc: \"{}\"", _b(title));

    #[cfg(feature = "images")]
    if let Some(pane) = ictx.pane()
        && let [b'G', command @ ..] = title
        && !command.is_empty()
    {
        use crate::image_kitty::{kitty_parse_input, kitty_state_new};

        let pixels = pane_window_id(pane)
            .and_then(window_size_id)
            .map_or((0, 0), |(_, _, xpixel, ypixel)| (xpixel, ypixel));
        let state = ictx.kitty.get_or_insert_with(kitty_state_new);
        let bg = ictx.cell.cell.bg as _;
        if let Some(reply) = kitty_parse_input(state, sctx, pixels, bg, command) {
            input_queue_reply(ictx, reply);
        }
        return;
    }
    input_set_title(ictx, sctx, title);
}

/// Rename string started.
fn input_enter_rename(ictx: &mut input_ctx) {
    log_debug!("input_enter_rename");

    input_clear(ictx);
    input_start_ground_timer(ictx);
    ictx.flags &= !input_flags::INPUT_LAST;
}

/// Rename terminator (ST) received.
fn input_exit_rename(ictx: &input_ctx) {
    let Some(pane) = ictx.pane() else {
        return;
    };
    if ictx.flags.intersects(input_flags::INPUT_DISCARD) {
        return;
    }
    let allowed = options_read(&[OptionsOwner::Pane(pane)], |sets| {
        sets[0].number("allow-rename")
    });
    if allowed.unwrap_or(0) == 0 {
        return;
    }
    let name = until_nul(&ictx.input_buf);
    log_debug!("{}: \"{}\"", "input_exit_rename", _b(name));

    if !utf8_isvalid(name) {
        return;
    }
    let Some(w) = pane_window_id(pane) else {
        return;
    };

    if ictx.input_len() == 0 {
        options_write(OptionsOwner::Window(w), |oo| {
            _ = options_remove_or_default_name(oo, "automatic-rename", None);
        });
        let automatic = options_read(&[OptionsOwner::Window(w)], |sets| {
            sets[0].number("automatic-rename")
        });
        if automatic.unwrap_or(0) == 0 {
            window_set_name_id(w, b"", true);
        }
    } else {
        options_write(OptionsOwner::Window(w), |oo| {
            oo.set_number("automatic-rename", 0);
        });
        window_set_name_id(w, name, true);
    }
    server_redraw_window_borders_id(w);
    server_status_window_id(w);
}

/// Open UTF-8 character.
fn input_top_bit_set(ictx: &mut input_ctx, sctx: &mut screen_write_ctx<'_>) -> i32 {
    ictx.flags &= !input_flags::INPUT_LAST;

    if ictx.utf8started == 0 {
        ictx.utf8started = 1;
        if utf8_open(&mut ictx.utf8data, ictx.ch as u8) != utf8_state::UTF8_MORE {
            input_stop_utf8(ictx, sctx);
        }
        return 0;
    }

    match utf8_append(&mut ictx.utf8data, ictx.ch as u8) {
        utf8_state::UTF8_MORE => return 0,
        utf8_state::UTF8_ERROR => {
            input_stop_utf8(ictx, sctx);
            return 0;
        }
        utf8_state::UTF8_DONE => (),
    }
    ictx.utf8started = 0;

    // log_debug!("input_top_bit_set {} '%*s' (width {})", (*ud).size, (int)(*ud).size, (*ud).data, (*ud).width);

    utf8_copy(&mut ictx.cell.cell.data, &ictx.utf8data);
    sctx.collect_add(&ictx.cell.cell);

    utf8_copy(&mut ictx.last, &ictx.cell.cell.data);
    ictx.flags |= input_flags::INPUT_LAST;

    0
}

/// The reply with the colour `c` to the query OSC `n` (`idx` is the palette entry of OSC 4). None
/// if `c` is no colour.
fn input_osc_colour_format(n: u32, idx: i32, c: i32, end: input_end_type) -> Option<Vec<u8>> {
    let c = if c == -1 { c } else { colour_force_rgb(c) };
    if c == -1 {
        return None;
    }
    let (r, g, b) = colour_split_rgb(c);
    let end = _b(input_end_string(end));
    let entry = if n == 4 {
        format!("{idx};")
    } else {
        String::new()
    };

    let reply = format!("\x1b]{n};{entry}rgb:{r:02x}{r:02x}/{g:02x}{g:02x}/{b:02x}{b:02x}{end}");
    Some(reply.into_bytes())
}

/// The end of a reply to a query that ended with `end`.
fn input_end_string(end: input_end_type) -> &'static [u8] {
    if end == input_end_type::INPUT_END_BEL {
        b"\x07"
    } else {
        b"\x1b\\"
    }
}

/// Reply to a colour request.
fn input_osc_colour_reply(ictx: &mut input_ctx, n: u32, idx: i32, c: i32) {
    if let Some(reply) = input_osc_colour_format(n, idx, c, ictx.input_end) {
        input_queue_reply(ictx, reply);
    }
}

/// Handle the OSC 4 sequence for setting (multiple) palette entries.
fn input_osc_4(ictx: &mut input_ctx, sctx: &mut screen_write_ctx<'_>, p: &[u8]) {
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
            c = input_with_palette(ictx, |palette| {
                colour_palette_get(palette.as_deref(), idx as i32 | COLOUR_FLAG_256)
            });
            if c != -1 {
                input_osc_colour_reply(ictx, 4, idx as i32, c);
                continue;
            }
            input_add_request(ictx, input_request_type::INPUT_REQUEST_PALETTE, idx as i32);
            continue;
        }
        c = colour_parse_x11(token);
        if c == -1 {
            continue;
        }
        if input_with_palette(ictx, |palette| colour_palette_set(palette, idx as i32, c)) != 0 {
            redraw = true;
        }
    }
    if bad {
        log_debug!("bad OSC 4: {}", _b(p));
    }
    if redraw {
        sctx.fullredraw();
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
fn input_osc_8(ictx: &mut input_ctx, sctx: &screen_write_ctx<'_>, p: &[u8]) {
    let hl: Option<HyperlinksId> = sctx.screen().hyperlinks;
    let gc = &mut ictx.cell.cell;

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
            gc.link = 0;
            return;
        }
        gc.link = hl.map_or(0, |hl| hyperlinks_put(hl, uri, id));
        match id {
            None => log_debug!("hyperlink (anonymous) {} = {}", _b(uri), gc.link),
            Some(id) => log_debug!("hyperlink (id={}) {} = {}", _b(id), _b(uri), gc.link),
        }
        return;
    }
    // bad:
    log_debug!("bad OSC 8 {}", _b(p));
}

/// Set the progress bar of the screen and redraw the borders and the status line.
fn input_set_progress_bar(
    ictx: &input_ctx,
    sctx: &mut screen_write_ctx<'_>,
    state: progress_bar_state,
    p: i32,
) {
    screen_set_progress_bar(sctx.screen_mut(), state, p);
    if let Some(pane) = ictx.pane() {
        input_redraw_pane_window(pane);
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
fn input_osc_9(ictx: &input_ctx, sctx: &mut screen_write_ctx<'_>, arg: &[u8]) {
    if let Some(path) = arg.strip_prefix(b"9;") {
        input_osc_9_9(ictx, sctx, path);
        return;
    }
    match input_osc_9_parse(arg) {
        Some((state, progress)) => input_set_progress_bar(ictx, sctx, state, progress),
        None => log_debug!("bad OSC 9;4 {}", String::from_utf8_lossy(arg)),
    }
}

/// Handle the OSC 7 sequence for the working directory.
fn input_osc_7(ictx: &input_ctx, sctx: &mut screen_write_ctx<'_>, p: &[u8]) {
    if let Some(pane) = ictx.pane()
        && screen_set_path(sctx.screen_mut(), p, true)
    {
        input_redraw_pane_window(pane);
    }
}

/// Handle the OSC 9;9 sequence for the working directory. This is a path, which may be in double
/// quotes, so make it a file:// URI as from OSC 7.
fn input_osc_9_9(ictx: &input_ctx, sctx: &mut screen_write_ctx<'_>, p: &[u8]) {
    let Some(host) = crate::libc::host_name() else {
        return;
    };
    let p = p
        .strip_prefix(b"\"")
        .and_then(|p| p.strip_suffix(b"\""))
        .unwrap_or(p);
    if !p.starts_with(b"/") {
        return;
    }

    let mut uri = b"file://".to_vec();
    uri.extend_from_slice(&host);
    for &ch in p {
        if ch.is_ascii_alphanumeric() || b"-._~/".contains(&ch) {
            uri.push(ch);
        } else {
            uri.extend_from_slice(format!("%{ch:02X}").as_bytes());
        }
    }
    input_osc_7(ictx, sctx, &uri);
}

/// Handle the OSC 10 sequence for setting and querying foreground colour.
fn input_osc_10(ictx: &mut input_ctx, sctx: &mut screen_write_ctx<'_>, p: &[u8]) {
    let mut c;

    if p == b"?" {
        let Some(pane) = ictx.pane() else {
            return;
        };
        c = window_pane_get_fg_control_client_id(pane);
        if c == -1 {
            // A pane that is gone gives no colour, and the reply is not sent.
            let defaults = window_pane_default_colours_id(pane).map_or(-1, |gc| gc.fg);
            if COLOUR_DEFAULT(defaults) {
                c = window_pane_get_fg_id(pane);
            } else {
                c = defaults;
            }
        }
        input_osc_colour_reply(ictx, 10, 0, c);
        return;
    }

    c = colour_parse_x11(p);
    if c == -1 {
        log_debug!("bad OSC 10: {}", _b(p));
        return;
    }
    input_set_palette_colour(ictx, sctx, |palette| palette.fg = c, false);
}

/// Set a colour of the palette of the parser with `set`, if the parser has a palette. The pane
/// then has a new style (and a new theme if `theme` is true), and the screen is drawn again.
fn input_set_palette_colour(
    ictx: &mut input_ctx,
    sctx: &mut screen_write_ctx<'_>,
    set: impl FnOnce(&mut colour_palette),
    theme: bool,
) {
    if input_with_palette(ictx, |palette| palette.map(set)).is_none() {
        return;
    }
    if let Some(pane) = ictx.pane() {
        let mut flags = window_pane_flags::PANE_STYLECHANGED;
        if theme {
            flags |= window_pane_flags::PANE_THEMECHANGED;
        }
        window_pane_set_flags_id(pane, flags);
    }
    sctx.fullredraw();
}

/// Handle the OSC 110 sequence for resetting foreground colour.
fn input_osc_110(ictx: &mut input_ctx, sctx: &mut screen_write_ctx<'_>, p: &[u8]) {
    if !p.is_empty() {
        return;
    }

    input_set_palette_colour(ictx, sctx, |palette| palette.fg = 8, false);
}

/// Handle the OSC 11 sequence for setting and querying background colour.
fn input_osc_11(ictx: &mut input_ctx, sctx: &mut screen_write_ctx<'_>, p: &[u8]) {
    if p == b"?" {
        let Some(pane) = ictx.pane() else {
            return;
        };
        input_osc_colour_reply(ictx, 11, 0, window_pane_get_bg_id(pane));
        return;
    }

    let c = colour_parse_x11(p);
    if c == -1 {
        log_debug!("bad OSC 11: {}", _b(p));
        return;
    }
    input_set_palette_colour(ictx, sctx, |palette| palette.bg = c, true);
}

/// Handle the OSC 111 sequence for resetting background colour.
fn input_osc_111(ictx: &mut input_ctx, sctx: &mut screen_write_ctx<'_>, p: &[u8]) {
    if !p.is_empty() {
        return;
    }
    input_set_palette_colour(ictx, sctx, |palette| palette.bg = 8, true);
}

/// Handle the OSC 12 sequence for setting and querying cursor colour.
fn input_osc_12(ictx: &mut input_ctx, sctx: &mut screen_write_ctx<'_>, p: &[u8]) {
    let mut c;

    if p == b"?" {
        if ictx.pane().is_some() {
            c = sctx.screen().ccolour;
            if c == -1 {
                c = sctx.screen().default_ccolour;
            }
            input_osc_colour_reply(ictx, 12, 0, c);
        }
        return;
    }

    c = colour_parse_x11(p);
    if c == -1 {
        log_debug!("bad OSC 12: {}", _b(p));
        return;
    }
    screen_set_cursor_colour(sctx.screen_mut(), c);
}

/// Handle the OSC 112 sequence for resetting cursor colour.
fn input_osc_112(sctx: &mut screen_write_ctx<'_>, p: &[u8]) {
    if p.is_empty() {
        // no arguments allowed
        screen_set_cursor_colour(sctx.screen_mut(), -1);
    }
}

/// Fire an OSC 133 command event, with the status, the times and the duration of the command.
fn input_fire_command_event(pane: PaneId, name: &str) {
    let Some((line, tstart, tend, status, running)) = with_state(|st| {
        st.panes.with_any(pane, |wp| {
            (
                wp.cmd_line.clone(),
                wp.cmd_start_time,
                wp.cmd_end_time,
                wp.cmd_status,
                wp.flags.intersects(window_pane_flags::PANE_CMDRUNNING),
            )
        })
    }) else {
        return;
    };
    let mut ep = event_payload_create();
    let flags = cmd_find_flags::empty();
    let fs =
        cmd_find_state::from_pane(pane, flags).unwrap_or_else(|| cmd_find_state::cleared(flags));

    event_payload_set_target(&mut ep, &fs);
    // An object of the state that is not in its table is left out (as its pointer was null).
    let (s, wl) = with_state(|st| {
        (
            fs.s.filter(|&s| st.sessions.contains_any(s)),
            fs.wl.filter(|&wl| st.winlinks.contains(wl)),
        )
    });
    if let Some(s) = s {
        event_payload_set_session_id(&mut ep, "session", s);
    }
    if let Some(idx) = wl.and_then(winlink_idx) {
        event_payload_set_int(&mut ep, "window_index", idx);
    }
    events_set_window_of_pane(&mut ep, "window", pane);
    event_payload_set_pane_id(&mut ep, "pane", pane);

    if let Some(line) = line {
        event_payload_set_string(&mut ep, "command_line", line.as_bytes());
    }
    if status != -1 {
        event_payload_set_int(&mut ep, "command_status", status);
    }
    if tstart != 0 {
        event_payload_set_time(&mut ep, "command_start_time", tstart);
    }
    if tend != 0 {
        event_payload_set_time(&mut ep, "command_end_time", tend);
    }

    if tstart != 0 {
        let mut end = if running { input_time() } else { tend };
        if end < tstart {
            end = tstart;
        }
        // C converts the time_t to an unsigned int, which wraps.
        event_payload_set_uint(&mut ep, "command_duration", (end - tstart) as u32);
    }

    events_fire(name, ep);
}

/// The time in seconds since the epoch (the clock that `time` reads).
fn input_time() -> time_t {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() as time_t)
}

/// Parse the OSC 133 D exit status.
fn input_osc_133_exit_status(s: &[u8]) -> Option<u8> {
    if s.get(1) != Some(&b';') || s.len() < 3 {
        return None;
    }
    let arg = &s[2..];
    let arg = &arg[..arg.iter().position(|&b| b == b';').unwrap_or(arg.len())];
    if arg.is_empty() || arg.contains(&b'=') {
        return None;
    }
    match std::str::from_utf8(arg).map(|arg| crate::compat::strtonum_(arg, 0, 255)) {
        Ok(Ok(status)) => Some(status),
        _ => Some(255),
    }
}

/// The most bytes of a decoded OSC 133 command line.
const INPUT_COMMAND_LINE_MAX: usize = 16384;

/// The command line of OSC 133 C (`C;...;cmdline_url=...`), URL decoded and escaped as a name:
/// none if there is none, or if it is too long, has a bad escape, a NUL or bytes that a name
/// cannot have.
fn input_osc_133_command_line(p: &[u8]) -> Option<String> {
    let args = p.get(1..)?.strip_prefix(b";")?;
    let mut url = args
        .split(|&b| b == b';')
        .find_map(|arg| arg.strip_prefix(b"cmdline_url="))?;
    let mut line = Vec::new();
    while let Some((&ch, rest)) = url.split_first() {
        if line.len() == INPUT_COMMAND_LINE_MAX {
            return None;
        }
        url = rest;
        if ch != b'%' {
            line.push(ch);
            continue;
        }
        let (hex, rest) = url.split_first_chunk::<2>()?;
        let digit = |b: u8| char::from(b).to_digit(16);
        let ch = (digit(hex[0])? * 16 + digit(hex[1])?) as u8;
        if ch == 0 {
            return None;
        }
        line.push(ch);
        url = rest;
    }
    crate::tmux::clean_name_reversible(&line)
}

/// Record the first primary or secondary (`k=s`, `k=c`) prompt marker on a line.
fn input_osc_133_mark_prompt(gl: &mut grid_line, col: u16, p: &[u8]) {
    if gl
        .flags
        .intersects(grid_line_flag::START_PROMPT | grid_line_flag::SECOND_PROMPT)
    {
        return;
    }
    let second = p.windows(3).enumerate().any(|(i, w)| {
        w == b";k="
            && matches!(p.get(i + 3), Some(b's' | b'c'))
            && matches!(p.get(i + 4), None | Some(b';'))
    });
    gl.flags |= if second {
        grid_line_flag::SECOND_PROMPT
    } else {
        grid_line_flag::START_PROMPT
    };
    gl.osc133_data.prompt_col = col;
}

/// Handle the OSC 133 sequence.
fn input_osc_133(ictx: &input_ctx, sctx: &mut screen_write_ctx<'_>, p: &[u8]) {
    let pane = ictx.pane();
    // The line of the cursor (none if the cursor is below the grid), with the column of the cursor.
    // The reference lasts for `f` only: the pane events run after it, and the line is taken
    // again when it is needed after one.
    let on_line = |sctx: &mut screen_write_ctx<'_>, f: &mut dyn FnMut(&mut grid_line, u16)| {
        let s = sctx.screen_mut();
        let cx = s.cx as u16;
        let line = s.cy + s.grid().hsize;
        let gd = s.grid_mut();
        if line < gd.hsize + gd.sy {
            f(grid_get_line(gd, line), cx);
        }
    };

    match p.first().copied().unwrap_or(0) {
        b'A' | b'N' => {
            on_line(sctx, &mut |gl, cx| input_osc_133_mark_prompt(gl, cx, p));
            if let Some(pane) = pane {
                if p[0] == b'A' && window_pane_clear_program_status(pane, false) {
                    input_redraw_pane_window(pane);
                }
                let now = input_time();
                with_state(|st| st.panes.with_mut_any(pane, |wp| wp.last_prompt_time = now));
                events_fire_pane("pane-shell-prompt", pane);
            }
        }
        b'P' => on_line(sctx, &mut |gl, cx| input_osc_133_mark_prompt(gl, cx, p)),
        // The first marker of a line stays.
        b'B' | b'I' => on_line(sctx, &mut |gl, cx| {
            if !gl.flags.intersects(grid_line_flag::START_COMMAND) {
                gl.flags |= grid_line_flag::START_COMMAND;
                gl.osc133_data.cmd_col = cx;
            }
        }),
        b'C' => {
            on_line(sctx, &mut |gl, cx| {
                if !gl.flags.intersects(grid_line_flag::START_OUTPUT) {
                    gl.flags |= grid_line_flag::START_OUTPUT;
                    gl.osc133_data.out_start_col = cx;
                }
            });
            if let Some(pane) = pane {
                let now = input_time();
                let line = input_osc_133_command_line(p);
                with_state(|st| {
                    st.panes.with_mut_any(pane, |wp| {
                        wp.cmd_line = line;
                        wp.cmd_start_time = now;
                        wp.cmd_end_time = 0;
                        wp.flags |= window_pane_flags::PANE_CMDRUNNING;
                        wp.cmd_status = -1;
                    })
                });
                input_fire_command_event(pane, "pane-command-started");
            }
        }
        b'D' => {
            let status = input_osc_133_exit_status(p);
            if let Some(pane) = pane {
                let now = input_time();
                with_state(|st| {
                    st.panes.with_mut_any(pane, |wp| {
                        wp.cmd_end_time = now;
                        wp.flags &= !window_pane_flags::PANE_CMDRUNNING;
                        wp.cmd_status = status.map_or(0, i32::from);
                    })
                });
                input_fire_command_event(pane, "pane-command-finished");
            }
            on_line(sctx, &mut |gl, cx| {
                gl.flags |= grid_line_flag::END_OUTPUT;
                gl.flags
                    .set(grid_line_flag::END_OUTPUT_STATUS, status.is_some());
                gl.osc133_data.out_end_col = cx;
                gl.osc133_data.exit_status = status.unwrap_or(0);
            });
        }
        _ => (),
    }
}

/// Handle the OSC 7501 sequence (Program Status, retmux only): "?" asks if the terminal knows the
/// protocol, and the reply is the same query with the terminator of the query (all five states
/// and all three kinds). Else the program reports its state to the agents of the pane.
fn input_osc_7501(ictx: &mut input_ctx, payload: &[u8]) {
    if payload == b"?" {
        input_reply!(ictx, "\x1b]7501;?{}", _b(input_end_string(ictx.input_end)));
    } else if let Some(pane) = ictx.pane() {
        agents_program_status(pane, payload);
        input_program_status(pane, payload);
    }
}

/// The message of a program status: base64 of at most 2048 bytes without a NUL, cleaned as a name.
fn input_program_message(value: &[u8]) -> Option<String> {
    if value.len() > 2732 {
        return None;
    }
    let mut encoded = value.to_vec();
    if !value.contains(&b'=') {
        encoded.resize(value.len().next_multiple_of(4), b'=');
    }
    let decoded = b64_pton(&encoded)?;
    if decoded.len() > 2048 || decoded.contains(&0) {
        return None;
    }
    clean_name_reversible(&decoded)
}

/// The status of a report `key=value:...`. `Err` is a report that changes nothing, `Ok(None)` is
/// `state=clear`.
fn input_program_status_parse(payload: &[u8]) -> Result<Option<program_status>, ()> {
    let (mut state, mut kind, mut name, mut message) = (None, None, None, None);
    for pair in payload.split(|&b| b == b':') {
        let mut pair = pair.splitn(2, |&b| b == b'=');
        let key = pair.next().unwrap_or_default().trim_ascii();
        if key == b"id" {
            return Err(());
        }
        let Some(value) = pair.next() else {
            continue;
        };
        let value = value.trim_ascii();
        match key {
            b"state" => state = Some(value),
            b"kind" => {
                kind = if value.is_empty() || value.len() > 32 {
                    None
                } else {
                    clean_name_reversible(value)
                };
            }
            b"app" => {
                if value.len() > 32 {
                    return Err(());
                }
                name = clean_name_reversible(value);
            }
            b"msg" => message = Some(input_program_message(value).ok_or(())?),
            _ => (),
        }
    }
    let state = match state.ok_or(())? {
        b"idle" => "idle",
        b"working" => "working",
        b"done" => "done",
        b"blocked" => "blocked",
        b"error" => "error",
        b"clear" => return Ok(None),
        _ => return Err(()),
    };
    if state != "blocked" {
        kind = None;
    }
    Ok(Some(program_status {
        state,
        kind,
        name,
        message,
    }))
}

/// Keep the program status of a pane (OSC 7501), for the formats and the terminal of a client.
fn input_program_status(pane: PaneId, payload: &[u8]) {
    let Ok(status) = input_program_status_parse(payload) else {
        return;
    };
    let same = with_state(|st| {
        st.panes
            .with_any(pane, |p| p.program.as_deref() == status.as_ref())
    });
    if same == Some(false) {
        window_pane_set_program_status(pane, status);
        input_redraw_pane_window(pane);
    }
}

/// Handle OSC 52 reply.
fn input_osc_52_reply(ictx: &mut input_ctx, clip: u8) {
    let state = options_global_number("get-clipboard");
    if state == 0 {
        return;
    }
    if state == 1 {
        let Some(buf) = paste_top_data() else {
            return;
        };
        if let Some(reply) = input_clipboard_format(&buf, ictx.input_end, clip) {
            input_queue_reply(ictx, reply);
        }
        return;
    }
    input_add_request(ictx, input_request_type::INPUT_REQUEST_CLIPBOARD, 0);
}

/// Handle the OSC 52 sequence for setting or querying the clipboard.
fn input_osc_52(ictx: &mut input_ctx, p: &[u8]) {
    let Some(pane) = ictx.pane() else {
        return;
    };
    if options_global_number("set-clipboard") != 2 {
        return;
    }

    // The clipboards are before the first semicolon, and the data is after it.
    let Some(semi) = p.iter().position(|&b| b == b';') else {
        return;
    };
    let data = &p[semi + 1..];
    if data.is_empty() {
        return;
    }
    log_debug!("input_osc_52: {}", _b(data));

    let mut clip: [u8; 13] = [0; 13];
    let mut n = 0;
    for &b in &p[..semi] {
        if b"cpqs01234567".contains(&b) && !clip[..n].contains(&b) {
            clip[n] = b;
            n += 1;
        }
    }

    if data == b"?" {
        input_osc_52_reply(ictx, clip[0]);
    } else if let Some(out) = b64_pton(data) {
        screen_write_pane_setselection_clip(pane, &clip, &out);
        events_fire_pane("pane-set-clipboard", pane);
        paste_add_bytes(b"buffer", &out);
    }
}

/// Handle the OSC 104 sequence for unsetting (multiple) palette entries.
fn input_osc_104(ictx: &mut input_ctx, sctx: &mut screen_write_ctx<'_>, p: &[u8]) {
    let mut bad = false;
    let mut redraw = false;

    if p.is_empty() {
        input_with_palette(ictx, colour_palette_clear);
        sctx.fullredraw();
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
        if input_with_palette(ictx, |palette| colour_palette_set(palette, idx as i32, -1)) != 0 {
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
        sctx.fullredraw();
    }
}

/// The reply to a clipboard query: the clipboard `buf` as OSC 52 data, with the end that the query
/// had. None if `buf` is too large.
fn input_clipboard_format(buf: &[u8], end: input_end_type, clip: u8) -> Option<Vec<u8>> {
    let mut reply = b"\x1b]52;".to_vec();

    let mut encoded = Vec::new();
    if !buf.is_empty() {
        if buf.len() > (i32::MAX as usize / 4 - 4) * 3 {
            return None;
        }
        encoded = b64_ntop(buf);
    }

    if clip != 0 {
        reply.push(clip);
    }
    reply.push(b';');
    reply.extend_from_slice(&encoded);
    reply.extend_from_slice(input_end_string(end));
    Some(reply)
}

/// Write a reply to what the owner of the parser reads from: the pty of a pane. A view mode has no program to write to, and an owner that is gone gets nothing.
fn input_write(owner: InputOwner, reply: &[u8]) {
    match owner {
        InputOwner::Pane(id) => window_pane_write_id(id, reply),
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
extern "C-unwind" fn input_request_timer_pane(_fd: c_int, _events: c_short, arg: *mut c_void) {
    input_with_owner(
        InputOwner::Pane(id_from_bits(arg)),
        input_request_timer_callback,
    );
}

/// Request timer. Remove any requests that are too old, and send the replies that waited for them.
fn input_request_timer_callback(ictx: &mut input_ctx) {
    let t = monotonic_ms();

    // The oldest request is the first one, so the first that still waits ends the walk.
    let done =
        |ir: &input_request| ir.data.is_some() || t.saturating_sub(ir.t) >= INPUT_REQUEST_TIMEOUT;
    while let Some(ir) = input_take_first_request(ictx, done) {
        if let Some(data) = ir.data {
            input_send_reply(ictx, &data);
        }
    }
    if !ictx.requests.is_empty() {
        input_start_request_timer(ictx);
    }
}

/// The input requests of all the parsers, with an index of those that wait for a client. A
/// request comes and goes in a time that does not grow with the number of requests: a pane can
/// make thousands of them at once.
pub struct RequestStore {
    requests: BTreeMap<RequestId, input_request>,
    /// The requests that ask a client, by client and type. The IDs only grow, so those of one
    /// client and type are in the order in which they were made.
    clients: BTreeSet<(ClientId, input_request_type, RequestId)>,
}

impl RequestStore {
    pub const fn new() -> Self {
        Self {
            requests: BTreeMap::new(),
            clients: BTreeSet::new(),
        }
    }

    fn insert(&mut self, id: RequestId, ir: input_request) {
        if let Some(c) = ir.c {
            self.clients.insert((c, ir.type_, id));
        }
        self.requests.insert(id, ir);
    }

    fn remove(&mut self, id: RequestId) -> Option<input_request> {
        let ir = self.requests.remove(&id)?;
        if let Some(c) = ir.c {
            self.clients.remove(&(c, ir.type_, id));
        }
        Some(ir)
    }

    /// A request has its reply: no client is asked any more, and the reply waits for its turn.
    fn answer(&mut self, id: RequestId, data: Vec<u8>) {
        if let Some(ir) = self.requests.get_mut(&id) {
            if let Some(c) = ir.c.take() {
                self.clients.remove(&(c, ir.type_, id));
            }
            ir.data = Some(data);
        }
    }

    /// The oldest request of the type that waits for a reply of a client.
    fn first_of_client(
        &self,
        c: ClientId,
        type_: input_request_type,
    ) -> Option<(RequestId, &input_request)> {
        let first = (c, type_, RequestId(0));
        let &(owner, found, id) = self.clients.range(first..).next()?;
        (owner == c && found == type_).then_some(())?;
        Some((id, self.requests.get(&id)?))
    }

    /// A request that waits for a reply of a client, of any type.
    fn any_of_client(&self, c: ClientId) -> Option<RequestId> {
        let first = (c, input_request_type::INPUT_REQUEST_PALETTE, RequestId(0));
        let &(owner, _, id) = self.clients.range(first..).next()?;
        (owner == c).then_some(id)
    }
}

/// Take the oldest request of a parser out of the parser and the store, if `test` is true for it.
fn input_take_first_request(
    ictx: &mut input_ctx,
    test: impl FnOnce(&input_request) -> bool,
) -> Option<input_request> {
    let id = *ictx.requests.first()?;
    let ir = with_requests_mut(|store| {
        let take = store.requests.get(&id).is_some_and(test);
        take.then(|| store.remove(id)).flatten()
    })?;
    ictx.requests.remove(&id);
    if ictx.requests.is_empty() {
        ictx.request_timer.del();
    }
    Some(ir)
}

/// Start the request timer.
fn input_start_request_timer(ictx: &input_ctx) {
    let tv = timeval {
        tv_sec: 0,
        tv_usec: 100000,
    };

    if !ictx.request_timer.pending() {
        ictx.request_timer.add(Some(&tv));
    }
}

/// Create a request to the client `c`, or a reply (`data`) that waits for the requests before it.
fn input_make_request(
    ictx: &mut input_ctx,
    type_: input_request_type,
    c: Option<ClientId>,
    idx: i32,
    data: Option<Vec<u8>>,
) {
    // A queued reply does not time out: it waits for the requests before it.
    let waits = type_ != input_request_type::INPUT_REQUEST_QUEUE;
    let id = take_next_request_id();
    let ir = input_request {
        c,
        owner: ictx.owner,
        type_,
        idx,
        t: if waits { monotonic_ms() } else { 0 },
        end: ictx.input_end,
        data,
    };
    with_requests_mut(|store| store.insert(id, ir));

    ictx.requests.insert(id);
    if waits {
        input_start_request_timer(ictx);
    }
}

/// True if a request waits for a reply of the client.
pub fn input_client_has_requests(cid: ClientId) -> bool {
    with_requests(|store| store.any_of_client(cid).is_some())
}

/// Free a request and send the replies that waited for it. The caller has no reference to the
/// parser.
fn input_free_request(id: RequestId) {
    if let Some(ir) = with_requests_mut(|store| store.remove(id)) {
        input_with_owner(ir.owner, |ictx| {
            ictx.requests.remove(&id);
            if ictx.requests.is_empty() {
                ictx.request_timer.del();
            }
            input_flush_queue(ictx);
        });
    }
}

/// The client that a request of a pane in the window `w` goes to: of the clients that are attached,
/// show the window and have a started terminal, the one with the latest activity (the first of
/// equals).
fn input_request_client(w: Option<WindowId>) -> Option<ClientId> {
    let mut best: Option<(ClientId, (::libc::time_t, ::libc::suseconds_t))> = None;
    for cid in all_client_ids() {
        let Some((session, started, activity)) = with_client(cid, |c| {
            (
                (!c.flags.intersects(CLIENT_UNATTACHEDFLAGS))
                    .then(|| client_session_id(c))
                    .flatten(),
                c.tty.flags.intersects(tty_flags::TTY_STARTED),
                (c.activity_time.tv_sec, c.activity_time.tv_usec),
            )
        }) else {
            continue;
        };
        let Some(session) = session else {
            continue;
        };
        if !w.is_some_and(|w| session_has_window(session, w)) || !started {
            continue;
        }
        if best.is_none_or(|(_, best_activity)| activity > best_activity) {
            best = Some((cid, activity));
        }
    }
    best.map(|(cid, _)| cid)
}

/// Add a request.
fn input_add_request(ictx: &mut input_ctx, type_: input_request_type, idx: i32) -> i32 {
    let Some(pane) = ictx.pane() else {
        return -1;
    };
    let Some(client_id) = input_request_client(pane_window_id(pane)) else {
        return -1;
    };

    input_make_request(ictx, type_, Some(client_id), idx, None);

    with_client_tty(client_id, |tty| match type_ {
        input_request_type::INPUT_REQUEST_PALETTE => {
            let s = format!("\x1b]4;{idx};?\x1b\\");
            tty_puts_(tty, s.as_bytes());
        }
        input_request_type::INPUT_REQUEST_CLIPBOARD => {
            tty_putcode_ss(tty, tty_code_code::TTYC_MS, b"", b"?");
        }
        input_request_type::INPUT_REQUEST_QUEUE => (),
    });

    0
}

/// The reply for the pane to a clipboard reply of a client, none if the option stops it.
fn input_request_clipboard_reply(end: input_end_type, buf: &[u8], clip: u8) -> Option<Vec<u8>> {
    let state = options_global_number("get-clipboard");
    if state == 0 || state == 1 {
        return None;
    }
    if state == 3 {
        paste_add_bytes(b"buffer", buf);
    }

    input_clipboard_format(buf, end, clip)
}

/// The reply of a client to a request that a pane made.
pub enum InputReply<'a> {
    /// The colour `c` of the palette entry `idx`.
    Palette { idx: i32, c: i32 },
    /// The clipboard `buf`, for the clipboard letter `clip`.
    Clipboard { buf: &'a [u8], clip: u8 },
}

/// Handle a reply to a request.
pub fn input_request_reply(c: ClientId, reply: InputReply<'_>) {
    let type_ = match reply {
        InputReply::Palette { .. } => input_request_type::INPUT_REQUEST_PALETTE,
        InputReply::Clipboard { .. } => input_request_type::INPUT_REQUEST_CLIPBOARD,
    };

    // Requests of the same type before the one that is answered are dropped. Those of the other
    // type stay: the replies can come in either order.
    let (id, owner, end) = loop {
        let Some((id, owner, end, answered)) = with_requests(|store| {
            let (id, ir) = store.first_of_client(c, type_)?;
            let answered = match reply {
                InputReply::Palette { idx, .. } => idx == ir.idx,
                InputReply::Clipboard { .. } => true,
            };
            Some((id, ir.owner, ir.end, answered))
        }) else {
            return;
        };
        if answered {
            break (id, owner, end);
        }
        input_free_request(id);
    };
    let data = match reply {
        InputReply::Palette { idx, c } => input_osc_colour_format(4, idx, c, end),
        InputReply::Clipboard { buf, clip } => input_request_clipboard_reply(end, buf, clip),
    };
    let Some(data) = data else {
        input_free_request(id);
        return;
    };
    // The reply waits for the requests before it. The parser that holds a request is alive: it
    // frees its requests when it goes.
    with_requests_mut(|store| store.answer(id, data));
    input_with_owner(owner, input_flush_queue);
}

/// Send the replies at the head of the queue of a parser: up to the first request that still
/// waits for a client.
fn input_flush_queue(ictx: &mut input_ctx) {
    while let Some(ir) = input_take_first_request(ictx, |ir| ir.data.is_some()) {
        if let Some(data) = ir.data {
            input_send_reply(ictx, &data);
        }
    }
}

/// Cancel pending requests for client.
pub fn input_cancel_requests(c: ClientId) {
    while let Some(id) = with_requests(|store| store.any_of_client(c)) {
        input_free_request(id);
    }
}

/// Reply to CSI ? 996 n with the current theme of the pane, if there is one.
fn input_report_current_theme(ictx: &mut input_ctx) {
    let Some(pane) = ictx.pane() else {
        return;
    };
    match input_update_last_theme(pane) {
        client_theme::THEME_DARK => {
            log_debug!("input_report_current_theme: %{} dark theme", pane.0);
            input_reply!(ictx, "\x1b[?997;1n");
        }
        client_theme::THEME_LIGHT => {
            log_debug!("input_report_current_theme: %{} light theme", pane.0);
            input_reply!(ictx, "\x1b[?997;2n");
        }
        client_theme::THEME_UNKNOWN => {
            log_debug!("input_report_current_theme: %{} unknown theme", pane.0);
        }
    }
}

/// Set the last theme of a pane to its current theme, and clear the flag of a change of theme.
/// Gives the theme.
fn input_update_last_theme(pane: PaneId) -> client_theme {
    let theme = window_pane_get_theme_id(pane);
    with_state(|st| {
        st.panes.with_mut_any(pane, |wp| {
            wp.last_theme = theme;
            wp.flags &= !window_pane_flags::PANE_THEMECHANGED;
        })
    });
    theme
}

#[cfg(test)]
mod tests {
    use progress_bar_state::*;

    use super::*;

    /// Parse the chunks into a new screen of 20 by 4 cells. Gives the screen and the cursor.
    fn parse_chunks(chunks: &[&[u8]]) -> (screen, u32, u32) {
        // Not `screen_new`: it reads global options.
        let mut s = screen {
            grid: Some(grid_create(20, 4, 0)),
            rlower: 3,
            mode: mode_flag::MODE_CURSOR | mode_flag::MODE_WRAP,
            ..Default::default()
        };
        screen_reset_tabs(&mut s);
        let mut ictx = input_new(InputOwner::Pane(PaneId(u32::MAX - 1)));
        let mut sctx = screen_write_start_screen(&mut s, WriteTarget::None);
        for chunk in chunks {
            input_parse(&mut ictx, &mut sctx, chunk);
        }
        sctx.stop();
        let (cx, cy) = (s.cx, s.cy);
        (s, cx, cy)
    }

    /// A control sequence that is all in the buffer does the same as one that the state machine
    /// reads byte by byte, at the limits of both.
    #[test]
    fn a_control_sequence_parsed_at_once_does_what_the_state_machine_does() {
        let params = |n: usize| format!("ab\x1b[{}31mX\x1b[2CY", "0;".repeat(n - 1));
        let long = |digits: usize| format!("ab\x1b[{}3CY", "0".repeat(digits));
        let mut cases: Vec<Vec<u8>> = [
            "ab\x1b[3CY",
            "ab\x1b[mX\x1b[;mY\x1b[1;31;mZ",
            "\x1b[2;3Hk\x1b[;HJ\x1b[3;;Hq",
            "a\x1b[214748364CY",
            "a\x1b[214748365CY",
            "a\x1b[2147483647bY",
            "a\x1b[3:1CY\x1b[38:5:2mZ",
            "a\x1b[?3CY\x1b[ 3CZ\x1b[3 CW",
            "a\x1b[3\nCY\x1b[3\x18CZ\x1b[3\x1aCW\x1b[3\x1b[2CV",
            "a\x1b[3\x7fCY\x1b[\u{e9}Z\x1b[",
        ]
        .iter()
        .map(|s| s.as_bytes().to_vec())
        .collect();
        // The most parameters and the longest parameter text, and one more of each.
        cases.extend(
            [params(23), params(24), params(25), long(62), long(63)].map(String::into_bytes),
        );

        for case in &cases {
            let bytes: Vec<&[u8]> = case.chunks(1).collect();
            let (want, wx, wy) = parse_chunks(&bytes);
            for at in 0..=case.len() {
                let (got, x, y) = parse_chunks(&[&case[..at], &case[at..]]);
                assert!(
                    grid_compare(want.grid(), got.grid()) && (x, y) == (wx, wy),
                    "{case:?} cut at {at}: ({x}, {y}), want ({wx}, {wy})"
                );
            }
        }
    }

    #[test]
    fn osc_133_command_line_has_a_length_limit() {
        let seq = |n| [b"C;cmdline_url=".to_vec(), vec![b'a'; n]].concat();
        let line = |n| input_osc_133_command_line(&seq(n)).map(|line| line.len());
        assert_eq!(line(INPUT_COMMAND_LINE_MAX), Some(INPUT_COMMAND_LINE_MAX));
        assert_eq!(line(INPUT_COMMAND_LINE_MAX + 1), None);
    }

    #[test]
    fn osc_133_exit_status() {
        for (seq, want) in [
            (&b"D"[..], None),
            (b"D;", None),
            (b"D;0", Some(0)),
            (b"D;7", Some(7)),
            (b"D;255", Some(255)),
            (b"D;7;aid=1", Some(7)),
            (b"D;;x", None),
            (b"D;=1", None),
            (b"D;7=1", None),
            (b"D;aid=1", None),
            (b"D;256", Some(255)),
            (b"D;-1", Some(255)),
            (b"D;x", Some(255)),
            (b"D;\xff", Some(255)),
            (b"Dx7", None),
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
    fn parser() -> Box<input_ctx> {
        input_new(InputOwner::Copy(ModeId(0)))
    }

    #[test]
    fn the_palette_of_a_parser_is_its_own_or_none() {
        let get = |ictx: &mut input_ctx| {
            input_with_palette(ictx, |palette| {
                colour_palette_get(palette.as_deref(), 5 | COLOUR_FLAG_256)
            })
        };
        // The parser of a view mode has no palette: no colour is set, and none is read.
        let mut ictx = parser();
        assert!(input_with_palette(&mut ictx, |p| p.is_none()));
        assert_eq!(
            input_with_palette(&mut ictx, |p| colour_palette_set(p, 5, 7)),
            0
        );
        assert_eq!(get(&mut ictx), -1);
        // A parser with a palette of its own sets and reads it.
        ictx.own_palette = Some(colour_palette_init());
        assert_eq!(
            input_with_palette(&mut ictx, |p| colour_palette_set(p, 5, 7)),
            1
        );
        assert_eq!(get(&mut ictx), 7);
        assert_eq!(input_with_palette(&mut ictx, |p| p.map(|p| p.fg)), Some(8));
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
        // The largest number that is taken: the next digit would need `INT_MAX / 10` or more.
        assert_eq!(
            split(&mut ictx, b"2147483639"),
            (0, vec![Number(2_147_483_639)])
        );
        assert_eq!(
            split(&mut ictx, b"214748365"),
            (0, vec![Number(214_748_365)])
        );
        assert_eq!(split(&mut ictx, b"2147483640"), (-1, vec![]));
        assert_eq!(split(&mut ictx, b"2147483647"), (-1, vec![]));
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
    fn sgr(text: &[u8]) -> (u16, i32, i32, i32) {
        let mut parsed = parser();
        assert_eq!(split(&mut parsed, text).0, 0);
        let ictx: &mut input_ctx = &mut parsed;
        input_csi_dispatch_sgr(ictx);
        let gc = &ictx.cell.cell;
        (gc.attr.bits(), gc.fg, gc.bg, gc.us)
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
    use crate::options_::options_make_global_defaults;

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
    fn parse_streams(streams: usize) {
        // This is the child process: nothing else sets the globals or uses libevent.
        let _base = EventBase::new().expect("event base");
        options_make_global_defaults();

        let mut rng = Rng(0x2545_f491_4f6c_dd1d);
        for _ in 0..streams {
            let len = 1 + rng.below(600);
            let data = stream(&mut rng, len);
            let (sx, sy, limit) = (
                1 + rng.below(30) as u32,
                1 + rng.below(10) as u32,
                rng.below(50) as u32,
            );
            let with_palette = rng.below(2) == 0;
            // The parser has no pane and no client, so the parse reads only its screen, its
            // palette (which it holds) and the globals above. Each piece of bytes is a started and
            // stopped screen write.
            let mut s = screen_new(sx, sy, limit);
            let mut ictx = input_new(InputOwner::Copy(ModeId(0)));
            if with_palette {
                ictx.own_palette = Some(colour_palette_init());
            }
            let mut rest = &data[..];
            while !rest.is_empty() {
                let (piece, after) = rest.split_at((1 + rng.below(64)).min(rest.len()));
                let mut sctx = screen_write_start_screen(&mut s, WriteTarget::None);
                input_parse(&mut ictx, &mut sctx, piece);
                sctx.stop();
                rest = after;
            }
            drop(ictx);
            screen_free(&mut s);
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
