// Copyright (c) 2008 Nicholas Marriott <niu8ail.com>
//
// Permission to use, copy, modify, and distriu8his software for any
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
#![forbid(unsafe_code)]

use terminfo_lean::expand::Parameter;
use terminfo_lean::locate::{locate, search_directories};
use terminfo_lean::parse::parse;

use crate::compat::strnvis;
use crate::libc::fnmatch_bytes;
use crate::*;

#[repr(i32)]
#[derive(Copy, Clone, Eq, PartialEq)]
pub enum tty_code_type {
    None = 0,
    String,
    Number,
    Flag,
}

/// The value of one capability of a terminal. A string has no NUL byte (C reads it as a C string).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum TtyCode {
    #[default]
    None,
    String(Vec<u8>),
    Number(i32),
    Flag(bool),
}

impl tty_term {
    /// A terminal that has no capability.
    pub fn blank() -> Self {
        Self {
            seq: 0,
            name: Vec::new(),
            applied_features: 0,
            italics: tty_code_code::TTYC_SMSO,
            separate_reset: grid_attr::empty(),
            acs: [[0; 2]; c_uchar::MAX as usize + 1],
            codes: vec![TtyCode::None; TTY_TERM_CODES.len()],
            setaf: Vec::new(),
            setab: Vec::new(),
            expand_context: std::cell::RefCell::new(ExpandContext::new()),
            flags: term_flags::empty(),
        }
    }
}

#[repr(C)]
pub struct tty_term_code_entry {
    pub type_: tty_code_type,
    pub name: &'static CStr,
}

impl tty_term_code_entry {
    const fn new(type_: tty_code_type, name: &'static CStr) -> Self {
        Self { type_, name }
    }
}

#[rustfmt::skip]
static TTY_TERM_CODES: [tty_term_code_entry; 240] = const {
    let mut tmp: [tty_term_code_entry; 240] = [const {
        tty_term_code_entry {
            type_: tty_code_type::None,
            name: c"",
        }
    }; 240];

    tmp[tty_code_code::TTYC_ACSC as usize] = tty_term_code_entry::new(tty_code_type::String, c"acsc");
    tmp[tty_code_code::TTYC_AM as usize] = tty_term_code_entry::new(tty_code_type::Flag, c"am");
    tmp[tty_code_code::TTYC_AX as usize] = tty_term_code_entry::new(tty_code_type::Flag, c"AX");
    tmp[tty_code_code::TTYC_BCE as usize] = tty_term_code_entry::new(tty_code_type::Flag, c"bce");
    tmp[tty_code_code::TTYC_BEL as usize] = tty_term_code_entry::new(tty_code_type::String, c"bel");
    tmp[tty_code_code::TTYC_BIDI as usize] = tty_term_code_entry::new(tty_code_type::String, c"Bidi");
    tmp[tty_code_code::TTYC_BLINK as usize] = tty_term_code_entry::new(tty_code_type::String, c"blink");
    tmp[tty_code_code::TTYC_BOLD as usize] = tty_term_code_entry::new(tty_code_type::String, c"bold");
    tmp[tty_code_code::TTYC_CIVIS as usize] = tty_term_code_entry::new(tty_code_type::String, c"civis");
    tmp[tty_code_code::TTYC_CLEAR as usize] = tty_term_code_entry::new(tty_code_type::String, c"clear");
    tmp[tty_code_code::TTYC_CLMG as usize] = tty_term_code_entry::new(tty_code_type::String, c"Clmg");
    tmp[tty_code_code::TTYC_CMG as usize] = tty_term_code_entry::new(tty_code_type::String, c"Cmg");
    tmp[tty_code_code::TTYC_CNORM as usize] = tty_term_code_entry::new(tty_code_type::String, c"cnorm");
    tmp[tty_code_code::TTYC_COLORS as usize] = tty_term_code_entry::new(tty_code_type::Number, c"colors");
    tmp[tty_code_code::TTYC_CR as usize] = tty_term_code_entry::new(tty_code_type::String, c"Cr");
    tmp[tty_code_code::TTYC_CSR as usize] = tty_term_code_entry::new(tty_code_type::String, c"csr");
    tmp[tty_code_code::TTYC_CS as usize] = tty_term_code_entry::new(tty_code_type::String, c"Cs");
    tmp[tty_code_code::TTYC_CUB1 as usize] = tty_term_code_entry::new(tty_code_type::String, c"cub1");
    tmp[tty_code_code::TTYC_CUB as usize] = tty_term_code_entry::new(tty_code_type::String, c"cub");
    tmp[tty_code_code::TTYC_CUD1 as usize] = tty_term_code_entry::new(tty_code_type::String, c"cud1");
    tmp[tty_code_code::TTYC_CUD as usize] = tty_term_code_entry::new(tty_code_type::String, c"cud");
    tmp[tty_code_code::TTYC_CUF1 as usize] = tty_term_code_entry::new(tty_code_type::String, c"cuf1");
    tmp[tty_code_code::TTYC_CUF as usize] = tty_term_code_entry::new(tty_code_type::String, c"cuf");
    tmp[tty_code_code::TTYC_CUP as usize] = tty_term_code_entry::new(tty_code_type::String, c"cup");
    tmp[tty_code_code::TTYC_CUU1 as usize] = tty_term_code_entry::new(tty_code_type::String, c"cuu1");
    tmp[tty_code_code::TTYC_CUU as usize] = tty_term_code_entry::new(tty_code_type::String, c"cuu");
    tmp[tty_code_code::TTYC_CVVIS as usize] = tty_term_code_entry::new(tty_code_type::String, c"cvvis");
    tmp[tty_code_code::TTYC_DCH1 as usize] = tty_term_code_entry::new(tty_code_type::String, c"dch1");
    tmp[tty_code_code::TTYC_DCH as usize] = tty_term_code_entry::new(tty_code_type::String, c"dch");
    tmp[tty_code_code::TTYC_DIM as usize] = tty_term_code_entry::new(tty_code_type::String, c"dim");
    tmp[tty_code_code::TTYC_DL1 as usize] = tty_term_code_entry::new(tty_code_type::String, c"dl1");
    tmp[tty_code_code::TTYC_DL as usize] = tty_term_code_entry::new(tty_code_type::String, c"dl");
    tmp[tty_code_code::TTYC_DSEKS as usize] = tty_term_code_entry::new(tty_code_type::String, c"Dseks");
    tmp[tty_code_code::TTYC_DSESC as usize] = tty_term_code_entry::new(tty_code_type::String, c"Dsesc");
    tmp[tty_code_code::TTYC_DSFCS as usize] =tty_term_code_entry::new(tty_code_type::String, c"Dsfcs");
    tmp[tty_code_code::TTYC_DSBP as usize] = tty_term_code_entry::new(tty_code_type::String, c"Dsbp");
    tmp[tty_code_code::TTYC_DSMG as usize] = tty_term_code_entry::new(tty_code_type::String, c"Dsmg");
    tmp[tty_code_code::TTYC_E3 as usize] = tty_term_code_entry::new(tty_code_type::String, c"E3");
    tmp[tty_code_code::TTYC_ECH as usize] = tty_term_code_entry::new(tty_code_type::String, c"ech");
    tmp[tty_code_code::TTYC_ED as usize] = tty_term_code_entry::new(tty_code_type::String, c"ed");
    tmp[tty_code_code::TTYC_EL1 as usize] = tty_term_code_entry::new(tty_code_type::String, c"el1");
    tmp[tty_code_code::TTYC_EL as usize] = tty_term_code_entry::new(tty_code_type::String, c"el");
    tmp[tty_code_code::TTYC_ENACS as usize] = tty_term_code_entry::new(tty_code_type::String, c"enacs");
    tmp[tty_code_code::TTYC_ENBP as usize] = tty_term_code_entry::new(tty_code_type::String, c"Enbp");
    tmp[tty_code_code::TTYC_ENEKS as usize] = tty_term_code_entry::new(tty_code_type::String, c"Eneks");
    tmp[tty_code_code::TTYC_ENESC as usize] = tty_term_code_entry::new(tty_code_type::String, c"Enesc");
    tmp[tty_code_code::TTYC_ENFCS as usize] =tty_term_code_entry::new(tty_code_type::String, c"Enfcs");
    tmp[tty_code_code::TTYC_ENMG as usize] = tty_term_code_entry::new(tty_code_type::String, c"Enmg");
    tmp[tty_code_code::TTYC_ESGR as usize] = tty_term_code_entry::new(tty_code_type::Flag, c"Esgr");
    tmp[tty_code_code::TTYC_FSL as usize] = tty_term_code_entry::new(tty_code_type::String, c"fsl");
    tmp[tty_code_code::TTYC_HLS as usize] = tty_term_code_entry::new(tty_code_type::String, c"Hls");
    tmp[tty_code_code::TTYC_HOME as usize] = tty_term_code_entry::new(tty_code_type::String, c"home");
    tmp[tty_code_code::TTYC_HPA as usize] = tty_term_code_entry::new(tty_code_type::String, c"hpa");
    tmp[tty_code_code::TTYC_ICH1 as usize] = tty_term_code_entry::new(tty_code_type::String, c"ich1");
    tmp[tty_code_code::TTYC_ICH as usize] = tty_term_code_entry::new(tty_code_type::String, c"ich");
    tmp[tty_code_code::TTYC_IL1 as usize] = tty_term_code_entry::new(tty_code_type::String, c"il1");
    tmp[tty_code_code::TTYC_IL as usize] = tty_term_code_entry::new(tty_code_type::String, c"il");
    tmp[tty_code_code::TTYC_IND as usize] = tty_term_code_entry::new(tty_code_type::String, c"ind");
    tmp[tty_code_code::TTYC_INDN as usize] = tty_term_code_entry::new(tty_code_type::String, c"indn");
    tmp[tty_code_code::TTYC_INVIS as usize] = tty_term_code_entry::new(tty_code_type::String, c"invis");
    tmp[tty_code_code::TTYC_ISCRL as usize] = tty_term_code_entry::new(tty_code_type::Flag, c"Iscrl");
    tmp[tty_code_code::TTYC_KCBT as usize] = tty_term_code_entry::new(tty_code_type::String, c"kcbt");
    tmp[tty_code_code::TTYC_KCUB1 as usize] = tty_term_code_entry::new(tty_code_type::String, c"kcub1");
    tmp[tty_code_code::TTYC_KCUD1 as usize] = tty_term_code_entry::new(tty_code_type::String, c"kcud1");
    tmp[tty_code_code::TTYC_KCUF1 as usize] = tty_term_code_entry::new(tty_code_type::String, c"kcuf1");
    tmp[tty_code_code::TTYC_KCUU1 as usize] = tty_term_code_entry::new(tty_code_type::String, c"kcuu1");
    tmp[tty_code_code::TTYC_KDC2 as usize] = tty_term_code_entry::new(tty_code_type::String, c"kDC");
    tmp[tty_code_code::TTYC_KDC3 as usize] = tty_term_code_entry::new(tty_code_type::String, c"kDC3");
    tmp[tty_code_code::TTYC_KDC4 as usize] = tty_term_code_entry::new(tty_code_type::String, c"kDC4");
    tmp[tty_code_code::TTYC_KDC5 as usize] = tty_term_code_entry::new(tty_code_type::String, c"kDC5");
    tmp[tty_code_code::TTYC_KDC6 as usize] = tty_term_code_entry::new(tty_code_type::String, c"kDC6");
    tmp[tty_code_code::TTYC_KDC7 as usize] = tty_term_code_entry::new(tty_code_type::String, c"kDC7");
    tmp[tty_code_code::TTYC_KDCH1 as usize] = tty_term_code_entry::new(tty_code_type::String, c"kdch1");
    tmp[tty_code_code::TTYC_KDN2 as usize] = tty_term_code_entry::new(tty_code_type::String, c"kDN"); // not kDN2
    tmp[tty_code_code::TTYC_KDN3 as usize] = tty_term_code_entry::new(tty_code_type::String, c"kDN3");
    tmp[tty_code_code::TTYC_KDN4 as usize] = tty_term_code_entry::new(tty_code_type::String, c"kDN4");
    tmp[tty_code_code::TTYC_KDN5 as usize] = tty_term_code_entry::new(tty_code_type::String, c"kDN5");
    tmp[tty_code_code::TTYC_KDN6 as usize] = tty_term_code_entry::new(tty_code_type::String, c"kDN6");
    tmp[tty_code_code::TTYC_KDN7 as usize] = tty_term_code_entry::new(tty_code_type::String, c"kDN7");
    tmp[tty_code_code::TTYC_KEND2 as usize] = tty_term_code_entry::new(tty_code_type::String, c"kEND");
    tmp[tty_code_code::TTYC_KEND3 as usize] = tty_term_code_entry::new(tty_code_type::String, c"kEND3");
    tmp[tty_code_code::TTYC_KEND4 as usize] = tty_term_code_entry::new(tty_code_type::String, c"kEND4");
    tmp[tty_code_code::TTYC_KEND5 as usize] = tty_term_code_entry::new(tty_code_type::String, c"kEND5");
    tmp[tty_code_code::TTYC_KEND6 as usize] = tty_term_code_entry::new(tty_code_type::String, c"kEND6");
    tmp[tty_code_code::TTYC_KEND7 as usize] = tty_term_code_entry::new(tty_code_type::String, c"kEND7");
    tmp[tty_code_code::TTYC_KEND as usize] = tty_term_code_entry::new(tty_code_type::String, c"kend");
    tmp[tty_code_code::TTYC_KF10 as usize] = tty_term_code_entry::new(tty_code_type::String, c"kf10");
    tmp[tty_code_code::TTYC_KF11 as usize] = tty_term_code_entry::new(tty_code_type::String, c"kf11");
    tmp[tty_code_code::TTYC_KF12 as usize] = tty_term_code_entry::new(tty_code_type::String, c"kf12");
    tmp[tty_code_code::TTYC_KF13 as usize] = tty_term_code_entry::new(tty_code_type::String, c"kf13");
    tmp[tty_code_code::TTYC_KF14 as usize] = tty_term_code_entry::new(tty_code_type::String, c"kf14");
    tmp[tty_code_code::TTYC_KF15 as usize] = tty_term_code_entry::new(tty_code_type::String, c"kf15");
    tmp[tty_code_code::TTYC_KF16 as usize] = tty_term_code_entry::new(tty_code_type::String, c"kf16");
    tmp[tty_code_code::TTYC_KF17 as usize] = tty_term_code_entry::new(tty_code_type::String, c"kf17");
    tmp[tty_code_code::TTYC_KF18 as usize] = tty_term_code_entry::new(tty_code_type::String, c"kf18");
    tmp[tty_code_code::TTYC_KF19 as usize] = tty_term_code_entry::new(tty_code_type::String, c"kf19");
    tmp[tty_code_code::TTYC_KF1 as usize] = tty_term_code_entry::new(tty_code_type::String, c"kf1");
    tmp[tty_code_code::TTYC_KF20 as usize] = tty_term_code_entry::new(tty_code_type::String, c"kf20");
    tmp[tty_code_code::TTYC_KF21 as usize] = tty_term_code_entry::new(tty_code_type::String, c"kf21");
    tmp[tty_code_code::TTYC_KF22 as usize] = tty_term_code_entry::new(tty_code_type::String, c"kf22");
    tmp[tty_code_code::TTYC_KF23 as usize] = tty_term_code_entry::new(tty_code_type::String, c"kf23");
    tmp[tty_code_code::TTYC_KF24 as usize] = tty_term_code_entry::new(tty_code_type::String, c"kf24");
    tmp[tty_code_code::TTYC_KF25 as usize] = tty_term_code_entry::new(tty_code_type::String, c"kf25");
    tmp[tty_code_code::TTYC_KF26 as usize] = tty_term_code_entry::new(tty_code_type::String, c"kf26");
    tmp[tty_code_code::TTYC_KF27 as usize] = tty_term_code_entry::new(tty_code_type::String, c"kf27");
    tmp[tty_code_code::TTYC_KF28 as usize] = tty_term_code_entry::new(tty_code_type::String, c"kf28");
    tmp[tty_code_code::TTYC_KF29 as usize] = tty_term_code_entry::new(tty_code_type::String, c"kf29");
    tmp[tty_code_code::TTYC_KF2 as usize] = tty_term_code_entry::new(tty_code_type::String, c"kf2");
    tmp[tty_code_code::TTYC_KF30 as usize] = tty_term_code_entry::new(tty_code_type::String, c"kf30");
    tmp[tty_code_code::TTYC_KF31 as usize] = tty_term_code_entry::new(tty_code_type::String, c"kf31");
    tmp[tty_code_code::TTYC_KF32 as usize] = tty_term_code_entry::new(tty_code_type::String, c"kf32");
    tmp[tty_code_code::TTYC_KF33 as usize] = tty_term_code_entry::new(tty_code_type::String, c"kf33");
    tmp[tty_code_code::TTYC_KF34 as usize] = tty_term_code_entry::new(tty_code_type::String, c"kf34");
    tmp[tty_code_code::TTYC_KF35 as usize] = tty_term_code_entry::new(tty_code_type::String, c"kf35");
    tmp[tty_code_code::TTYC_KF36 as usize] = tty_term_code_entry::new(tty_code_type::String, c"kf36");
    tmp[tty_code_code::TTYC_KF37 as usize] = tty_term_code_entry::new(tty_code_type::String, c"kf37");
    tmp[tty_code_code::TTYC_KF38 as usize] = tty_term_code_entry::new(tty_code_type::String, c"kf38");
    tmp[tty_code_code::TTYC_KF39 as usize] = tty_term_code_entry::new(tty_code_type::String, c"kf39");
    tmp[tty_code_code::TTYC_KF3 as usize] = tty_term_code_entry::new(tty_code_type::String, c"kf3");
    tmp[tty_code_code::TTYC_KF40 as usize] = tty_term_code_entry::new(tty_code_type::String, c"kf40");
    tmp[tty_code_code::TTYC_KF41 as usize] = tty_term_code_entry::new(tty_code_type::String, c"kf41");
    tmp[tty_code_code::TTYC_KF42 as usize] = tty_term_code_entry::new(tty_code_type::String, c"kf42");
    tmp[tty_code_code::TTYC_KF43 as usize] = tty_term_code_entry::new(tty_code_type::String, c"kf43");
    tmp[tty_code_code::TTYC_KF44 as usize] = tty_term_code_entry::new(tty_code_type::String, c"kf44");
    tmp[tty_code_code::TTYC_KF45 as usize] = tty_term_code_entry::new(tty_code_type::String, c"kf45");
    tmp[tty_code_code::TTYC_KF46 as usize] = tty_term_code_entry::new(tty_code_type::String, c"kf46");
    tmp[tty_code_code::TTYC_KF47 as usize] = tty_term_code_entry::new(tty_code_type::String, c"kf47");
    tmp[tty_code_code::TTYC_KF48 as usize] = tty_term_code_entry::new(tty_code_type::String, c"kf48");
    tmp[tty_code_code::TTYC_KF49 as usize] = tty_term_code_entry::new(tty_code_type::String, c"kf49");
    tmp[tty_code_code::TTYC_KF4 as usize] = tty_term_code_entry::new(tty_code_type::String, c"kf4");
    tmp[tty_code_code::TTYC_KF50 as usize] = tty_term_code_entry::new(tty_code_type::String, c"kf50");
    tmp[tty_code_code::TTYC_KF51 as usize] = tty_term_code_entry::new(tty_code_type::String, c"kf51");
    tmp[tty_code_code::TTYC_KF52 as usize] = tty_term_code_entry::new(tty_code_type::String, c"kf52");
    tmp[tty_code_code::TTYC_KF53 as usize] = tty_term_code_entry::new(tty_code_type::String, c"kf53");
    tmp[tty_code_code::TTYC_KF54 as usize] = tty_term_code_entry::new(tty_code_type::String, c"kf54");
    tmp[tty_code_code::TTYC_KF55 as usize] = tty_term_code_entry::new(tty_code_type::String, c"kf55");
    tmp[tty_code_code::TTYC_KF56 as usize] = tty_term_code_entry::new(tty_code_type::String, c"kf56");
    tmp[tty_code_code::TTYC_KF57 as usize] = tty_term_code_entry::new(tty_code_type::String, c"kf57");
    tmp[tty_code_code::TTYC_KF58 as usize] = tty_term_code_entry::new(tty_code_type::String, c"kf58");
    tmp[tty_code_code::TTYC_KF59 as usize] = tty_term_code_entry::new(tty_code_type::String, c"kf59");
    tmp[tty_code_code::TTYC_KF5 as usize] = tty_term_code_entry::new(tty_code_type::String, c"kf5");
    tmp[tty_code_code::TTYC_KF60 as usize] = tty_term_code_entry::new(tty_code_type::String, c"kf60");
    tmp[tty_code_code::TTYC_KF61 as usize] = tty_term_code_entry::new(tty_code_type::String, c"kf61");
    tmp[tty_code_code::TTYC_KF62 as usize] = tty_term_code_entry::new(tty_code_type::String, c"kf62");
    tmp[tty_code_code::TTYC_KF63 as usize] = tty_term_code_entry::new(tty_code_type::String, c"kf63");
    tmp[tty_code_code::TTYC_KF6 as usize] = tty_term_code_entry::new(tty_code_type::String, c"kf6");
    tmp[tty_code_code::TTYC_KF7 as usize] = tty_term_code_entry::new(tty_code_type::String, c"kf7");
    tmp[tty_code_code::TTYC_KF8 as usize] = tty_term_code_entry::new(tty_code_type::String, c"kf8");
    tmp[tty_code_code::TTYC_KF9 as usize] = tty_term_code_entry::new(tty_code_type::String, c"kf9");
    tmp[tty_code_code::TTYC_KHOM2 as usize] = tty_term_code_entry::new(tty_code_type::String, c"kHOM");
    tmp[tty_code_code::TTYC_KHOM3 as usize] = tty_term_code_entry::new(tty_code_type::String, c"kHOM3");
    tmp[tty_code_code::TTYC_KHOM4 as usize] = tty_term_code_entry::new(tty_code_type::String, c"kHOM4");
    tmp[tty_code_code::TTYC_KHOM5 as usize] = tty_term_code_entry::new(tty_code_type::String, c"kHOM5");
    tmp[tty_code_code::TTYC_KHOM6 as usize] = tty_term_code_entry::new(tty_code_type::String, c"kHOM6");
    tmp[tty_code_code::TTYC_KHOM7 as usize] = tty_term_code_entry::new(tty_code_type::String, c"kHOM7");
    tmp[tty_code_code::TTYC_KHOME as usize] = tty_term_code_entry::new(tty_code_type::String, c"khome");
    tmp[tty_code_code::TTYC_KIC2 as usize] = tty_term_code_entry::new(tty_code_type::String, c"kIC");
    tmp[tty_code_code::TTYC_KIC3 as usize] = tty_term_code_entry::new(tty_code_type::String, c"kIC3");
    tmp[tty_code_code::TTYC_KIC4 as usize] = tty_term_code_entry::new(tty_code_type::String, c"kIC4");
    tmp[tty_code_code::TTYC_KIC5 as usize] = tty_term_code_entry::new(tty_code_type::String, c"kIC5");
    tmp[tty_code_code::TTYC_KIC6 as usize] = tty_term_code_entry::new(tty_code_type::String, c"kIC6");
    tmp[tty_code_code::TTYC_KIC7 as usize] = tty_term_code_entry::new(tty_code_type::String, c"kIC7");
    tmp[tty_code_code::TTYC_KICH1 as usize] = tty_term_code_entry::new(tty_code_type::String, c"kich1");
    tmp[tty_code_code::TTYC_KIND as usize] = tty_term_code_entry::new(tty_code_type::String, c"kind");
    tmp[tty_code_code::TTYC_KLFT2 as usize] = tty_term_code_entry::new(tty_code_type::String, c"kLFT");
    tmp[tty_code_code::TTYC_KLFT3 as usize] = tty_term_code_entry::new(tty_code_type::String, c"kLFT3");
    tmp[tty_code_code::TTYC_KLFT4 as usize] = tty_term_code_entry::new(tty_code_type::String, c"kLFT4");
    tmp[tty_code_code::TTYC_KLFT5 as usize] = tty_term_code_entry::new(tty_code_type::String, c"kLFT5");
    tmp[tty_code_code::TTYC_KLFT6 as usize] = tty_term_code_entry::new(tty_code_type::String, c"kLFT6");
    tmp[tty_code_code::TTYC_KLFT7 as usize] = tty_term_code_entry::new(tty_code_type::String, c"kLFT7");
    tmp[tty_code_code::TTYC_KMOUS as usize] = tty_term_code_entry::new(tty_code_type::String, c"kmous");
    tmp[tty_code_code::TTYC_KNP as usize] = tty_term_code_entry::new(tty_code_type::String, c"knp");
    tmp[tty_code_code::TTYC_KNXT2 as usize] = tty_term_code_entry::new(tty_code_type::String, c"kNXT");
    tmp[tty_code_code::TTYC_KNXT3 as usize] = tty_term_code_entry::new(tty_code_type::String, c"kNXT3");
    tmp[tty_code_code::TTYC_KNXT4 as usize] = tty_term_code_entry::new(tty_code_type::String, c"kNXT4");
    tmp[tty_code_code::TTYC_KNXT5 as usize] = tty_term_code_entry::new(tty_code_type::String, c"kNXT5");
    tmp[tty_code_code::TTYC_KNXT6 as usize] = tty_term_code_entry::new(tty_code_type::String, c"kNXT6");
    tmp[tty_code_code::TTYC_KNXT7 as usize] = tty_term_code_entry::new(tty_code_type::String, c"kNXT7");
    tmp[tty_code_code::TTYC_KPP as usize] = tty_term_code_entry::new(tty_code_type::String, c"kpp");
    tmp[tty_code_code::TTYC_KPRV2 as usize] = tty_term_code_entry::new(tty_code_type::String, c"kPRV");
    tmp[tty_code_code::TTYC_KPRV3 as usize] = tty_term_code_entry::new(tty_code_type::String, c"kPRV3");
    tmp[tty_code_code::TTYC_KPRV4 as usize] = tty_term_code_entry::new(tty_code_type::String, c"kPRV4");
    tmp[tty_code_code::TTYC_KPRV5 as usize] = tty_term_code_entry::new(tty_code_type::String, c"kPRV5");
    tmp[tty_code_code::TTYC_KPRV6 as usize] = tty_term_code_entry::new(tty_code_type::String, c"kPRV6");
    tmp[tty_code_code::TTYC_KPRV7 as usize] = tty_term_code_entry::new(tty_code_type::String, c"kPRV7");
    tmp[tty_code_code::TTYC_KRIT2 as usize] = tty_term_code_entry::new(tty_code_type::String, c"kRIT");
    tmp[tty_code_code::TTYC_KRIT3 as usize] = tty_term_code_entry::new(tty_code_type::String, c"kRIT3");
    tmp[tty_code_code::TTYC_KRIT4 as usize] = tty_term_code_entry::new(tty_code_type::String, c"kRIT4");
    tmp[tty_code_code::TTYC_KRIT5 as usize] = tty_term_code_entry::new(tty_code_type::String, c"kRIT5");
    tmp[tty_code_code::TTYC_KRIT6 as usize] = tty_term_code_entry::new(tty_code_type::String, c"kRIT6");
    tmp[tty_code_code::TTYC_KRIT7 as usize] = tty_term_code_entry::new(tty_code_type::String, c"kRIT7");
    tmp[tty_code_code::TTYC_KRI as usize] = tty_term_code_entry::new(tty_code_type::String, c"kri");
    tmp[tty_code_code::TTYC_KUP2 as usize] = tty_term_code_entry::new(tty_code_type::String, c"kUP"); // not kUP2
    tmp[tty_code_code::TTYC_KUP3 as usize] = tty_term_code_entry::new(tty_code_type::String, c"kUP3");
    tmp[tty_code_code::TTYC_KUP4 as usize] = tty_term_code_entry::new(tty_code_type::String, c"kUP4");
    tmp[tty_code_code::TTYC_KUP5 as usize] = tty_term_code_entry::new(tty_code_type::String, c"kUP5");
    tmp[tty_code_code::TTYC_KUP6 as usize] = tty_term_code_entry::new(tty_code_type::String, c"kUP6");
    tmp[tty_code_code::TTYC_KUP7 as usize] = tty_term_code_entry::new(tty_code_type::String, c"kUP7");
    tmp[tty_code_code::TTYC_MS as usize] = tty_term_code_entry::new(tty_code_type::String, c"Ms");
    tmp[tty_code_code::TTYC_NCV as usize] = tty_term_code_entry::new(tty_code_type::Number, c"ncv");
    tmp[tty_code_code::TTYC_NOBR as usize] = tty_term_code_entry::new(tty_code_type::String, c"Nobr");
    tmp[tty_code_code::TTYC_OL as usize] = tty_term_code_entry::new(tty_code_type::String, c"ol");
    tmp[tty_code_code::TTYC_OP as usize] = tty_term_code_entry::new(tty_code_type::String, c"op");
    tmp[tty_code_code::TTYC_RECT as usize] = tty_term_code_entry::new(tty_code_type::String, c"Rect");
    tmp[tty_code_code::TTYC_REV as usize] = tty_term_code_entry::new(tty_code_type::String, c"rev");
    tmp[tty_code_code::TTYC_RGB as usize] = tty_term_code_entry::new(tty_code_type::Flag, c"RGB");
    tmp[tty_code_code::TTYC_RIN as usize] = tty_term_code_entry::new(tty_code_type::String, c"rin");
    tmp[tty_code_code::TTYC_RI as usize] = tty_term_code_entry::new(tty_code_type::String, c"ri");
    tmp[tty_code_code::TTYC_RMACS as usize] = tty_term_code_entry::new(tty_code_type::String, c"rmacs");
    tmp[tty_code_code::TTYC_RMCUP as usize] = tty_term_code_entry::new(tty_code_type::String, c"rmcup");
    tmp[tty_code_code::TTYC_RMKX as usize] = tty_term_code_entry::new(tty_code_type::String, c"rmkx");
    tmp[tty_code_code::TTYC_SETAB as usize] = tty_term_code_entry::new(tty_code_type::String, c"setab");
    tmp[tty_code_code::TTYC_SETAF as usize] = tty_term_code_entry::new(tty_code_type::String, c"setaf");
    tmp[tty_code_code::TTYC_SETAL as usize] = tty_term_code_entry::new(tty_code_type::String, c"setal");
    tmp[tty_code_code::TTYC_SETRGBB as usize] = tty_term_code_entry::new(tty_code_type::String, c"setrgbb");
    tmp[tty_code_code::TTYC_SETRGBF as usize] = tty_term_code_entry::new(tty_code_type::String, c"setrgbf");
    tmp[tty_code_code::TTYC_SETULC as usize] = tty_term_code_entry::new(tty_code_type::String, c"Setulc");
    tmp[tty_code_code::TTYC_SETULC1 as usize] = tty_term_code_entry::new(tty_code_type::String, c"Setulc1");
    tmp[tty_code_code::TTYC_SE as usize] = tty_term_code_entry::new(tty_code_type::String, c"Se");
    tmp[tty_code_code::TTYC_SXL as usize] = tty_term_code_entry::new(tty_code_type::Flag, c"Sxl");
    tmp[tty_code_code::TTYC_SGR0 as usize] = tty_term_code_entry::new(tty_code_type::String, c"sgr0");
    tmp[tty_code_code::TTYC_SITM as usize] = tty_term_code_entry::new(tty_code_type::String, c"sitm");
    tmp[tty_code_code::TTYC_SMACS as usize] = tty_term_code_entry::new(tty_code_type::String, c"smacs");
    tmp[tty_code_code::TTYC_SMCUP as usize] = tty_term_code_entry::new(tty_code_type::String, c"smcup");
    tmp[tty_code_code::TTYC_SMKX as usize] = tty_term_code_entry::new(tty_code_type::String, c"smkx");
    tmp[tty_code_code::TTYC_SMOL as usize] = tty_term_code_entry::new(tty_code_type::String, c"Smol");
    tmp[tty_code_code::TTYC_SMSO as usize] = tty_term_code_entry::new(tty_code_type::String, c"smso");
    tmp[tty_code_code::TTYC_SMULX as usize] = tty_term_code_entry::new(tty_code_type::String, c"Smulx");
    tmp[tty_code_code::TTYC_SMUL as usize] = tty_term_code_entry::new(tty_code_type::String, c"smul");
    tmp[tty_code_code::TTYC_SMXX as usize] = tty_term_code_entry::new(tty_code_type::String, c"smxx");
    tmp[tty_code_code::TTYC_SPB as usize] = tty_term_code_entry::new(tty_code_type::String, c"Spb");
    tmp[tty_code_code::TTYC_SPT as usize] = tty_term_code_entry::new(tty_code_type::String, c"Spt");
    tmp[tty_code_code::TTYC_SS as usize] = tty_term_code_entry::new(tty_code_type::String, c"Ss");
    tmp[tty_code_code::TTYC_SWD as usize] = tty_term_code_entry::new(tty_code_type::String, c"Swd");
    tmp[tty_code_code::TTYC_SYNC as usize] = tty_term_code_entry::new(tty_code_type::String, c"Sync");
    tmp[tty_code_code::TTYC_TC as usize] = tty_term_code_entry::new(tty_code_type::Flag, c"Tc");
    tmp[tty_code_code::TTYC_TSL as usize] = tty_term_code_entry::new(tty_code_type::String, c"tsl");
    tmp[tty_code_code::TTYC_U8 as usize] = tty_term_code_entry::new(tty_code_type::Number, c"U8");
    tmp[tty_code_code::TTYC_VPA as usize] = tty_term_code_entry::new(tty_code_type::String, c"vpa");
    tmp[tty_code_code::TTYC_XT as usize] = tty_term_code_entry::new(tty_code_type::Flag, c"XT");

    tmp
};

pub const fn tty_term_ncodes() -> u32 {
    TTY_TERM_CODES.len() as u32
}

/// The name of a capability (kmous, Ms).
fn code_name(code: tty_code_code) -> &'static [u8] {
    TTY_TERM_CODES[code as usize].name.to_bytes()
}

/// The string without its padding (`$<5>`). The string ends at its first NUL byte, and a string
/// with padding is cut at 8191 bytes, as C does with its buffer.
pub fn tty_term_strip(s: &[u8]) -> Vec<u8> {
    const LIMIT: usize = 8192 - 1;

    let s = until_nul(s);
    // Ignore strings with no padding.
    if !s.contains(&b'$') {
        return s.to_vec();
    }

    let mut out = Vec::new();
    let mut i = 0;
    while i < s.len() {
        if s[i] == b'$' && s.get(i + 1) == Some(&b'<') {
            while i < s.len() && s[i] != b'>' {
                i += 1;
            }
            if i < s.len() {
                i += 1;
            }
            if i >= s.len() {
                break;
            }
        }

        out.push(s[i]);
        if out.len() == LIMIT {
            break;
        }
        i += 1;
    }
    out
}

/// The next item of a list of overrides (items end at a ':', and "::" is a ':' in an item), and
/// `offset` moves past it. None at the end of the list, and for an item of 8191 bytes or more
/// (C stops there with its buffer).
pub fn tty_term_override_next(s: &[u8], offset: &mut usize) -> Option<Vec<u8>> {
    const LIMIT: usize = 8192 - 1;

    let remaining = s.get(*offset..).unwrap_or(&[]);
    if remaining.is_empty() {
        return None;
    }

    let mut value = Vec::new();
    let mut i = 0;
    while i < remaining.len() && value.len() < LIMIT {
        if remaining[i] == b':' && remaining.get(i + 1) == Some(&b':') {
            value.push(b':');
            i += 2;
        } else if remaining[i] == b':' {
            break;
        } else {
            value.push(remaining[i]);
            i += 1;
        }
    }
    if value.len() >= LIMIT {
        return None;
    }

    *offset += if i < remaining.len() { i + 1 } else { i };
    Some(value)
}

/// Apply a list of overrides ("name=value", "name@" to remove, "name" for a flag, separated by
/// ':') to the terminal. A value has its vis(3) escapes decoded (as written, if it does not
/// decode). With `TERM_NOREPLACE` a capability that the terminal has is not replaced.
pub fn tty_term_apply(term: &mut tty_term, capabilities: &[u8], quiet: bool, flags: term_flags) {
    let mut offset = 0usize;

    while let Some(item) = tty_term_override_next(capabilities, &mut offset) {
        // C reads the item as a C string.
        let item = until_nul(&item);
        if item.is_empty() {
            continue;
        }

        let (name, value, remove) = if let Some(eq) = item.iter().position(|&b| b == b'=') {
            let raw = &item[eq + 1..];
            let value = tty_term_unvis(raw).unwrap_or_else(|| raw.to_vec());
            (&item[..eq], value, false)
        } else if let Some(name) = item.strip_suffix(b"@") {
            (name, Vec::new(), true)
        } else {
            (item, Vec::new(), false)
        };
        let value = until_nul(&value);

        if !quiet {
            if remove {
                log_debug!("{} override: {}@", _b(&term.name), _b(name));
            } else if value.is_empty() {
                log_debug!("{} override: {}", _b(&term.name), _b(name));
            } else {
                log_debug!("{} override: {}={}", _b(&term.name), _b(name), _b(value));
            }
        }

        for (ent, code) in TTY_TERM_CODES.iter().zip(term.codes.iter_mut()) {
            if name != ent.name.to_bytes() {
                continue;
            }
            if flags.intersects(term_flags::TERM_NOREPLACE) && *code != TtyCode::None {
                continue;
            }
            match ent.name.to_bytes() {
                b"cup" => term.flags &= !term_flags::TERM_DIRECTCUP,
                b"setrgbf" | b"setrgbb" => term.flags &= !term_flags::TERM_DIRECTRGB,
                _ => (),
            }

            if remove {
                *code = TtyCode::None;
                continue;
            }
            match ent.type_ {
                tty_code_type::None => (),
                tty_code_type::String => *code = TtyCode::String(value.to_vec()),
                tty_code_type::Number => {
                    let number = std::str::from_utf8(value)
                        .ok()
                        .and_then(|text| strtonum_(text, 0, i32::MAX).ok());
                    let Some(n) = number else {
                        break;
                    };
                    *code = TtyCode::Number(n);
                }
                tty_code_type::Flag => *code = TtyCode::Flag(true),
            }
        }
    }
}

/// The first item of a list of overrides is a pattern for the name of a terminal, and the others
/// are the capabilities for the terminals that match it. Give the capabilities of the list, if
/// the name matches.
fn tty_term_override_for<'a>(list: &'a [u8], name: &[u8]) -> Option<&'a [u8]> {
    let mut offset = 0;
    let first = tty_term_override_next(list, &mut offset)?;
    fnmatch_bytes(&first, name, 0).then(|| list.get(offset..).unwrap_or_default())
}

/// Update the capabilities of the terminal from the values of the option terminal-overrides (the
/// strings of its array), then set the flags and tables that depend on them and on the option
/// default-terminal.
pub fn tty_term_apply_overrides(
    term: &mut tty_term,
    overrides: &[Vec<u8>],
    default_terminal: &[u8],
) {
    for list in overrides {
        // C reads each string as a C string.
        if let Some(capabilities) = tty_term_override_for(until_nul(list), &term.name) {
            tty_term_apply(term, capabilities, false, term_flags::empty());
        }
    }

    // Emulate the italics of screen if default-terminal is screen.
    let screen = default_terminal == b"screen" || default_terminal.starts_with(b"screen-");
    term.italics = if term.has(tty_code_code::TTYC_SITM) && !screen {
        tty_code_code::TTYC_SITM
    } else {
        tty_code_code::TTYC_SMSO
    };
    term.separate_reset = if matches!(term.italics, tty_code_code::TTYC_SITM)
        && term.flag(tty_code_code::TTYC_ESGR) != 0
    {
        GRID_ATTR_SEPARATE_RESET
    } else {
        grid_attr::empty()
    };

    tty_term_update(term);
}

/// Set the flags that depend on the capabilities, make the ACS table and check the capability Ms.
fn tty_term_update(term: &mut tty_term) {
    // If TERM has XT or clear starts with CSI then it is safe to assume the terminal is derived
    // from the VT100. This controls whether device attributes requests are sent to get more
    // information. This is a bit of a hack but there aren't that many alternatives. Worst case
    // tmux will just fall back to using whatever terminfo(5) says without trying to correct
    // anything that is missing.
    if term.flag(tty_code_code::TTYC_XT) != 0
        || term.string(tty_code_code::TTYC_CLEAR).starts_with(b"\x1b[")
    {
        term.flags |= term_flags::TERM_VT100LIKE;
    } else {
        term.flags &= !(term_flags::TERM_VT100LIKE | term_flags::TERM_DIRECTCUP);
    }

    // Log the SIXEL flag.
    log_debug!(
        "SIXEL flag is {}",
        (term.flags & term_flags::TERM_SIXEL).bits()
    );

    // Update the RGB flag if the terminal has RGB colours.
    if term.has(tty_code_code::TTYC_SETRGBF) && term.has(tty_code_code::TTYC_SETRGBB) {
        term.flags |= term_flags::TERM_RGBCOLOURS;
    } else {
        term.flags &= !(term_flags::TERM_RGBCOLOURS | term_flags::TERM_DIRECTRGB);
    }
    log_debug!(
        "RGBCOLOURS flag is {}",
        (term.flags & term_flags::TERM_RGBCOLOURS).bits()
    );

    // Set or clear the DECSLRM flag if the terminal has the margin
    // capabilities.
    if term.has(tty_code_code::TTYC_CMG) && term.has(tty_code_code::TTYC_CLMG) {
        term.flags |= term_flags::TERM_DECSLRM;
    } else {
        term.flags &= !term_flags::TERM_DECSLRM;
    }
    log_debug!(
        "DECSLRM flag is {}",
        (term.flags & term_flags::TERM_DECSLRM).bits()
    );

    // Set or clear the DECFRA flag if the terminal has the rectangle
    // capability.
    if term.has(tty_code_code::TTYC_RECT) {
        term.flags |= term_flags::TERM_DECFRA;
    } else {
        term.flags &= !term_flags::TERM_DECFRA;
    }
    log_debug!(
        "DECFRA flag is {}",
        (term.flags & term_flags::TERM_DECFRA).bits()
    );

    // Terminals without am (auto right margin) wrap at at $COLUMNS - 1
    // rather than $COLUMNS (the cursor can never be beyond $COLUMNS - 1).
    //
    // Terminals without xenl (eat newline glitch) ignore a newline beyond
    // the right edge of the terminal, but tmux doesn't care about this -
    // it always uses absolute only moves the cursor with a newline when
    // also sending a linefeed.
    //
    // This is irritating, most notably because it is painful to write to
    // the very bottom-right of the screen without scrolling.
    //
    // Flag the terminal here and apply some workarounds in other places to
    // do the best possible.
    if term.flag(tty_code_code::TTYC_AM) == 0 {
        term.flags |= term_flags::TERM_NOAM;
    } else {
        term.flags &= !term_flags::TERM_NOAM;
    }
    log_debug!(
        "NOAM flag is {}",
        (term.flags & term_flags::TERM_NOAM).bits()
    );

    // Generate ACS table. If none is present, use nearest ASCII.
    term.acs = [[0; 2]; c_uchar::MAX as usize + 1];
    let acs = if term.has(tty_code_code::TTYC_ACSC) {
        term.string(tty_code_code::TTYC_ACSC).to_vec()
    } else {
        b"a#j+k+l+m+n+o-p-q-r-s-t+u+v+w+x|y<z>~.".to_vec()
    };
    for &[from, to] in acs.as_chunks::<2>().0 {
        term.acs[from as usize][0] = to;
    }

    term.setaf = tty_term_colours(term, tty_code_code::TTYC_SETAF);
    term.setab = tty_term_colours(term, tty_code_code::TTYC_SETAB);
    tty_term_validate(term);
}

/// Expand a colour capability for every colour of the palette, so that drawing does not.
fn tty_term_colours(term: &tty_term, code: tty_code_code) -> Vec<Vec<u8>> {
    if !term.has(code) {
        return Vec::new();
    }
    (0..256)
        .map(|a| term.expand(code, &[Parameter::from(a)]))
        .collect()
}

/// Remove the Ms capability if it does not expand to a string (for example it has no %p1) and
/// remember that in the flags.
fn tty_term_validate(term: &mut tty_term) {
    if !matches!(
        term.codes[tty_code_code::TTYC_MS as usize],
        TtyCode::String(_)
    ) {
        return;
    }
    if !term
        .string_ss(tty_code_code::TTYC_MS, b"c", b"?")
        .is_empty()
    {
        term.flags &= !term_flags::TERM_INVALIDMS;
        return;
    }

    log_debug!("removing invalid Ms capability");
    term.flags |= term_flags::TERM_INVALIDMS;
    term.codes[tty_code_code::TTYC_MS as usize] = TtyCode::None;
}

/// The terminal feature a COLORTERM value hints at.
fn tty_term_colorterm_feature(value: &[u8]) -> Option<&'static str> {
    if value.eq_ignore_ascii_case(b"truecolor") || value.eq_ignore_ascii_case(b"24bit") {
        Some("RGB")
    } else if value.windows(3).any(|w| w == b"256") {
        Some("256")
    } else {
        None
    }
}

/// What `tty_term_create` asks of the client that the terminal is for (the client and its
/// options and environment are not rewritten, so tty_.rs has an adapter for them).
pub trait TermClient {
    /// The name of the client, for the log.
    fn name(&self) -> Vec<u8>;
    /// The strings of the array of a global option.
    fn option_strings(&self, option: &str) -> Vec<Vec<u8>>;
    /// The value of the option default-terminal.
    fn default_terminal(&self) -> Vec<u8>;
    /// Add the features of the list (separated by `sep`) to the client.
    fn parse_features(&mut self, features: &[u8], sep: &[u8]);
    /// The value of COLORTERM in the environment of the client.
    fn colorterm(&self) -> Option<Vec<u8>>;
    /// Apply the features of the client to the terminal. True if the terminal gets a new one.
    fn apply_features(&mut self, term: &mut tty_term) -> bool;
}

/// Why `tty_term_create` does not give a terminal: the text of the error.
const NO_CLEAR: &[u8] = b"terminal does not support clear";
const NO_CUP: &[u8] = b"terminal does not support cup";

/// Make the terminal `name` for a client from the list of "code=value" strings that the client
/// sent. The terminal has the next number of the order of creation, and the caller puts it in its
/// tty. A string without a '=' gives an empty value (C reads the bytes after the string there).
pub fn tty_term_create(
    client: &mut dyn TermClient,
    name: &[u8],
    caps: &[Vec<u8>],
) -> Result<Box<tty_term>, Vec<u8>> {
    log_debug!("adding term {}", _b(name));
    let mut term = Box::new(tty_term::blank());
    term.seq = next_term_seq();
    term.name = until_nul(name).to_vec();
    term.flags = term_flags::TERM_DIRECTCUP;

    // Fill in codes.
    for cap in caps {
        let cap = until_nul(cap);
        let namelen = cap.iter().position(|&b| b == b'=').unwrap_or(cap.len());
        if namelen == 0 {
            continue;
        }
        let value = cap.get(namelen + 1..).unwrap_or_default();

        for (ent, code) in TTY_TERM_CODES.iter().zip(term.codes.iter_mut()) {
            if ent.name.to_bytes() != &cap[..namelen] {
                continue;
            }

            *code = TtyCode::None;
            match ent.type_ {
                tty_code_type::None => (),
                tty_code_type::String => *code = TtyCode::String(tty_term_strip(value)),
                tty_code_type::Number => {
                    let parsed = match std::str::from_utf8(value) {
                        Ok(text) => strtonum_(text, 0, i32::MAX),
                        Err(_) => Err(c"invalid"),
                    };
                    match parsed {
                        Ok(n) => *code = TtyCode::Number(n),
                        Err(errstr) => {
                            log_debug!(
                                "{}: {}",
                                ent.name.to_string_lossy(),
                                errstr.to_string_lossy()
                            );
                        }
                    }
                }
                tty_code_type::Flag => *code = TtyCode::Flag(value.first() == Some(&b'1')),
            }
        }
    }

    // Apply terminal features.
    for list in client.option_strings("terminal-features") {
        if let Some(features) = tty_term_override_for(until_nul(&list), &term.name) {
            client.parse_features(features, b":");
        }
    }

    // Check for COLORTERM.
    if let Some(value) = client.colorterm() {
        log_debug!("{} COLORTERM={}", _b(&client.name()), _b(&value));
        if let Some(feature) = tty_term_colorterm_feature(&value) {
            client.parse_features(feature.as_bytes(), b",");
        }
    }

    // Apply overrides so any capabilities used for features are changed.
    tty_term_apply_overrides(
        &mut term,
        &client.option_strings("terminal-overrides"),
        &client.default_terminal(),
    );

    // These are always required.
    if !term.has(tty_code_code::TTYC_CLEAR) {
        tty_term_log_drop(&term);
        return Err(NO_CLEAR.to_vec());
    }
    if !term.has(tty_code_code::TTYC_CUP) {
        tty_term_log_drop(&term);
        return Err(NO_CUP.to_vec());
    }

    // Add few features that VT100-like terminals should either support or safely ignore.
    if term.flags.intersects(term_flags::TERM_VT100LIKE) {
        client.parse_features(b"bpaste,focus,title", b",");
    }

    // Add RGB feature if terminal has RGB colours.
    if (term.flag(tty_code_code::TTYC_TC) != 0 || term.has(tty_code_code::TTYC_RGB))
        && (!term.has(tty_code_code::TTYC_SETRGBF) || !term.has(tty_code_code::TTYC_SETRGBB))
    {
        client.parse_features(b"RGB", b",");
    }

    // Apply the features and overrides again.
    if client.apply_features(&mut term) {
        tty_term_apply_overrides(
            &mut term,
            &client.option_strings("terminal-overrides"),
            &client.default_terminal(),
        );
    }

    // Log the capabilities.
    for i in 0..tty_term_ncodes() {
        if let Ok(code) = tty_code_code::try_from(i) {
            log_debug!("{}{}", _b(name), _b(&term.describe(code)));
        }
    }

    Ok(term)
}

/// Drop the terminal of a tty that closes.
pub fn tty_term_drop(term: Box<tty_term>) {
    tty_term_log_drop(&term);
}

/// The log line of the drop of a terminal.
fn tty_term_log_drop(term: &tty_term) {
    log_debug!("removing term {}", _b(&term.name));
}

/// Why a terminal cannot be used: the error values of `setupterm` of ncurses, which tmux 3.8
/// turns into the text of the error.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum SetupError {
    /// The entry is a hardcopy terminal (1).
    Hardcopy,
    /// There is no entry, it cannot be read or parsed, or it is a generic terminal (0).
    Unsuitable,
    /// There is no terminal database (-1).
    NoDatabase,
}

/// The text of the error of a terminal with this name: it has the bytes of the name as they are.
fn setupterm_cause(error: SetupError, name: &[u8]) -> Vec<u8> {
    let text: &[u8] = match error {
        SetupError::Hardcopy => b"can't use hardcopy terminal: ",
        SetupError::Unsuitable => b"missing or unsuitable terminal: ",
        SetupError::NoDatabase => return b"can't find terminfo database".to_vec(),
    };
    [text, name].concat()
}

/// Why `locate` found no entry: there is no terminal database if none of the directories that
/// are searched exists. (The ncurses of the host has its own list of directories: this is the list
/// of the `terminfo-lean` crate, the directories that retmux reads.)
fn locate_error(dirs: &[std::path::PathBuf]) -> SetupError {
    if dirs.iter().any(|dir| dir.is_dir()) {
        SetupError::Unsuitable
    } else {
        SetupError::NoDatabase
    }
}

/// Read the terminfo entry of the terminal `name` as a list of "code=value" strings, in the order
/// of the table of codes. The error is the text that tmux 3.8 prints (it has the bytes of the
/// name as they are).
pub fn tty_term_read_caps(name: &[u8]) -> Result<Vec<Vec<u8>>, Vec<u8>> {
    use std::os::unix::ffi::OsStrExt as _;

    let fail = |error: SetupError| Err(setupterm_cause(error, name));

    let Ok(terminfo_path) = locate(std::ffi::OsStr::from_bytes(name)) else {
        return fail(locate_error(&search_directories()));
    };

    let Ok(terminfo_buffer) = std::fs::read(terminfo_path) else {
        return fail(SetupError::Unsuitable);
    };

    let Ok(terminfo) = parse(&terminfo_buffer) else {
        return fail(SetupError::Unsuitable);
    };

    // As setupterm of ncurses: a generic terminal is not suitable, and a hardcopy terminal
    // is not used.
    if terminfo.booleans.contains("gn") {
        return fail(SetupError::Unsuitable);
    }
    if terminfo.booleans.contains("hc") {
        return fail(SetupError::Hardcopy);
    }

    let mut caps = Vec::new();
    for ent in &TTY_TERM_CODES {
        let Ok(key) = ent.name.to_str() else {
            continue;
        };
        // The value has its bytes as they are (a string can have 8-bit bytes, as the 0x9b
        // of xterm-8bit), and it ends at its first NUL, as a C string does.
        let value: Vec<u8> = match ent.type_ {
            tty_code_type::None => continue,
            tty_code_type::String => {
                let Some(s) = terminfo.strings.get(key) else {
                    continue;
                };
                until_nul(s).to_vec()
            }
            tty_code_type::Number => {
                let Some(n) = terminfo.numbers.get(key) else {
                    continue;
                };
                n.to_string().into_bytes()
            }
            tty_code_type::Flag => {
                if !terminfo.booleans.contains(key) {
                    continue;
                }
                b"1".to_vec()
            }
        };
        caps.push([ent.name.to_bytes(), b"=", &value].concat());
    }
    Ok(caps)
}

impl tty_term {
    /// Does the terminal have the capability?
    pub fn has(&self, code: tty_code_code) -> bool {
        !matches!(self.codes[code as usize], TtyCode::None)
    }

    /// Does the terminal have the capability with this name (kmous, Ms)? A name that is not a
    /// code of tmux is not a capability.
    pub fn has_name(&self, name: &str) -> bool {
        TTY_TERM_CODES
            .iter()
            .position(|ent| !ent.name.is_empty() && ent.name.to_bytes() == name.as_bytes())
            .is_some_and(|i| self.codes[i] != TtyCode::None)
    }

    /// The string of the capability (empty if the terminal does not have it).
    pub fn string(&self, code: tty_code_code) -> &[u8] {
        match &self.codes[code as usize] {
            TtyCode::None => &[],
            TtyCode::String(s) => s,
            _ => fatalx_!("not a string: {}", code as u32),
        }
    }

    /// Expand the string of the capability with the parameters (empty if it does not expand).
    fn expand(&self, code: tty_code_code, parameters: &[Parameter]) -> Vec<u8> {
        match self
            .expand_context
            .borrow_mut()
            .expand(self.string(code), parameters)
        {
            Ok(buf) => buf,
            Err(err) => {
                log_debug!("could not expand {}: {err}", _b(code_name(code)));
                vec![]
            }
        }
    }

    pub fn string_i(&self, code: tty_code_code, a: i32) -> Vec<u8> {
        let colours = match code {
            tty_code_code::TTYC_SETAF => &self.setaf[..],
            tty_code_code::TTYC_SETAB => &self.setab[..],
            _ => &[],
        };
        match usize::try_from(a).ok().and_then(|a| colours.get(a)) {
            Some(s) => s.clone(),
            None => self.expand(code, &[Parameter::from(a)]),
        }
    }

    pub fn string_ii(&self, code: tty_code_code, a: i32, b: i32) -> Vec<u8> {
        if matches!(code, tty_code_code::TTYC_CUP)
            && self.flags.intersects(term_flags::TERM_DIRECTCUP)
            && a >= 0
            && b >= 0
        {
            return format!("\x1b[{};{}H", i64::from(a) + 1, i64::from(b) + 1).into_bytes();
        }
        self.expand(code, &[Parameter::from(a), Parameter::from(b)])
    }

    pub fn string_iii(&self, code: tty_code_code, a: i32, b: i32, c: i32) -> Vec<u8> {
        let ground = match code {
            tty_code_code::TTYC_SETRGBF => Some(38),
            tty_code_code::TTYC_SETRGBB => Some(48),
            _ => None,
        };
        if let Some(ground) = ground
            && self.flags.intersects(term_flags::TERM_DIRECTRGB)
            && a >= 0
            && b >= 0
            && c >= 0
        {
            return format!("\x1b[{ground};2;{a};{b};{c}m").into_bytes();
        }
        self.expand(
            code,
            &[Parameter::from(a), Parameter::from(b), Parameter::from(c)],
        )
    }

    pub fn string_s(&self, code: tty_code_code, a: &[u8]) -> Vec<u8> {
        self.expand(code, &[Parameter::from(until_nul(a))])
    }
}

/// Does the capability use the first and the second parameter and no other? C tmux gets the
/// answer from `tiparm_s`, which refuses a string that uses any other number of parameters.
fn tty_term_uses_two_params(x: &[u8]) -> bool {
    let mut used = [false; 10];
    let mut i = 0;
    while i < x.len() {
        if x[i] != b'%' {
            i += 1;
            continue;
        }
        match x.get(i + 1) {
            Some(b'p') => {
                if let Some(n @ b'1'..=b'9') = x.get(i + 2) {
                    used[(n - b'0') as usize] = true;
                }
                i += 3;
            }
            // A constant: %{number} or %'c'.
            Some(b'{') => {
                i = x[i..]
                    .iter()
                    .position(|&ch| ch == b'}')
                    .map_or(x.len(), |p| i + p + 1);
            }
            Some(b'\'') => i += 4,
            _ => i += 2,
        }
    }
    used[1] && used[2] && !used[3..].iter().any(|&u| u)
}

impl tty_term {
    /// Like `string_i` for a capability with two string parameters. A string that uses any other
    /// number of parameters does not expand (C tmux gets that from `tiparm_s`).
    pub fn string_ss(&self, code: tty_code_code, a: &[u8], b: &[u8]) -> Vec<u8> {
        if !tty_term_uses_two_params(self.string(code)) {
            log_debug!(
                "could not expand {}: not two parameters",
                _b(code_name(code)),
            );
            return vec![];
        }
        self.expand(
            code,
            &[Parameter::from(until_nul(a)), Parameter::from(until_nul(b))],
        )
    }

    /// The number of the capability (0 if the terminal does not have it).
    pub fn number(&self, code: tty_code_code) -> i32 {
        match self.codes[code as usize] {
            TtyCode::None => 0,
            TtyCode::Number(n) => n,
            _ => fatalx_!("not a number: {}", code as u32),
        }
    }

    /// The flag of the capability (0 if the terminal does not have it).
    pub fn flag(&self, code: tty_code_code) -> i32 {
        match self.codes[code as usize] {
            TtyCode::None => 0,
            TtyCode::Flag(f) => f as i32,
            _ => fatalx_!("not a flag: {}", code as u32),
        }
    }

    /// The line that `show-messages -T` prints for the capability: at most 255 bytes, and the
    /// string with its special bytes escaped, at most 127 bytes.
    pub fn describe(&self, code: tty_code_code) -> Vec<u8> {
        let head = format!(
            "{:4}: {}: ",
            code as u32,
            String::from_utf8_lossy(code_name(code))
        );
        let mut line = head.into_bytes();
        match &self.codes[code as usize] {
            TtyCode::None => line.extend_from_slice(b"[missing]"),
            TtyCode::String(value) => {
                let mut out: [u8; 128] = [0; 128];
                strnvis(
                    &mut out,
                    value,
                    vis_flags::VIS_OCTAL
                        | vis_flags::VIS_CSTYLE
                        | vis_flags::VIS_TAB
                        | vis_flags::VIS_NL,
                );
                line.extend_from_slice(b"(string) ");
                line.extend_from_slice(until_nul(&out));
            }
            TtyCode::Number(n) => line.extend_from_slice(format!("(number) {n}").as_bytes()),
            TtyCode::Flag(flag) => line.extend_from_slice(format!("(flag) {flag}").as_bytes()),
        }
        line.truncate(255);
        line
    }
}

#[cfg(test)]
mod tests {
    use super::tty_term_colorterm_feature as feature;
    use super::tty_term_uses_two_params as two;
    use super::{SetupError, TtyCode, locate_error, setupterm_cause, tty_term_strip};
    use super::{TermClient, tty_term_create, tty_term_drop};
    use crate::{term_flags, tty_code_code, tty_term};
    use std::path::PathBuf;

    #[test]
    fn no_database_when_no_directory_of_the_list_exists() {
        let missing = PathBuf::from("/nonexistent-retmux-terminfo-a");
        let other = PathBuf::from("/nonexistent-retmux-terminfo-b");
        assert_eq!(locate_error(&[]), SetupError::NoDatabase);
        assert_eq!(
            locate_error(&[missing.clone(), other]),
            SetupError::NoDatabase
        );
        // One directory is enough, also when the entry is not in it.
        assert_eq!(
            locate_error(&[missing, std::env::temp_dir()]),
            SetupError::Unsuitable
        );
        assert_eq!(
            setupterm_cause(SetupError::NoDatabase, b"x"),
            b"can't find terminfo database"
        );
    }

    #[test]
    fn the_cause_of_a_terminal_that_is_not_used_has_the_bytes_of_its_name() {
        assert_eq!(
            setupterm_cause(SetupError::Unsuitable, b"a\x80b\xe9"),
            b"missing or unsuitable terminal: a\x80b\xe9"
        );
        assert_eq!(
            setupterm_cause(SetupError::Hardcopy, b"tt-hc"),
            b"can't use hardcopy terminal: tt-hc"
        );
    }

    #[test]
    fn two_params() {
        assert!(two(b"\x1b]52;%p1%s;%p2%s\x07"));
        assert!(two(b"\x1b]52;%p2%s%p1%s\x07"));
        assert!(two(b"\x1b]52;%p1%s%p1%s;%p2%s"));
        assert!(two(b"\x1b]52;%p1%s%%p3;%{3}%p2%s"));
        assert!(!two(b""));
        assert!(!two(b"xyz"));
        assert!(!two(b"\x1b]52;;%p2%s\x07"));
        assert!(!two(b"\x1b]52;%p1%s;\x07"));
        assert!(!two(b"\x1b]52;%p1%s;%p3%s\x07"));
        assert!(!two(b"\x1b]52;%p1%s;%p2%s%p9%s"));
    }

    #[test]
    fn strip_removes_the_padding() {
        assert_eq!(tty_term_strip(b"a$<5>b"), b"ab");
        assert_eq!(tty_term_strip(b"a$<5"), b"a");
        assert_eq!(tty_term_strip(b"$<5>"), b"");
        assert_eq!(tty_term_strip(b"a$b"), b"a$b");
        assert_eq!(tty_term_strip(b"\x1b[H\x1b[2J$<50/>"), b"\x1b[H\x1b[2J");
        assert_eq!(tty_term_strip(b"no padding\0cut"), b"no padding");
        // A string with padding is cut at 8191 bytes, as the buffer of C is.
        let long = [b"$".as_slice(), &[b'a'; 9000]].concat();
        assert_eq!(tty_term_strip(&long).len(), 8191);
        assert_eq!(tty_term_strip(&[b'a'; 9000]).len(), 9000);
    }

    #[test]
    fn a_capability_gives_its_value() {
        let mut blank = tty_term::blank();
        let (clear, colors, am) = (
            tty_code_code::TTYC_CLEAR,
            tty_code_code::TTYC_COLORS,
            tty_code_code::TTYC_AM,
        );
        blank.codes[clear as usize] = TtyCode::String(b"\x1b[H".to_vec());
        blank.codes[colors as usize] = TtyCode::Number(256);
        blank.codes[am as usize] = TtyCode::Flag(false);
        let term = &blank;
        assert!(term.has(clear));
        assert!(term.has(am));
        assert!(!term.has(tty_code_code::TTYC_CUP));
        assert_eq!(term.string(clear), b"\x1b[H");
        assert!(term.string(tty_code_code::TTYC_CUP).is_empty());
        assert_eq!(term.number(colors), 256);
        assert_eq!(term.number(tty_code_code::TTYC_U8), 0);
        assert_eq!(term.flag(am), 0);
        assert_eq!(term.flag(tty_code_code::TTYC_XT), 0);
        assert!(term.has_name("clear"));
        assert!(!term.has_name("cup"));
        assert!(!term.has_name("nosuchcode"));
    }

    #[test]
    fn describe_gives_the_line_of_show_messages() {
        let mut term = tty_term::blank();
        let (clear, colors, am, cup) = (
            tty_code_code::TTYC_CLEAR,
            tty_code_code::TTYC_COLORS,
            tty_code_code::TTYC_AM,
            tty_code_code::TTYC_CUP,
        );
        term.codes[clear as usize] = TtyCode::String(b"\x1b[H\n".to_vec());
        term.codes[colors as usize] = TtyCode::Number(256);
        term.codes[am as usize] = TtyCode::Flag(false);
        let line = |code: tty_code_code| String::from_utf8(term.describe(code)).unwrap();
        assert_eq!(
            line(clear),
            format!("{:4}: clear: (string) \\033[H\\n", clear as u32)
        );
        assert_eq!(
            line(colors),
            format!("{:4}: colors: (number) 256", colors as u32)
        );
        assert_eq!(line(am), format!("{:4}: am: (flag) false", am as u32));
        assert_eq!(line(cup), format!("{:4}: cup: [missing]", cup as u32));
        // A long string is cut: 127 bytes of the escaped string, and the line at 255 bytes.
        let mut long = tty_term::blank();
        long.codes[clear as usize] = TtyCode::String(vec![b'a'; 300]);
        let head = format!("{:4}: clear: (string) ", clear as u32);
        assert_eq!(
            String::from_utf8(long.describe(clear)).unwrap(),
            format!("{head}{}", "a".repeat(127))
        );
    }

    #[test]
    fn the_colour_strings_follow_the_overrides() {
        let mut term = tty_term::blank();
        for value in ["A", "B"] {
            let list = format!("*:setaf={value}%p1%d:setab={value}b%p1%d").into_bytes();
            super::tty_term_apply_overrides(&mut term, &[list], b"");
            let af = term.string_i(tty_code_code::TTYC_SETAF, 255);
            let ab = term.string_i(tty_code_code::TTYC_SETAB, 0);
            assert_eq!(af, format!("{value}255").into_bytes());
            assert_eq!(ab, format!("{value}b0").into_bytes());
        }
        // Above the table the capability is expanded as before.
        assert_eq!(term.string_i(tty_code_code::TTYC_SETAF, 256), b"B256");
    }

    #[test]
    fn a_capability_expands_with_its_parameters() {
        let mut term = tty_term::blank();
        let (cup, cub, ms) = (
            tty_code_code::TTYC_CUP,
            tty_code_code::TTYC_CUB,
            tty_code_code::TTYC_MS,
        );
        term.codes[cup as usize] = TtyCode::String(b"\x1b[%i%p1%d;%p2%dH".to_vec());
        term.codes[cub as usize] = TtyCode::String(b"\x1b[%p1%dD".to_vec());
        term.codes[ms as usize] = TtyCode::String(b"\x1b]52;%p1%s;%p2%s\x07".to_vec());
        assert_eq!(term.string_ii(cup, 4, 9), b"\x1b[5;10H");
        assert_eq!(term.string_i(cub, 2), b"\x1b[2D");
        assert_eq!(term.string_ss(ms, b"c", b"?"), b"\x1b]52;c;?\x07");
        term.codes[tty_code_code::TTYC_SWD as usize] =
            TtyCode::String(b"\x1b]7;%p1%s\x1b\\".to_vec());
        assert_eq!(
            term.string_s(tty_code_code::TTYC_SWD, b"/a\0x"),
            b"\x1b]7;/a\x1b\\"
        );
        // A string that does not use two parameters does not expand with two.
        assert!(term.string_ss(cub, b"c", b"?").is_empty());
        // A capability that the terminal does not have gives nothing.
        assert!(term.string_i(tty_code_code::TTYC_CUU, 1).is_empty());
    }

    #[test]
    fn override_items_are_split_at_a_colon() {
        use super::tty_term_override_next as next;
        let s = b"xterm*:clear=a::b:kf1@::x";
        let mut offset = 0;
        assert_eq!(next(s, &mut offset).as_deref(), Some(&b"xterm*"[..]));
        assert_eq!(next(s, &mut offset).as_deref(), Some(&b"clear=a:b"[..]));
        assert_eq!(next(s, &mut offset).as_deref(), Some(&b"kf1@:x"[..]));
        assert_eq!(next(s, &mut offset), None);
        assert_eq!(next(b"", &mut 0), None);
        // An item of 8191 bytes or more ends the list.
        assert_eq!(next(&[b'a'; 9000], &mut 0), None);
        assert_eq!(next(&[b'a'; 8190], &mut 0).map(|v| v.len()), Some(8190));
    }

    #[test]
    fn overrides_change_the_capabilities() {
        use super::tty_term_apply as apply;
        use crate::term_flags;
        let (clear, colors, tc, am) = (
            tty_code_code::TTYC_CLEAR as usize,
            tty_code_code::TTYC_COLORS as usize,
            tty_code_code::TTYC_TC as usize,
            tty_code_code::TTYC_AM as usize,
        );
        let mut term = tty_term::blank();
        term.codes[am] = TtyCode::Flag(true);
        apply(
            &mut term,
            b"clear=\\033[H$<5>:colors=256:Tc:am@:nosuch=1::x",
            true,
            term_flags::empty(),
        );
        assert_eq!(term.codes[clear], TtyCode::String(b"\x1b[H$<5>".to_vec()));
        assert_eq!(term.codes[colors], TtyCode::Number(256));
        assert_eq!(term.codes[tc], TtyCode::Flag(true));
        assert_eq!(term.codes[am], TtyCode::None);
        // NOREPLACE keeps what the terminal has. A bad number stops the item and the next ones
        // still apply.
        apply(
            &mut term,
            b"clear=x:colors=y:colors=8:Tc",
            true,
            term_flags::TERM_NOREPLACE,
        );
        assert_eq!(term.codes[clear], TtyCode::String(b"\x1b[H$<5>".to_vec()));
        assert_eq!(term.codes[colors], TtyCode::Number(256));
        apply(&mut term, b"colors=y:clear=z", true, term_flags::empty());
        assert_eq!(term.codes[colors], TtyCode::Number(256));
        assert_eq!(term.codes[clear], TtyCode::String(b"z".to_vec()));
    }

    /// A client that records what a terminal asks of it.
    #[derive(Default)]
    struct FakeClient {
        terminal_features: Vec<Vec<u8>>,
        terminal_overrides: Vec<Vec<u8>>,
        colorterm: Option<Vec<u8>>,
        /// The features that the terminal asked for: the text and the separator.
        parsed: Vec<(Vec<u8>, Vec<u8>)>,
    }

    impl TermClient for FakeClient {
        fn name(&self) -> Vec<u8> {
            b"client".to_vec()
        }

        fn option_strings(&self, option: &str) -> Vec<Vec<u8>> {
            match option {
                "terminal-features" => self.terminal_features.clone(),
                _ => self.terminal_overrides.clone(),
            }
        }

        fn parse_features(&mut self, features: &[u8], sep: &[u8]) {
            self.parsed.push((features.to_vec(), sep.to_vec()));
        }

        fn default_terminal(&self) -> Vec<u8> {
            b"tmux-256color".to_vec()
        }

        fn colorterm(&self) -> Option<Vec<u8>> {
            self.colorterm.clone()
        }

        fn apply_features(&mut self, _term: &mut tty_term) -> bool {
            false
        }
    }

    fn caps(list: &[&[u8]]) -> Vec<Vec<u8>> {
        list.iter().map(|cap| cap.to_vec()).collect()
    }

    #[test]
    fn a_terminal_is_made_from_the_capabilities_of_the_client() {
        let mut client = FakeClient::default();
        let list = caps(&[
            b"clear=\x1b[H\x1b[2J$<50>",
            b"cup=\x1b[%i%p1%d;%p2%dH",
            b"colors=256",
            b"colors=x",
            b"am=1",
            b"xenl=1",
            b"nosuchcode=1",
            b"=empty",
        ]);
        let term = tty_term_create(&mut client, b"xterm", &list).unwrap();
        assert_eq!(term.name, b"xterm");
        let (clear, cup, colors, am) = (
            tty_code_code::TTYC_CLEAR,
            tty_code_code::TTYC_CUP,
            tty_code_code::TTYC_COLORS,
            tty_code_code::TTYC_AM,
        );
        assert_eq!(term.string(clear), b"\x1b[H\x1b[2J");
        assert_eq!(term.string_ii(cup, 0, 1), b"\x1b[1;2H");
        // A bad number leaves the capability missing, also after a good one (as C does).
        assert!(!term.has(colors));
        assert_eq!(term.flag(am), 1);
        // The clear string starts with CSI: the terminal is like a VT100.
        assert!(term.flags.contains(term_flags::TERM_VT100LIKE));
        assert_eq!(
            client.parsed,
            [(b"bpaste,focus,title".to_vec(), b",".to_vec())]
        );
        // The ACS table is the default one, because the terminal has no acsc.
        assert_eq!(term.acs[b'q' as usize][0], b'-');
    }

    #[test]
    fn a_capability_without_an_equal_sign_has_an_empty_value() {
        let mut client = FakeClient::default();
        let list = caps(&[b"clear=\x1b[H", b"cup=x", b"am", b"colors", b"bel", b"Tc"]);
        let term = tty_term_create(&mut client, b"vt", &list).unwrap();
        assert_eq!(term.flag(tty_code_code::TTYC_AM), 0);
        assert!(term.has(tty_code_code::TTYC_AM));
        assert!(!term.has(tty_code_code::TTYC_COLORS));
        assert!(term.has(tty_code_code::TTYC_BEL));
        assert!(term.string(tty_code_code::TTYC_BEL).is_empty());
        assert_eq!(term.flag(tty_code_code::TTYC_TC), 0);
    }

    #[test]
    fn a_terminal_needs_clear_and_cup() {
        let mut client = FakeClient::default();
        let error = |list: &[&[u8]], client: &mut FakeClient| {
            tty_term_create(client, b"vt", &caps(list)).err()
        };
        assert_eq!(
            error(&[b"cup=x"], &mut client).as_deref(),
            Some(&b"terminal does not support clear"[..])
        );
        assert_eq!(
            error(&[b"clear=x"], &mut client).as_deref(),
            Some(&b"terminal does not support cup"[..])
        );
        assert!(error(&[b"clear=x", b"cup=y"], &mut client).is_none());
    }

    #[test]
    fn the_options_of_the_client_change_the_terminal() {
        let mut client = FakeClient {
            terminal_features: vec![b"xterm*:RGB:title".to_vec(), b"other*:mouse".to_vec()],
            terminal_overrides: vec![b"xterm*:cup=a:am@".to_vec(), b"other*:cup=b".to_vec()],
            colorterm: Some(b"truecolor".to_vec()),
            ..FakeClient::default()
        };
        let list = caps(&[b"clear=x", b"cup=y", b"am=1"]);
        let term = tty_term_create(&mut client, b"xterm-256color", &list).unwrap();
        assert_eq!(term.string(tty_code_code::TTYC_CUP), b"a");
        assert!(!term.has(tty_code_code::TTYC_AM));
        // The terminal has no am: it is marked.
        assert!(term.flags.contains(term_flags::TERM_NOAM));
        assert_eq!(
            client.parsed,
            [
                (b"RGB:title".to_vec(), b":".to_vec()),
                (b"RGB".to_vec(), b",".to_vec()),
            ]
        );
    }

    #[test]
    fn a_terminal_that_is_made_later_has_a_greater_number() {
        let mut client = FakeClient::default();
        let list = caps(&[b"clear=x", b"cup=y"]);
        let a = tty_term_create(&mut client, b"a", &list).unwrap();
        let b = tty_term_create(&mut client, b"b", &list).unwrap();
        let c = tty_term_create(&mut client, b"c", &list).unwrap();
        // The numbers come from a counter of this thread: they go up by one each time.
        assert_eq!(b.seq, a.seq + 1);
        assert_eq!(c.seq, b.seq + 1);
        // A terminal that is dropped does not give its number again.
        tty_term_drop(b);
        let d = tty_term_create(&mut client, b"d", &list).unwrap();
        assert_eq!(d.seq, c.seq + 1);
    }

    #[test]
    fn colorterm_feature() {
        assert_eq!(feature(b"truecolor"), Some("RGB"));
        assert_eq!(feature(b"24BIT"), Some("RGB"));
        assert_eq!(feature(b"xterm-256color"), Some("256"));
        assert_eq!(feature(b"256"), Some("256"));
        assert_eq!(feature(b"25"), None);
        assert_eq!(feature(b""), None);
        assert_eq!(feature(b"yes"), None);
    }
}
