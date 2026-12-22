// Copyright (c) 2026 Nicholas Marriott <nicholas.marriott@gmail.com>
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
//
// Fuzzy matching in the style of fzf. The pattern is split into groups by |
// and each group is split on spaces into terms. A row matches if any group
// matches; within a group all positive terms must match and all inverse terms
// must not match.
//
// Plain positive terms are fuzzy subsequences. A leading ' makes a term an
// exact substring match, ^ anchors a term at the start and $ anchors it at
// the end. A leading ! inverts the term. Plain inverse terms are exact
// substring matches rather than inverse fuzzy matches, like fzf.
//
// Both the pattern and the text are UTF-8. The text may contain tmux style
// directives (#[...]); these and their contents are invisible to matching and
// occupy no columns, but align= styles do move the surrounding text and are
// accounted for exactly as format_draw lays it out (the no-list layout, see
// format_draw_none). Matching is smart-case: case is ignored unless the pattern
// contains an uppercase character (ASCII case folding only; other characters
// are compared exactly by their UTF-8 data).
//
// On a match the columns occupied by matched characters are returned, so the
// caller can highlight them; None is returned if there is no match. A cheap
// fzf-style score (matches at the start, after word boundaries and in
// contiguous runs score higher) is also produced so callers can rank
// best-match-first.
#![forbid(unsafe_code)]

use std::cell::Cell;
use std::time::{Duration, Instant};

use crate::*;

const FUZZY_BONUS_EXACT: i64 = 1000;
const FUZZY_BONUS_PREFIX: i64 = 200;
const FUZZY_BONUS_SUFFIX: i64 = 100;
const FUZZY_BONUS_START: i64 = 12;
const FUZZY_BONUS_BOUNDARY: i64 = 8;
const FUZZY_BONUS_CONSECUTIVE: i64 = 6;
const FUZZY_PENALTY_LEADING: i64 = 1;
const FUZZY_PENALTY_LEADING_MAX: usize = 10;
const FUZZY_PENALTY_GAP: i64 = 1;

/// The alignments of the layout: the values of `style_align`, where the default one is the left.
const ALIGNS: usize = style_align::STYLE_ALIGN_ABSOLUTE_CENTRE as usize + 1;
const LEFT: usize = style_align::STYLE_ALIGN_LEFT as usize;
const CENTRE: usize = style_align::STYLE_ALIGN_CENTRE as usize;
const RIGHT: usize = style_align::STYLE_ALIGN_RIGHT as usize;
const ABSOLUTE_CENTRE: usize = style_align::STYLE_ALIGN_ABSOLUTE_CENTRE as usize;

/// A match that takes longer than this is no match.
const FUZZY_TIME_LIMIT: Duration = Duration::from_millis(100);
/// The clock is read once in this number of loop steps.
const FUZZY_TIME_LOOP_CHECK: u32 = 10_000;

/// The time that a match has left.
struct fuzzy_clock {
    end: Instant,
    check: Cell<u32>,
    stopped: Cell<bool>,
}

impl fuzzy_clock {
    fn new(limit: Duration) -> Self {
        Self {
            end: Instant::now() + limit,
            check: Cell::new(0),
            stopped: Cell::new(false),
        }
    }

    /// One step of a loop: false if the match has taken too long.
    fn running(&self) -> bool {
        self.check.set(self.check.get().wrapping_add(1));
        if !self.check.get().is_multiple_of(FUZZY_TIME_LOOP_CHECK) || Instant::now() < self.end {
            return true;
        }
        self.stopped.set(true);
        false
    }
}

/// The result of a match.
#[derive(Debug, PartialEq, Eq)]
pub struct fuzzy_result {
    /// The display columns of the matched characters, in order, each one once.
    pub columns: Vec<u32>,
    /// A higher score is a better match.
    pub score: u32,
}

/// A single visible character of the text.
struct fuzzy_char {
    align: usize,
    /// The original UTF-8 data.
    ud: utf8_data,
    width: u32,
    /// Within its alignment.
    offset: u32,
}

/// One parsed query term.
struct fuzzy_term<'a> {
    inverse: bool,
    exact: bool,
    prefix: bool,
    suffix: bool,
    text: &'a [u8],
}

/// The bytes of a character.
fn ud_bytes(ud: &utf8_data) -> &[u8] {
    ud.data.get(..usize::from(ud.size)).unwrap_or_default()
}

/// Is this character a word boundary, so a match after it scores higher?
fn fuzzy_is_boundary(ud: &utf8_data) -> bool {
    ud.size == 1 && b" -_/.:".contains(&ud.data[0])
}

/// Compare two characters, folding ASCII case if wanted. UTF-8 is compared directly without case
/// folding.
fn fuzzy_char_equal(a: &utf8_data, b: &utf8_data, fold: bool) -> bool {
    if fold && a.size == 1 && b.size == 1 && a.data[0] < 0x80 && b.data[0] < 0x80 {
        return a.data[0].eq_ignore_ascii_case(&b.data[0]);
    }
    ud_bytes(a) == ud_bytes(b)
}

/// Map a style alignment onto one of the four layout columns.
fn fuzzy_align(align: style_align) -> usize {
    if align == style_align::STYLE_ALIGN_DEFAULT {
        LEFT
    } else {
        align as usize
    }
}

/// Decode one character from the start of a text (that is not empty), multibyte or single byte.
/// Bytes that do not make a character are a character of their own. Returns the character and the
/// bytes that it took.
fn fuzzy_decode_one(bytes: &[u8]) -> (utf8_data, usize) {
    let mut ud = utf8_data::default();
    let first = bytes.first().copied().unwrap_or_default();

    if utf8_open(&mut ud, first) == utf8_state::UTF8_MORE {
        let mut more = utf8_state::UTF8_MORE;
        let mut used = 0;
        loop {
            used += 1;
            match bytes.get(used) {
                Some(&byte) if more == utf8_state::UTF8_MORE => {
                    more = utf8_append(&mut ud, byte);
                }
                _ => break,
            }
        }
        if more == utf8_state::UTF8_DONE {
            return (ud, used);
        }
    }
    utf8_set(&mut ud, first);
    (ud, 1)
}

/// The visible characters of a text.
struct fuzzy_text {
    chars: Vec<fuzzy_char>,
    /// The width of each alignment.
    widths: [u32; ALIGNS],
}

impl fuzzy_text {
    /// Add a visible character, updating the alignment width.
    fn add(&mut self, align: usize, ud: &utf8_data) {
        let width = u32::from(ud.width);
        let Some(slot) = self.widths.get_mut(align) else {
            return;
        };
        self.chars.push(fuzzy_char {
            align,
            ud: *ud,
            width,
            offset: *slot,
        });
        *slot = slot.saturating_add(width);
    }
}

/// The scan of a text into visible characters.
struct fuzzy_scan<'a> {
    text: &'a [u8],
    /// Where the scan is.
    cp: usize,
    /// The alignment now.
    current: usize,
    sy: style,
    out: fuzzy_text,
}

/// An ASCII character.
fn fuzzy_ascii(ch: u8) -> utf8_data {
    let mut ud = utf8_data::default();
    utf8_set(&mut ud, ch);
    ud
}

impl<'a> fuzzy_scan<'a> {
    /// Scan the text into an array of visible characters, skipping styles and recording the
    /// alignment and intra-alignment offset of each. The text has no NUL.
    fn run(text: &'a [u8], clock: &fuzzy_clock) -> fuzzy_text {
        let mut sy = STYLE_DEFAULT;
        style_set(&mut sy, &GRID_DEFAULT_CELL);
        let mut scan = Self {
            text,
            cp: 0,
            current: LEFT,
            sy,
            out: fuzzy_text {
                chars: Vec::new(),
                widths: [0; ALIGNS],
            },
        };

        while scan.cp < text.len() && clock.running() {
            let more = if text[scan.cp] == b'#' {
                scan.hashes()
            } else {
                scan.character();
                true
            };
            if !more {
                break;
            }
        }
        scan.out
    }

    /// Add the character n times.
    fn add_n(&mut self, n: usize, ch: u8) {
        let ud = fuzzy_ascii(ch);
        for _ in 0..n {
            self.out.add(self.current, &ud);
        }
    }

    /// Decode one character, multibyte or single byte.
    fn character(&mut self) {
        let (ud, used) = fuzzy_decode_one(&self.text[self.cp..]);
        self.cp += used;

        // Skip non-printable single bytes (control characters and raw bytes left over from a
        // failed decode); keep printable ASCII and any decoded UTF-8.
        if ud.size == 1 && (ud.data[0] <= 0x1f || ud.data[0] >= 0x7f) {
            return;
        }
        self.out.add(self.current, &ud);
    }

    /// Handle a run of #s, which may introduce a style. False if the scan ends.
    fn hashes(&mut self) -> bool {
        let n = self.text[self.cp..]
            .iter()
            .take_while(|&&b| b == b'#')
            .count();
        if self.text.get(self.cp + n) != Some(&b'[') {
            // Escaped #s: ##->#, so half (rounded up).
            self.add_n(n.div_ceil(2), b'#');
            self.cp += n;
            return true;
        }

        // Even count: all #s escaped, the [ is literal.
        self.add_n(n / 2, b'#');
        if n % 2 == 0 {
            self.add_n(1, b'[');
            self.cp += n + 1;
            return true;
        }

        // Odd count: this is a style, find and parse it.
        self.style(self.cp + n + 1)
    }

    /// The style that starts at the position: parse it and go on after it. False if it does not
    /// end.
    fn style(&mut self, start: usize) -> bool {
        let Some(rest) = self.text.get(start..) else {
            return false;
        };
        let Some(length) = format_skip_bytes(rest, b"]") else {
            return false;
        };
        let end = start + length;

        if let Some(style) = self.text.get(start..end)
            && style_parse(&mut self.sy, &GRID_DEFAULT_CELL, style).is_ok()
        {
            self.current = fuzzy_align(self.sy.align);
        }
        self.cp = end + 1;
        true
    }
}

/// Decode a UTF-8 term into an array of characters. None if there are more than `limit` of them: a
/// term of that length cannot match.
fn fuzzy_decode(tok: &[u8], limit: usize) -> Option<Vec<utf8_data>> {
    let mut out = Vec::new();
    let mut cp = 0;
    while cp < tok.len() {
        if out.len() == limit {
            return None;
        }
        let (ud, used) = fuzzy_decode_one(&tok[cp..]);
        out.push(ud);
        cp += used;
    }
    Some(out)
}

/// Is the character before the position a boundary?
fn fuzzy_boundary_before(cs: &[fuzzy_char], pos: usize) -> bool {
    pos.checked_sub(1)
        .and_then(|before| cs.get(before))
        .is_some_and(|fc| fuzzy_is_boundary(&fc.ud))
}

/// The penalty for the characters before the first one that matches.
fn fuzzy_leading_penalty(start: usize) -> i64 {
    i64::try_from(start.min(FUZZY_PENALTY_LEADING_MAX)).unwrap_or_default() * FUZZY_PENALTY_LEADING
}

/// Add the score for a fuzzy token matched at the given positions.
fn fuzzy_score_positions(pos: &[usize], cs: &[fuzzy_char]) -> i64 {
    let (Some(&first), Some(&last)) = (pos.first(), pos.last()) else {
        return 0;
    };
    let mut score = 0;

    if first == 0 {
        score += FUZZY_BONUS_START;
    } else {
        if fuzzy_boundary_before(cs, first) {
            score += FUZZY_BONUS_BOUNDARY;
        }
        score -= fuzzy_leading_penalty(first);
    }
    for pair in pos.windows(2) {
        if pair[1] == pair[0] + 1 {
            score += FUZZY_BONUS_CONSECUTIVE;
        } else if fuzzy_boundary_before(cs, pair[1]) {
            score += FUZZY_BONUS_BOUNDARY;
        }
    }
    let span = last - first + 1;
    let gap = i64::try_from(span - pos.len()).unwrap_or(i64::MAX);
    score.saturating_sub(gap * FUZZY_PENALTY_GAP)
}

/// Find a subsequence of the visible characters from the start: the positions of the characters of
/// the token.
fn fuzzy_subsequence(
    tok: &[utf8_data],
    cs: &[fuzzy_char],
    fold: bool,
    clock: &fuzzy_clock,
) -> Option<Vec<usize>> {
    let mut pos = Vec::with_capacity(tok.len());
    let mut ci = 0;
    for t in tok {
        while cs
            .get(ci)
            .is_some_and(|fc| !fuzzy_char_equal(t, &fc.ud, fold))
        {
            if !clock.running() {
                return None;
            }
            ci += 1;
        }
        cs.get(ci)?;
        pos.push(ci);
        ci += 1;
    }
    Some(pos)
}

/// Compact the positions of a subsequence backwards to prefer a shorter span.
fn fuzzy_compact(
    pos: &mut [usize],
    tok: &[utf8_data],
    cs: &[fuzzy_char],
    fold: bool,
    clock: &fuzzy_clock,
) -> Option<()> {
    let mut ci = *pos.last()?;
    for pi in (0..tok.len()).rev() {
        while !fuzzy_char_equal(&tok[pi], &cs.get(ci)?.ud, fold) {
            if !clock.running() {
                return None;
            }
            ci = ci.checked_sub(1)?;
        }
        *pos.get_mut(pi)? = ci;
        if pi != 0 {
            ci = ci.checked_sub(1)?;
        }
    }
    Some(())
}

/// Match a token as a subsequence of the visible characters. Returns the positions of the
/// characters, if the token matches.
fn fuzzy_match_fuzzy(
    tok: &[utf8_data],
    cs: &[fuzzy_char],
    fold: bool,
    clock: &fuzzy_clock,
) -> Option<Vec<usize>> {
    if tok.is_empty() || cs.is_empty() {
        return None;
    }
    let mut pos = fuzzy_subsequence(tok, cs, fold, clock)?;
    fuzzy_compact(&mut pos, tok, cs, fold, clock)?;
    Some(pos)
}

/// Score an exact, prefix or suffix match.
fn fuzzy_score_exact(
    start: usize,
    tok: usize,
    cs: &[fuzzy_char],
    prefix: bool,
    suffix: bool,
) -> i64 {
    let len = |n: usize| i64::try_from(n).unwrap_or(i64::MAX);
    let mut score = FUZZY_BONUS_EXACT + len(tok) * FUZZY_BONUS_CONSECUTIVE;

    if prefix {
        score += FUZZY_BONUS_PREFIX;
    }
    if suffix {
        score += FUZZY_BONUS_SUFFIX;
    }
    if start == 0 {
        score += FUZZY_BONUS_START;
    } else if fuzzy_boundary_before(cs, start) {
        score += FUZZY_BONUS_BOUNDARY;
    }
    score -= fuzzy_leading_penalty(start);
    if !prefix && !suffix {
        score -= len(cs.len().saturating_sub(start + tok));
    }
    score
}

/// The first and the end of the places where a term of the length can start, if it can be in a text
/// of the length.
fn fuzzy_exact_range(
    ncs: usize,
    toklen: usize,
    prefix: bool,
    suffix: bool,
) -> Option<(usize, usize)> {
    if toklen == 0 || toklen > ncs || (prefix && suffix && toklen != ncs) {
        return None;
    }
    Some(if prefix {
        (0, 1)
    } else if suffix {
        (ncs - toklen, ncs - toklen + 1)
    } else {
        (0, ncs - toklen + 1)
    })
}

/// Match an exact, prefix or suffix term against the visible characters. Returns the score and the
/// start of the best match.
fn fuzzy_match_exact(
    tok: &[utf8_data],
    cs: &[fuzzy_char],
    fold: bool,
    prefix: bool,
    suffix: bool,
    clock: &fuzzy_clock,
) -> Option<(i64, usize)> {
    let toklen = tok.len();
    let (start, end) = fuzzy_exact_range(cs.len(), toklen, prefix, suffix)?;

    let mut best: Option<(i64, usize)> = None;
    for i in start..end {
        let Some(window) = cs.get(i..i + toklen) else {
            break;
        };
        if !window
            .iter()
            .zip(tok)
            .all(|(fc, t)| clock.running() && fuzzy_char_equal(t, &fc.ud, fold))
        {
            if clock.stopped.get() {
                return None;
            }
            continue;
        }
        let value = fuzzy_score_exact(i, toklen, cs, prefix, suffix);
        if best.is_none_or(|(bestscore, _)| value > bestscore) {
            best = Some((value, i));
        }
    }
    best
}

/// Parse one term (a word that is not empty).
fn fuzzy_parse_term(tok: &[u8]) -> Option<fuzzy_term<'_>> {
    let mut term = fuzzy_term {
        inverse: false,
        exact: false,
        prefix: false,
        suffix: false,
        text: tok,
    };

    if let Some(rest) = term.text.strip_prefix(b"!") {
        term.inverse = true;
        term.text = rest;
    }
    if term.text.is_empty() {
        return None;
    }
    if let Some(rest) = term.text.strip_prefix(b"'") {
        term.exact = true;
        term.text = rest;
    } else if let Some(rest) = term.text.strip_prefix(b"^") {
        term.exact = true;
        term.prefix = true;
        term.text = rest;
    }
    if term.text.is_empty() {
        return None;
    }
    if let Some(rest) = term.text.strip_suffix(b"$") {
        term.exact = true;
        term.suffix = true;
        term.text = rest;
    }
    if term.text.is_empty() {
        return None;
    }

    if term.inverse {
        term.exact = true;
    }
    Some(term)
}

/// Match one parsed term: add its score and the characters that it matches. An inverse term
/// matches if its text is not there.
fn fuzzy_match_term(
    term: &fuzzy_term,
    cs: &[fuzzy_char],
    fold: bool,
    score: &mut i64,
    matched: &mut [bool],
    clock: &fuzzy_clock,
) -> bool {
    // A term with more characters than the text cannot match.
    let Some(tok) = fuzzy_decode(term.text, cs.len()) else {
        return term.inverse;
    };

    let found = if term.exact {
        fuzzy_match_exact(&tok, cs, fold, term.prefix, term.suffix, clock)
            .map(|(value, start)| (value, (start..start + tok.len()).collect::<Vec<_>>()))
    } else {
        fuzzy_match_fuzzy(&tok, cs, fold, clock).map(|pos| (fuzzy_score_positions(&pos, cs), pos))
    };

    if clock.stopped.get() {
        return false;
    }
    if term.inverse {
        return found.is_none();
    }
    let Some((value, pos)) = found else {
        return false;
    };
    *score = score.saturating_add(value);
    for p in pos {
        if let Some(m) = matched.get_mut(p) {
            *m = true;
        }
    }
    true
}

/// Match one AND group of terms. The score and the matched characters are filled in.
fn fuzzy_match_group(
    group: &[u8],
    cs: &[fuzzy_char],
    fold: bool,
    score: &mut i64,
    matched: &mut [bool],
    clock: &fuzzy_clock,
) -> bool {
    let mut any = false;

    *score = 0;
    for word in group.split(|&b| b == b' ').filter(|word| !word.is_empty()) {
        let Some(term) = fuzzy_parse_term(word) else {
            return false;
        };
        any = true;
        if !fuzzy_match_term(&term, cs, fold, score, matched, clock) {
            return false;
        }
    }
    any
}

/// The start columns, the first visible character and the number of visible characters of each
/// alignment, mirroring `format_draw_none`.
fn fuzzy_layout(
    widths: &[u32; ALIGNS],
    width: u32,
) -> ([u32; ALIGNS], [u32; ALIGNS], [u32; ALIGNS]) {
    let (mut wl, mut wc, mut wr) = (widths[LEFT], widths[CENTRE], widths[RIGHT]);
    let mut wa = widths[ABSOLUTE_CENTRE];
    let (mut start, mut src, mut vis) = ([0; ALIGNS], [0; ALIGNS], [0; ALIGNS]);

    while u64::from(wl) + u64::from(wc) + u64::from(wr) > u64::from(width) {
        if wc > 0 {
            wc -= 1;
        } else if wr > 0 {
            wr -= 1;
        } else {
            wl -= 1;
        }
    }
    wa = wa.min(width);

    start[LEFT] = 0;
    src[LEFT] = 0;
    vis[LEFT] = wl;

    start[RIGHT] = width - wr;
    src[RIGHT] = widths[RIGHT] - wr;
    vis[RIGHT] = wr;

    start[CENTRE] = wl + ((width - wr) - wl) / 2 - wc / 2;
    src[CENTRE] = widths[CENTRE] / 2 - wc / 2;
    vis[CENTRE] = wc;

    start[ABSOLUTE_CENTRE] = (width - wa) / 2;
    src[ABSOLUTE_CENTRE] = 0;
    vis[ABSOLUTE_CENTRE] = wa;

    (start, src, vis)
}

/// Fuzzy match the pattern against the text, which is drawn into a region of the given display
/// width. Returns the columns of the matched characters, or None if there is no match or the match
/// takes too long. Both are bytes up to a NUL.
pub fn fuzzy_match(pattern: &[u8], text: &[u8], width: u32) -> Option<fuzzy_result> {
    fuzzy_match_within(pattern, text, width, FUZZY_TIME_LIMIT)
}

fn fuzzy_match_within(
    pattern: &[u8],
    text: &[u8],
    width: u32,
    limit: Duration,
) -> Option<fuzzy_result> {
    let clock = fuzzy_clock::new(limit);
    let pattern = pattern.split(|&b| b == 0).next().unwrap_or_default();
    let text = text.split(|&b| b == 0).next().unwrap_or_default();

    if width == 0 {
        return None;
    }

    // An empty query matches everything, with nothing highlighted.
    if pattern.iter().all(|&b| b == b' ' || b == b'|') {
        return Some(fuzzy_result {
            columns: Vec::new(),
            score: 0,
        });
    }

    // Smart-case: fold unless the pattern has an uppercase character.
    let fold = !pattern.iter().any(u8::is_ascii_uppercase);

    // Scan the text into visible characters.
    let text = fuzzy_scan::run(text, &clock);
    if clock.stopped.get() {
        return None;
    }

    let (bestscore, best) = fuzzy_best_group(pattern, &text.chars, fold, &clock)?;
    Some(fuzzy_result {
        columns: fuzzy_columns(&text, &best, width),
        score: u32::try_from(bestscore.max(0)).unwrap_or(u32::MAX),
    })
}

/// Match each |-separated group and keep the best-scoring one: its score and the characters that
/// it matched.
fn fuzzy_best_group(
    pattern: &[u8],
    cs: &[fuzzy_char],
    fold: bool,
    clock: &fuzzy_clock,
) -> Option<(i64, Vec<bool>)> {
    let mut matched = vec![false; cs.len()];
    let mut best: Option<(i64, Vec<bool>)> = None;
    for group in pattern.split(|&b| b == b'|') {
        matched.fill(false);
        let mut groupscore = 0;
        if fuzzy_match_group(group, cs, fold, &mut groupscore, &mut matched, clock)
            && best
                .as_ref()
                .is_none_or(|(bestscore, _)| groupscore > *bestscore)
        {
            best = Some((groupscore, matched.clone()));
        }
        if clock.stopped.get() {
            return None;
        }
    }
    best
}

/// Work out the trimmed widths and start columns of each alignment, then the columns of the
/// matched characters that are in the region.
fn fuzzy_columns(text: &fuzzy_text, matched: &[bool], width: u32) -> Vec<u32> {
    let (start, src, vis) = fuzzy_layout(&text.widths, width);
    let mut columns = Vec::new();
    for fc in text
        .chars
        .iter()
        .zip(matched)
        .filter(|(_, m)| **m)
        .map(|(fc, _)| fc)
    {
        let a = fc.align;
        if fc.offset < src[a] || u64::from(fc.offset) >= u64::from(src[a]) + u64::from(vis[a]) {
            continue;
        }
        let column = start[a] + (fc.offset - src[a]);
        for j in 0..fc.width {
            if let Some(col) = column.checked_add(j).filter(|&col| col < width) {
                columns.push(col);
            }
        }
    }
    columns.sort_unstable();
    columns.dedup();
    columns
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Characters of more than one byte need a UTF-8 locale for their width.
    fn utf8_locale() {
        crate::libc::set_utf8_locale();
    }

    #[test]
    fn a_match_that_takes_too_long_is_no_match() {
        let text = vec![b'a'; 20_000];
        assert!(fuzzy_match_within(b"aa", &text, 80, Duration::from_secs(60)).is_some());
        assert_eq!(fuzzy_match_within(b"aa", &text, 80, Duration::ZERO), None);
    }

    fn result(pattern: &str, text: &str, width: u32) -> Option<fuzzy_result> {
        fuzzy_match(pattern.as_bytes(), text.as_bytes(), width)
    }

    /// The positions of the match when the text is drawn in a region as wide as the text.
    fn columns(pattern: &str, text: &str) -> Option<Vec<u32>> {
        utf8_locale();
        result(pattern, text, 100).map(|r| r.columns)
    }

    fn score(pattern: &str, text: &str) -> u32 {
        result(pattern, text, 100).unwrap().score
    }

    #[test]
    fn an_empty_pattern_matches_everything_and_marks_nothing() {
        for pattern in ["", " ", "|", " | |  "] {
            assert_eq!(columns(pattern, "abc"), Some(vec![]), "{pattern:?}");
        }
        assert_eq!(result("", "", 1).unwrap().score, 0);
    }

    #[test]
    fn no_width_matches_nothing() {
        assert_eq!(result("", "abc", 0), None);
        assert_eq!(result("a", "abc", 0), None);
    }

    #[test]
    fn a_subsequence_matches_where_it_is_shortest() {
        assert_eq!(columns("abc", "a_b_c"), Some(vec![0, 2, 4]));
        assert_eq!(columns("abc", "acb"), None);
        // The span is compacted backwards: the last a and b before the c.
        assert_eq!(columns("ab", "aab"), Some(vec![1, 2]));
        assert_eq!(columns("abc", "ab abc"), Some(vec![3, 4, 5]));
        // Several terms are all needed.
        assert_eq!(
            columns("dev bash", "dev:1 bash"),
            Some(vec![0, 1, 2, 6, 7, 8, 9])
        );
        assert_eq!(columns("dev bash", "dev:1 sh"), None);
    }

    #[test]
    fn case_is_ignored_unless_the_pattern_has_an_uppercase_letter() {
        assert_eq!(columns("abc", "ABC"), Some(vec![0, 1, 2]));
        assert_eq!(columns("ABC", "abc"), None);
        assert_eq!(columns("Abc", "Abc"), Some(vec![0, 1, 2]));
    }

    #[test]
    fn exact_prefix_and_suffix_terms() {
        assert_eq!(columns("'bash", "dev bash"), Some(vec![4, 5, 6, 7]));
        assert_eq!(columns("'bash", "b-a-s-h"), None);
        assert_eq!(columns("^dev", "dev bash"), Some(vec![0, 1, 2]));
        assert_eq!(columns("^dev", "prod dev"), None);
        assert_eq!(columns("bash$", "dev bash"), Some(vec![4, 5, 6, 7]));
        assert_eq!(columns("bash$", "bash dev"), None);
        // Both ends: the whole text.
        assert_eq!(columns("^dev$", "dev"), Some(vec![0, 1, 2]));
        assert_eq!(columns("^dev$", "dev x"), None);
        assert_eq!(columns("^dev$", "de"), None);
    }

    #[test]
    fn inverse_terms_are_exact_substrings() {
        assert_eq!(columns("!ssh", "dev bash"), Some(vec![]));
        assert_eq!(columns("!ssh", "s_s_h"), Some(vec![]));
        assert_eq!(columns("!ssh", "dev ssh"), None);
        assert_eq!(columns("!x", ""), Some(vec![]));
        assert_eq!(columns("dev !ssh", "dev bash"), Some(vec![0, 1, 2]));
        assert_eq!(columns("dev !ssh", "dev ssh"), None);
    }

    #[test]
    fn groups_are_alternatives() {
        assert_eq!(columns("prod | dev", "dev bash"), Some(vec![0, 1, 2]));
        assert_eq!(columns("prod | dev", "prod bash"), Some(vec![0, 1, 2, 3]));
        assert_eq!(columns("prod | dev", "test bash"), None);
        // The group with the better score gives the positions.
        assert_eq!(columns("a_c | 'abc", "abc"), Some(vec![0, 1, 2]));
    }

    #[test]
    fn a_term_with_only_an_operator_matches_nothing() {
        for pattern in ["'", "^", "$", "!", "!'", "!^", "^$", "!$", "x '"] {
            assert_eq!(columns(pattern, "abc"), None, "{pattern:?}");
        }
    }

    #[test]
    fn styles_take_no_columns() {
        assert_eq!(columns("dev", "#[bold]dev#[default]"), Some(vec![0, 1, 2]));
        assert_eq!(
            columns("dev", "#[fg=red,bg=blue]dev#[default]"),
            Some(vec![0, 1, 2])
        );
        assert_eq!(
            columns("dev", "#[bold]d#[default]e#[underscore]v#[default]"),
            Some(vec![0, 1, 2])
        );
        assert_eq!(
            columns("bash", "#[bold]dev#[default] bash"),
            Some(vec![4, 5, 6, 7])
        );
        // The text of a style is not text, and one that does not end stops the scan.
        assert_eq!(columns("bold", "#[bold]dev"), None);
        assert_eq!(columns("b", "a#[bold"), None);
        assert_eq!(columns("x", "#["), None);
        assert_eq!(columns("x", "#[]x"), Some(vec![0]));
    }

    #[test]
    fn escaped_hashes_are_one_character_per_pair() {
        assert_eq!(columns("b", "a##b"), Some(vec![2]));
        assert_eq!(columns("#", "a##b"), Some(vec![1]));
        // Three hashes before a bracket: one #, then a style.
        assert_eq!(columns("b", "a###[bold]b"), Some(vec![2]));
        // Four: two #, then a literal [.
        assert_eq!(columns("b", "a####[bold]b"), Some(vec![4]));
        // An odd run not before a bracket is rounded up.
        assert_eq!(columns("b", "###b"), Some(vec![2]));
        assert_eq!(columns("b", "#"), None);
    }

    #[test]
    fn utf8_is_exact_and_wide_characters_take_two_columns() {
        assert_eq!(columns("é", "café"), Some(vec![3]));
        assert_eq!(columns("é", "É"), None);
        assert_eq!(columns("éx", "éx"), Some(vec![0, 1]));
        assert_eq!(columns("界", "a界b"), Some(vec![1, 2]));
        assert_eq!(columns("b", "a界b"), Some(vec![3]));
    }

    #[test]
    fn bytes_that_are_not_utf8_are_dropped_from_the_text() {
        utf8_locale();
        let r = |pattern: &[u8], text: &[u8]| fuzzy_match(pattern, text, 20).map(|r| r.columns);
        assert_eq!(r(b"ab", b"a\xffb"), Some(vec![0, 1]));
        assert_eq!(r(b"ab", b"a\xc3b"), Some(vec![0, 1]));
        assert_eq!(r(b"ab", b"a\xe4\xb8b"), Some(vec![0, 1]));
        assert_eq!(r(b"ab", b"a\x01\x7fb"), Some(vec![0, 1]));
        assert_eq!(r(b"b", b"\xf0\x9f"), None);
        // The bytes of a pattern that are not UTF-8 are characters that are in no text.
        assert_eq!(r(b"a\xffb", b"ab"), None);
        assert_eq!(r(b"!a\xffb", b"ab"), Some(vec![]));
        assert_eq!(r(b"\xe4\xb8", b"x"), None);
    }

    #[test]
    fn a_nul_ends_the_text_and_the_pattern() {
        assert_eq!(
            fuzzy_match(b"a\0b", b"ab", 5).map(|r| r.columns),
            Some(vec![0])
        );
        assert_eq!(fuzzy_match(b"b", b"a\0b", 5), None);
    }

    #[test]
    fn long_patterns_and_texts_are_handled() {
        let long = "a".repeat(8000);
        assert_eq!(result(&long, "abc", 100), None);
        assert!(result(&format!("!{long}"), "abc", 100).is_some());
        assert!(result(&long, &long, 100).is_some());
        assert!(result(&format!("^{long}$"), &long, 100).is_some());
        assert!(result(&format!("'{long}"), &format!("b{long}"), 8001).is_some());
        // A text wider than the region marks only the columns that are in it.
        let r = result("a", &long, 5).unwrap();
        assert_eq!(r.columns, vec![0]);
        // A long text with every character wanted.
        let r = result(&long, &long, 8000).unwrap();
        assert_eq!(r.columns.len(), 8000);
        // Many terms, many groups, many styles.
        assert!(result(&"a ".repeat(4000), "a", 5).is_some());
        assert!(result(&"x | ".repeat(2000), "x", 5).is_some());
        assert!(result("a", &"#[bold]".repeat(2000), 5).is_none());
        assert!(result("a", &"#[align=right]a".repeat(2000), 5).is_some());
        assert!(result(&"é".repeat(3000), &"é".repeat(100), 100).is_none());
    }

    #[test]
    fn aligned_text_is_placed_as_format_draw_places_it() {
        utf8_locale();
        let at = |pattern, text| result(pattern, text, 10).map(|r| r.columns);
        // Left, then right: the right text ends at the last column.
        assert_eq!(at("a", "a#[align=right]bcd"), Some(vec![0]));
        assert_eq!(at("d", "a#[align=right]bcd"), Some(vec![9]));
        assert_eq!(at("b", "a#[align=right]bcd"), Some(vec![7]));
        // Centre text is centred in what is left.
        assert_eq!(at("b", "#[align=centre]b"), Some(vec![5]));
        assert_eq!(at("b", "#[align=absolute-centre]b"), Some(vec![4]));
        // The text is cut if it is too wide: the centre goes first, then the right.
        assert_eq!(
            result("b", "ab#[align=right]cde#[align=centre]fgh", 5)
                .unwrap()
                .columns,
            vec![1]
        );
        assert_eq!(at("e", "abcdefghijkl"), Some(vec![4]));
        assert_eq!(at("j", "abcdefghijkl"), Some(vec![9]));
        // A match that is cut off is still a match, with nothing to mark.
        assert_eq!(at("k", "abcdefghijkl"), Some(vec![]));
        assert_eq!(
            result("e", "abcde#[align=right]fgh", 5).unwrap().columns,
            vec![4]
        );
        assert_eq!(
            result("g", "abcde#[align=right]fgh", 5).unwrap().columns,
            vec![]
        );
    }

    #[test]
    fn scores_rank_better_matches_higher() {
        // Exact (' ^ $) matches have the bonus of 1000 or more; a fuzzy one does not.
        assert_eq!(score("abc", "abc"), 24);
        assert_eq!(score("abc", "a_b_c"), 26);
        assert_eq!(score("^abc", "abcd"), 1230);
        assert_eq!(score("'abc", "abcd"), 1029);
        assert_eq!(score("abc$", "xabc"), 1018 + 100 - 1);
        assert!(score("'abc", "abcd") > score("abc", "abcd"));
        // A match at the start beats one in the middle, and one after a boundary beats one inside
        // a word.
        assert!(score("abc", "abcx") > score("abc", "xabc"));
        assert!(score("abc", "x abc") > score("abc", "xxabc"));
        // The leading penalty stops at 10; a gap costs one for each cell.
        assert_eq!(score("a", "xxxxxxxxxxxxxa"), 0);
        assert_eq!(score("a", &format!("{}a", "x".repeat(30))), 0);
        assert!(score("ab", "ab") > score("ab", "a_b") - 8 + 1);
        // The terms are added up (12 at the start, -10 far in), and a score is never negative.
        assert_eq!(score("a z", &format!("a{}z", "x".repeat(300))), 2);
        assert_eq!(score("z", &format!("a{}z", "x".repeat(300))), 0);
        assert_eq!(result("a", "", 5), None);
    }

    #[test]
    fn terms_are_added_up() {
        assert_eq!(score("^a b$", "ab"), score("^a", "ab") + score("b$", "ab"));
    }
}
