// Copyright (c) 2008 Tiago Cunha <me@tiagocunha.org>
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
#![deny(clippy::undocumented_unsafe_blocks)]

use std::cell::RefCell;
use std::rc::Rc;

use crate::libc::{EINVAL, ENOENT, ENOMEM, GLOB_NOMATCH, GLOB_NOSPACE, glob, glob_t, globfree};
use crate::server_state::{ClientId, Held};
use crate::*;

const CMD_SOURCE_FILE_DEPTH_LIMIT: u32 = 50;
static CMD_SOURCE_FILE_DEPTH: AtomicU32 = AtomicU32::new(0);

pub static CMD_SOURCE_FILE_ENTRY: cmd_entry = cmd_entry {
    name: "source-file",
    alias: Some("source"),

    args: args_parse::new("t:Fnqv", 1, -1, None),
    usage: "[-Fnqv] [-t target-pane] path ...",

    target: cmd_entry_flag::new(
        b't',
        cmd_find_type::CMD_FIND_PANE,
        cmd_find_flags::CMD_FIND_CANFAIL,
    ),

    flags: cmd_flag::empty(),
    exec: CmdExec::Safe(cmd_source_file_exec),
    source: cmd_entry_flag::zeroed(),
};

/// What source-file keeps while it reads its files, one after the other.
struct SourceFile {
    item: CmdqItemId,
    /// The client of the item: the command holds a reference to it until it is done.
    client: Option<Held<ClientId>>,
    flags: cmd_parse_input_flags,
    /// The last item that the files queued so far: the next file goes after it.
    after: CmdqItemId,
    retval: cmd_retval,
    current: usize,
    files: Vec<Vec<u8>>,
}

type SourceFileRef = Rc<RefCell<SourceFile>>;

impl SourceFile {
    fn client_id(&self) -> Option<ClientId> {
        self.client.as_ref().map(Held::id)
    }
}

fn cmd_source_file_complete_cb(data: SourceFileRef, item: CmdqItemId) -> cmd_retval {
    let client = data.borrow().client_id();
    match client {
        None => {
            let depth = CMD_SOURCE_FILE_DEPTH.fetch_sub(1, atomic::Ordering::Relaxed);
            log_debug!(
                "cmd_source_file_complete_cb: depth now {}",
                depth.wrapping_sub(1)
            );
        }
        Some(c) => {
            let depth = with_state(|st| {
                st.clients.with_mut_any(c, |c| {
                    c.source_file_depth = c.source_file_depth.saturating_sub(1);
                    c.source_file_depth
                })
            });
            log_debug!(
                "cmd_source_file_complete_cb: depth now {}",
                depth.unwrap_or(0)
            );
        }
    }

    cfg_print_causes(item);
    // The data and the reference to the client go here.
    drop(data);
    cmd_retval::CMD_RETURN_NORMAL
}

/// Queue the item that ends the command, after the commands of the files.
fn cmd_source_file_complete(data: &SourceFileRef) {
    if !CFG_FINISHED.load(atomic::Ordering::Acquire) {
        return;
    }

    let (c, retval, after) = {
        let d = data.borrow();
        (d.client_id(), d.retval, d.after)
    };
    if retval == cmd_retval::CMD_RETURN_ERROR
        && let Some(c) = c
    {
        with_state(|st| {
            st.clients.with_mut_any(c, |c| {
                if c.session.is_null() {
                    c.retval = 1;
                }
            })
        });
    }
    let data = Rc::clone(data);
    let new_item = cmdq_new_callback("cmd_source_file_complete_cb", move |item| {
        cmd_source_file_complete_cb(data, item)
    });
    cmdq_insert_after_id(after, new_item);
}

/// The handler of a file: it gets the end of the file, and goes on with the next file.
fn cmd_source_file_handler(data: SourceFileRef) -> FileHandler {
    Box::new(move |event| {
        if let FileEvent::Done(call) = event {
            cmd_source_file_done(&data, call);
        }
    })
}

fn cmd_source_file_done(data: &SourceFileRef, call: FileCall<'_>) {
    let (item, c, after, flags) = {
        let d = data.borrow();
        (d.item, d.client_id(), d.after, d.flags)
    };

    if call.error != 0 {
        cmdq_error_id!(item, "{}: {}", strerror_text(call.error), _b(call.path));
    } else if !call.buffer.is_empty() {
        // The name of the file is a text with its bad bytes replaced (as it always was).
        let path = String::from_utf8_lossy(call.path);
        let target = cmdq_get_target_id(item);
        match load_cfg_from_buffer(
            call.buffer.data(),
            path.as_bytes(),
            c,
            Some(after),
            Some(&target),
            flags,
        ) {
            Err(_) => data.borrow_mut().retval = cmd_retval::CMD_RETURN_ERROR,
            Ok(Some(new_item)) => data.borrow_mut().after = new_item,
            Ok(None) => {}
        }
    }

    let next = {
        let mut d = data.borrow_mut();
        d.current += 1;
        d.files.get(d.current).cloned()
    };
    match next {
        Some(path) => {
            file_read_path(c, &path, Some(cmd_source_file_handler(Rc::clone(data))));
        }
        None => {
            cmd_source_file_complete(data);
            cmdq_continue_id(item);
        }
    }
}

/// Put a backslash before each byte of the path that a glob would read as a pattern.
fn cmd_source_file_quote_for_glob(path: &[u8]) -> Vec<u8> {
    let mut quoted = Vec::with_capacity(path.len() * 2);
    for &c in until_nul(path) {
        if c < 128 && !c.is_ascii_alphanumeric() && c != b'/' {
            quoted.push(b'\\');
        }
        quoted.push(c);
    }
    quoted
}

/// The paths that match a glob pattern, in the order that `glob` gives them. The error is the
/// result of `glob`.
fn cmd_source_file_glob(pattern: &[u8]) -> Result<Vec<Vec<u8>>, c_int> {
    // The bytes after a NUL are not a part of the pattern (C reads a string).
    let pattern = CString::new(until_nul(pattern)).unwrap_or_default();
    let mut g = MaybeUninit::<glob_t>::uninit();

    // SAFETY: `pattern` is a NUL-terminated string that lives for the call. `glob` fills `g` when
    // it gives 0, and `globfree` is called on it in every case (as the C code does): the paths
    // are NUL-terminated strings that are valid until then, and `gl_pathc` of them are in
    // `gl_pathv`.
    unsafe {
        let result = glob(pattern.as_ptr().cast(), 0, None, g.as_mut_ptr());
        if result != 0 {
            globfree(g.as_mut_ptr());
            return Err(result);
        }
        let paths = (0..(*g.as_ptr()).gl_pathc)
            .map(|j| {
                CStr::from_ptr((*(*g.as_ptr()).gl_pathv.add(j)).cast())
                    .to_bytes()
                    .to_vec()
            })
            .collect();
        globfree(g.as_mut_ptr());
        Ok(paths)
    }
}

fn cmd_source_file_exec(self_: &cmd, item: CmdqItemId) -> cmd_retval {
    let __func__ = "cmd_source_file_exec";

    let args = &self_.args;
    let c = cmdq_get_client_id(item);
    let mut retval = cmd_retval::CMD_RETURN_NORMAL;

    match c {
        None => {
            if CMD_SOURCE_FILE_DEPTH.load(atomic::Ordering::Relaxed) >= CMD_SOURCE_FILE_DEPTH_LIMIT
            {
                cmdq_error_id!(item, "too many nested files");
                return cmd_retval::CMD_RETURN_ERROR;
            }
            let depth = CMD_SOURCE_FILE_DEPTH.fetch_add(1, atomic::Ordering::Relaxed) + 1;
            log_debug!("{}: depth now {}", __func__, depth);
        }
        Some(c) => {
            let depth = with_state(|st| {
                st.clients.with_mut_any(c, |c| {
                    if c.source_file_depth >= CMD_SOURCE_FILE_DEPTH_LIMIT {
                        return None;
                    }
                    c.source_file_depth += 1;
                    Some(c.source_file_depth)
                })
            })
            .flatten();
            let Some(depth) = depth else {
                cmdq_error_id!(item, "too many nested files");
                return cmd_retval::CMD_RETURN_ERROR;
            };
            log_debug!("{}: depth now {}", __func__, depth);
        }
    }

    let mut flags = cmd_parse_input_flags::empty();
    if args.has(b'q') {
        flags |= cmd_parse_input_flags::CMD_PARSE_QUIET;
    }
    if args.has(b'n') {
        flags |= cmd_parse_input_flags::CMD_PARSE_PARSEONLY;
    }
    let control = c
        .and_then(client_flags_and_session)
        .is_some_and(|(flags, _)| flags.intersects(client_flag::CONTROL));
    if !control
        && (args.has(b'v')
            || self_
                .parse_flags
                .intersects(cmd_parse_input_flags::CMD_PARSE_VERBOSE))
    {
        flags |= cmd_parse_input_flags::CMD_PARSE_VERBOSE;
    }

    let cwd = cmd_source_file_quote_for_glob(&file_cwd_id(c));

    let mut files: Vec<Vec<u8>> = Vec::new();
    for i in 0..args.count() {
        let mut path = args
            .string(i)
            .map_or_else(Vec::new, |s| s.to_bytes().to_vec());
        if args.has(b'F') {
            path = until_nul(&FormatTree::from_target(item).expand(&path)).to_vec();
        }
        if path == b"-" {
            log_debug!("cmd_source_file_add: -");
            files.push(path);
            continue;
        }

        // The pattern is made of text (a path that is not valid UTF-8 does not match).
        let pattern = if path.first() == Some(&b'/') {
            path.clone()
        } else {
            format!("{}/{}", _b(&cwd), _b(&path)).into_bytes()
        };
        log_debug!("{}: {}", __func__, _b(&pattern));

        match cmd_source_file_glob(&pattern) {
            Err(result) => {
                if result != GLOB_NOMATCH
                    || !flags.intersects(cmd_parse_input_flags::CMD_PARSE_QUIET)
                {
                    let error = if result == GLOB_NOMATCH {
                        ENOENT
                    } else if result == GLOB_NOSPACE {
                        ENOMEM
                    } else {
                        EINVAL
                    };
                    cmdq_error_id!(item, "{}: {}", strerror_text(error), _b(&path));
                    retval = cmd_retval::CMD_RETURN_ERROR;
                }
            }
            Ok(paths) => {
                for found in paths {
                    log_debug!("cmd_source_file_add: {}", _b(&found));
                    files.push(found);
                }
            }
        }
    }

    let first = files.first().cloned();
    let data = Rc::new(RefCell::new(SourceFile {
        item,
        client: c.map(|c| Held::new(c, "cmd_source_file_exec")),
        flags,
        after: item,
        retval,
        current: 0,
        files,
    }));

    if let Some(first) = first {
        file_read_path(c, &first, Some(cmd_source_file_handler(data)));
        retval = cmd_retval::CMD_RETURN_WAIT;
    } else {
        cmd_source_file_complete(&data);
    }
    retval
}
