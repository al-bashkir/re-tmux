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
use std::cell::RefCell;
use std::io::{BufRead, Write};
use std::os::unix::ffi::OsStrExt;
use std::path::PathBuf;

use crate::options_::*;
use crate::*;

const NTYPES: usize = PROMPT_NTYPES as usize;

// The history is a list of lines for each type, oldest first. A line is a C string in C: it ends
// at the first NUL, so no line holds one.
thread_local! {
    static PROMPT_HISTORY: RefCell<[Vec<Vec<u8>>; NTYPES]> = const { RefCell::new([Vec::new(), Vec::new()]) };
}

/// The index of the list of a type, or None for a type that is not one.
fn slot(type_: prompt_type) -> Option<usize> {
    let i = type_ as usize;
    (i < NTYPES).then_some(i)
}

fn cut_nul(line: &[u8]) -> &[u8] {
    line.split(|&b| b == 0).next().unwrap_or_default()
}

/// The history file for the value of the history-file option: an absolute path, or one in the
/// home directory ("~/"). Nothing for any other value.
fn history_path(setting: &[u8], home: Option<&[u8]>) -> Option<PathBuf> {
    let path = if setting.starts_with(b"/") {
        setting.to_vec()
    } else if let (true, Some(home)) = (setting.starts_with(b"~/"), home) {
        [home, &setting[1..]].concat()
    } else {
        return None;
    };
    Some(PathBuf::from(std::ffi::OsStr::from_bytes(&path)))
}

/// Find the history file to load/save from/to.
fn prompt_find_history_file() -> Option<PathBuf> {
    // SAFETY: the options are read in the server thread only.
    let setting = unsafe { options_get_string_(GLOBAL_OPTIONS, "history-file") };
    // SAFETY: an option string is a valid C string.
    let setting = unsafe { std::ffi::CStr::from_ptr(setting.cast()) }.to_bytes();
    history_path(setting, find_home().map(std::ffi::CStr::to_bytes))
}

/// Add loaded history item to the appropriate list.
fn prompt_add_typed_history(line: &[u8], hlimit: usize) {
    let line = cut_nul(line);
    if let Some(colon) = line.iter().position(|&b| b == b':')
        && let Ok(typestr) = std::str::from_utf8(&line[..colon])
    {
        let type_ = prompt_type(typestr);
        if type_ != prompt_type::PROMPT_TYPE_INVALID {
            add_to(&line[colon + 1..], type_, hlimit);
            return;
        }
    }
    // Invalid types are not expected, but this provides backward compatibility with old history
    // files.
    add_to(line, prompt_type::PROMPT_TYPE_COMMAND, hlimit);
}

/// Add the lines of a history file.
fn load_from(mut reader: impl BufRead, hlimit: usize) {
    let mut line = Vec::new();
    loop {
        line.clear();
        // Bytes, as getline: a line that is not UTF-8 is a line like any other.
        match reader.read_until(b'\n', &mut line) {
            Ok(0) | Err(_) => break,
            Ok(_) => {
                if line.last() == Some(&b'\n') {
                    line.pop();
                }
                prompt_add_typed_history(&line, hlimit);
            }
        }
    }
}

/// Load prompt history from file.
pub fn prompt_load_history() {
    let Some(history_file) = prompt_find_history_file() else {
        return;
    };
    log_debug!("loading history from {}", history_file.display());

    match std::fs::File::open(&history_file) {
        Ok(file) => load_from(std::io::BufReader::new(file), history_limit()),
        Err(e) => log_debug!("{}: {}", history_file.display(), e),
    }
}

/// Write the history, a line of "type:text" for each.
fn save_to(mut out: impl Write) -> std::io::Result<()> {
    PROMPT_HISTORY.with_borrow(|history| {
        for (i, list) in history.iter().enumerate() {
            let Ok(type_) = prompt_type::try_from(i as u32) else {
                continue;
            };
            for line in list {
                out.write_all(prompt_type_string(type_).as_bytes())?;
                out.write_all(b":")?;
                out.write_all(line)?;
                out.write_all(b"\n")?;
            }
        }
        out.flush()
    })
}

/// Save prompt history to file.
pub fn prompt_save_history() {
    let Some(history_file) = prompt_find_history_file() else {
        return;
    };
    log_debug!("saving history to {}", history_file.display());

    // The mode comes from the umask, as fopen "w".
    match std::fs::File::create(&history_file) {
        Ok(file) => _ = save_to(std::io::BufWriter::new(file)),
        Err(e) => log_debug!("{}: {}", history_file.display(), e),
    }
}

/// The line that is `idx` back from the end, if any. The index is from 0 (nothing) to the size of
/// the list.
fn up(list: &[Vec<u8>], idx: &mut u32) -> Option<Vec<u8>> {
    // The history can shrink under a prompt that is walking in it: C reads before the list.
    *idx = (*idx).min(list.len() as u32);
    if list.is_empty() || *idx as usize == list.len() {
        return None;
    }
    *idx += 1;
    Some(list[list.len() - *idx as usize].clone())
}

fn down(list: &[Vec<u8>], idx: &mut u32) -> Vec<u8> {
    *idx = (*idx).min(list.len() as u32);
    if list.is_empty() || *idx == 0 {
        return Vec::new();
    }
    *idx -= 1;
    if *idx == 0 {
        return Vec::new();
    }
    list[list.len() - *idx as usize].clone()
}

/// Get previous line from the history. The line is at most as long as the first NUL.
pub fn prompt_up_history(idx: &mut [u32; NTYPES], type_: prompt_type) -> Option<Vec<u8>> {
    let i = slot(type_)?;
    PROMPT_HISTORY.with_borrow(|history| up(&history[i], &mut idx[i]))
}

/// Get next line from the history.
pub fn prompt_down_history(idx: &mut [u32; NTYPES], type_: prompt_type) -> Vec<u8> {
    let Some(i) = slot(type_) else {
        return Vec::new();
    };
    PROMPT_HISTORY.with_borrow(|history| down(&history[i], &mut idx[i]))
}

/// Add a line to a list; `hlimit` is the value of prompt-history-limit.
fn add(list: &mut Vec<Vec<u8>>, line: &[u8], hlimit: usize) {
    let oldsize = list.len();
    let new = !list.last().is_some_and(|last| last == line);

    if hlimit > oldsize {
        if !new {
            return;
        }
    } else {
        let freecount = (oldsize + usize::from(new) - hlimit).min(oldsize);
        if freecount == 0 {
            return;
        }
        list.drain(..freecount);
    }
    if new && hlimit > 0 {
        list.push(line.to_vec());
    }
}

fn history_limit() -> usize {
    // SAFETY: the options are read in the server thread only.
    let hlimit = unsafe { options_get_number_(GLOBAL_OPTIONS, "prompt-history-limit") };
    usize::try_from(hlimit).unwrap_or(0)
}

pub(crate) fn add_to(line: &[u8], type_: prompt_type, hlimit: usize) {
    if let Some(i) = slot(type_) {
        PROMPT_HISTORY.with_borrow_mut(|history| add(&mut history[i], cut_nul(line), hlimit));
    }
}

/// Add line to the history.
pub fn prompt_add_history(line: &[u8], type_: prompt_type) {
    add_to(line, type_, history_limit());
}

/// Get history size.
pub fn prompt_history_size(type_: prompt_type) -> u32 {
    let Some(i) = slot(type_) else {
        return 0;
    };
    PROMPT_HISTORY.with_borrow(|history| history[i].len() as u32)
}

/// Get history entry.
pub fn prompt_history_get(type_: prompt_type, idx: u32) -> Option<Vec<u8>> {
    let i = slot(type_)?;
    PROMPT_HISTORY.with_borrow(|history| history[i].get(idx as usize).cloned())
}

/// Clear prompt history.
pub fn prompt_history_clear(type_: prompt_type) {
    if let Some(i) = slot(type_) {
        PROMPT_HISTORY.with_borrow_mut(|history| history[i] = Vec::new());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lines(list: &[&str]) -> Vec<Vec<u8>> {
        list.iter().map(|s| s.as_bytes().to_vec()).collect()
    }

    fn texts(list: &[Vec<u8>]) -> Vec<String> {
        list.iter()
            .map(|l| String::from_utf8_lossy(l).into_owned())
            .collect()
    }

    #[test]
    fn add_appends_and_skips_a_repeat_of_the_last_line() {
        let mut list = Vec::new();
        add(&mut list, b"a", 100);
        add(&mut list, b"b", 100);
        add(&mut list, b"b", 100);
        add(&mut list, b"a", 100);
        assert_eq!(texts(&list), ["a", "b", "a"]);
    }

    #[test]
    fn add_drops_the_oldest_lines_at_the_limit() {
        let mut list = Vec::new();
        for l in ["a", "b", "c", "d"] {
            add(&mut list, l.as_bytes(), 3);
        }
        assert_eq!(texts(&list), ["b", "c", "d"]);
        // A repeat at the limit changes nothing.
        add(&mut list, b"d", 3);
        assert_eq!(texts(&list), ["b", "c", "d"]);
    }

    #[test]
    fn add_cuts_a_list_that_is_over_a_lowered_limit() {
        let mut list = lines(&["a", "b", "c", "d"]);
        add(&mut list, b"e", 2);
        assert_eq!(texts(&list), ["d", "e"]);
        let mut list = lines(&["a", "b", "c", "d"]);
        add(&mut list, b"d", 2);
        assert_eq!(texts(&list), ["c", "d"]);
    }

    #[test]
    fn add_with_limit_zero_keeps_nothing() {
        let mut list = lines(&["a", "b"]);
        add(&mut list, b"c", 0);
        assert!(list.is_empty());
        add(&mut list, b"c", 0);
        assert!(list.is_empty());
    }

    #[test]
    fn up_and_down_walk_the_list_and_stop_at_the_ends() {
        let list = lines(&["a", "b", "c"]);
        let mut idx = 0;
        assert_eq!(up(&list, &mut idx).unwrap(), b"c");
        assert_eq!(up(&list, &mut idx).unwrap(), b"b");
        assert_eq!(up(&list, &mut idx).unwrap(), b"a");
        assert_eq!(up(&list, &mut idx), None);
        assert_eq!(idx, 3);
        assert_eq!(down(&list, &mut idx), b"b");
        assert_eq!(down(&list, &mut idx), b"c");
        assert_eq!(down(&list, &mut idx), b"");
        assert_eq!(down(&list, &mut idx), b"");
        assert_eq!(idx, 0);
    }

    #[test]
    fn up_and_down_of_an_empty_list() {
        let mut idx = 5;
        assert_eq!(up(&[], &mut idx), None);
        assert_eq!(down(&[], &mut idx), b"");
        assert_eq!(idx, 0);
    }

    #[test]
    fn up_and_down_after_the_list_has_shrunk() {
        let list = lines(&["x"]);
        let mut idx = 3;
        assert_eq!(up(&list, &mut idx), None);
        assert_eq!(idx, 1);
        let mut idx = 3;
        assert_eq!(down(&list, &mut idx), b"");
        assert_eq!(idx, 0);
    }

    #[test]
    fn the_history_of_a_type_is_kept_apart() {
        add_to(b"cmd", prompt_type::PROMPT_TYPE_COMMAND, 100);
        add_to(b"se\xffarch", prompt_type::PROMPT_TYPE_SEARCH, 100);
        add_to(b"x", prompt_type::PROMPT_TYPE_INVALID, 100);
        assert_eq!(prompt_history_size(prompt_type::PROMPT_TYPE_COMMAND), 1);
        assert_eq!(
            prompt_history_get(prompt_type::PROMPT_TYPE_SEARCH, 0).unwrap(),
            b"se\xffarch"
        );
        assert_eq!(prompt_history_get(prompt_type::PROMPT_TYPE_SEARCH, 1), None);
        assert_eq!(prompt_history_size(prompt_type::PROMPT_TYPE_INVALID), 0);
        let mut idx = [0; NTYPES];
        assert_eq!(
            prompt_up_history(&mut idx, prompt_type::PROMPT_TYPE_COMMAND).unwrap(),
            b"cmd"
        );
        assert_eq!(
            prompt_up_history(&mut idx, prompt_type::PROMPT_TYPE_INVALID),
            None
        );
        prompt_history_clear(prompt_type::PROMPT_TYPE_COMMAND);
        assert_eq!(prompt_history_size(prompt_type::PROMPT_TYPE_COMMAND), 0);
        assert_eq!(prompt_history_size(prompt_type::PROMPT_TYPE_SEARCH), 1);
    }

    #[test]
    fn the_history_file_is_an_absolute_path_or_in_the_home_directory() {
        let path =
            |s: &[u8], h: Option<&[u8]>| history_path(s, h).map(std::path::PathBuf::into_os_string);
        assert_eq!(path(b"/a/b", None).unwrap(), "/a/b");
        assert_eq!(path(b"~/h", Some(b"/home/u")).unwrap(), "/home/u/h");
        assert_eq!(path(b"~/h", None), None);
        for s in [&b""[..], b"h", b"~", b"~x", b"./h"] {
            assert_eq!(path(s, Some(b"/home/u")), None, "{s:?}");
        }
        // The bytes of a path are kept.
        assert_eq!(
            history_path(b"/\xff", None).unwrap().as_os_str().as_bytes(),
            b"/\xff"
        );
    }

    #[test]
    fn a_file_is_read_and_written_as_bytes() {
        let file: &[u8] = b"command:one\r\nsearch:two\nbare\n\xff\xfe:x\nlast";
        load_from(file, 100);
        let get = |t, i| prompt_history_get(t, i).unwrap();
        // The carriage return is part of the line, as with getline.
        assert_eq!(get(prompt_type::PROMPT_TYPE_COMMAND, 0), b"one\r");
        assert_eq!(get(prompt_type::PROMPT_TYPE_SEARCH, 0), b"two");
        assert_eq!(get(prompt_type::PROMPT_TYPE_COMMAND, 1), b"bare");
        assert_eq!(get(prompt_type::PROMPT_TYPE_COMMAND, 2), b"\xff\xfe:x");
        // A last line with no newline is a line too.
        assert_eq!(get(prompt_type::PROMPT_TYPE_COMMAND, 3), b"last");

        let mut out = Vec::new();
        save_to(&mut out).unwrap();
        assert_eq!(
            out,
            b"command:one\r\ncommand:bare\ncommand:\xff\xfe:x\ncommand:last\nsearch:two\n"
        );
    }

    #[test]
    fn a_typed_line_goes_to_its_type() {
        prompt_add_typed_history(b"search:abc", 100);
        prompt_add_typed_history(b"command:ls", 100);
        // Types that are not known (the old history files) keep the whole line.
        prompt_add_typed_history(b"target:x", 100);
        prompt_add_typed_history(b"plain", 100);
        prompt_add_typed_history(b"a\0b", 100);
        prompt_add_typed_history(b"\xff:b", 100);
        let get = |t, i| prompt_history_get(t, i).unwrap();
        assert_eq!(get(prompt_type::PROMPT_TYPE_SEARCH, 0), b"abc");
        assert_eq!(get(prompt_type::PROMPT_TYPE_COMMAND, 0), b"ls");
        assert_eq!(get(prompt_type::PROMPT_TYPE_COMMAND, 1), b"target:x");
        assert_eq!(get(prompt_type::PROMPT_TYPE_COMMAND, 2), b"plain");
        assert_eq!(get(prompt_type::PROMPT_TYPE_COMMAND, 3), b"a");
        assert_eq!(get(prompt_type::PROMPT_TYPE_COMMAND, 4), b"\xff:b");
    }
}
