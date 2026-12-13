// Copyright (c) 2017 Nicholas Marriott <nicholas.marriott@gmail.com>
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
#![deny(unsafe_code)]
#![deny(clippy::undocumented_unsafe_blocks)]

//! The editor of a mode: a safe form of `spawn_editor` for a mode that edits some text and gets
//! the new text in a closure, in place of a function and a raw data pointer.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use crate::*;

/// What a mode does when its editor has ended: it gets the new text, or none if the editor failed.
type EditDone = Box<dyn FnOnce(Option<Vec<u8>>)>;

/// What the editor and the mode share: the state of the editor and the closure, until one of them
/// ends the edit (the editor calls the closure, or the mode cancels the edit).
struct EditShared {
    /// The state of the editor, until its function is called or the edit is cancelled.
    state: Cell<Option<NonNull<spawn_editor_state>>>,
    done: RefCell<Option<EditDone>>,
}

/// An editor that is open for a mode. The editor runs in a pane, and the mode keeps this until the
/// closure has run or it cancels the edit. A copy is another handle of the same editor.
#[derive(Clone)]
pub struct ModeEditor {
    shared: Rc<EditShared>,
}

/// The function of `spawn_editor` for a `ModeEditor`: it runs the closure with the new text.
///
/// # Safety
/// `arg` is the pointer of an `Rc<EditShared>` that `ModeEditor::start` made with `Rc::into_raw`
/// and has not given back. `buf` is null or a malloc buffer of `len` bytes, which this function
/// frees.
#[expect(
    unsafe_code,
    reason = "spawn_editor calls this function with a malloc buffer and the raw pointer of the Rc"
)]
unsafe fn mode_editor_done(buf: *mut u8, len: usize, arg: *mut c_void) {
    // SAFETY: as the caller says. The count that `start` gave to the editor comes back here.
    let shared = unsafe { Rc::from_raw(arg.cast::<EditShared>()) };
    shared.state.set(None);

    let text = if buf.is_null() {
        None
    } else {
        // SAFETY: the buffer has `len` bytes, as the caller says.
        let text = (len != 0).then(|| unsafe { std::slice::from_raw_parts(buf, len) }.to_vec());
        // SAFETY: the buffer is a malloc buffer that the function owns.
        unsafe { free_(buf) };
        Some(text.unwrap_or_default())
    };
    // The closure runs outside the cell: it can start another edit.
    let done = shared.done.borrow_mut().take();
    if let Some(done) = done {
        done(text);
    }
}

impl ModeEditor {
    /// Open an editor on a text in a pane of the client's session. `done` runs when the editor has
    /// ended. It is none if the editor cannot start (no client, a modal window, no editor option, a
    /// file that cannot be made).
    #[expect(
        unsafe_code,
        reason = "spawn_editor takes a client pointer and a function with the raw pointer of the Rc"
    )]
    pub fn start(
        client: Option<ClientId>,
        text: &[u8],
        done: impl FnOnce(Option<Vec<u8>>) + 'static,
    ) -> Option<Self> {
        let shared = Rc::new(EditShared {
            state: Cell::new(None),
            done: RefCell::new(Some(Box::new(done))),
        });
        let arg = Rc::into_raw(Rc::clone(&shared));
        let c = client.map_or(null_mut(), client_ptr_any);
        // SAFETY: `c` is null or a client of the table, and the function is valid for `arg`.
        let state = unsafe { spawn_editor(c, text, Some(mode_editor_done), arg.cast_mut().cast()) };
        let Some(state) = NonNull::new(state) else {
            // The editor did not start: the function is never called, so the count of `arg` is
            // given back here and the closure is not run.
            // SAFETY: `arg` was made by `into_raw` above and nothing has used it.
            drop(unsafe { Rc::from_raw(arg) });
            return None;
        };
        shared.state.set(Some(state));
        Some(Self { shared })
    }

    /// The edit is not wanted any more: the editor goes on in its pane, but the closure does not
    /// run. This does nothing if the editor has ended.
    #[expect(
        unsafe_code,
        reason = "the state of the editor is a raw pointer, and the count of the Rc is given back"
    )]
    pub fn cancel(self) {
        let Some(state) = self.shared.state.take() else {
            return;
        };
        // SAFETY: the editor has not ended (its function takes the state), so the state is valid.
        unsafe { spawn_cancel_editor(state.as_ptr()) };
        self.shared.done.borrow_mut().take();
        // SAFETY: the count of the editor has not come back (its function was not called), and the
        // editor does not use it after a cancel.
        drop(unsafe { Rc::from_raw(Rc::as_ptr(&self.shared)) });
    }

    /// While the editor is open, say so in the middle of the screen of the mode of a pane.
    #[expect(
        unsafe_code,
        reason = "the draw takes a pane pointer and the raw state of the editor"
    )]
    pub fn draw_waiting(&self, pane: PaneId) {
        let wp = pane_ptr_any(pane);
        if wp.is_null() {
            return;
        }
        if let Some(state) = self.shared.state.get() {
            // SAFETY: the pane is in the table, and the editor has not ended, so its state is
            // valid.
            unsafe { spawn_editor_draw_waiting(wp, state.as_ptr()) };
        }
    }
}
