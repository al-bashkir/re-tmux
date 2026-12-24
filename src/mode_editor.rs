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

//! The editor of a mode: a form of `spawn_editor` for a mode that edits some text and gets the new
//! text in a closure. The editor runs in a pane of its own, and the state of the edit is in that
//! pane: the mode keeps the ID of the pane.
#![forbid(unsafe_code)]

use crate::*;

/// An editor that is open for a mode. The editor runs in a pane, and the mode keeps this until the
/// closure has run or it cancels the edit. A copy is another handle of the same editor.
#[derive(Clone)]
pub struct ModeEditor {
    /// The pane that the editor runs in.
    pane: PaneId,
}

impl ModeEditor {
    /// Open an editor on a text in a pane of the client's session. `done` runs when the editor has
    /// ended. It is none if the editor cannot start (no client, a modal window, no editor option, a
    /// file that cannot be made).
    pub fn start(
        client: Option<ClientId>,
        text: &[u8],
        done: impl FnOnce(Option<Vec<u8>>) + 'static,
    ) -> Option<Self> {
        let pane = spawn_editor(client?, text, None, Box::new(done))?;
        Some(Self { pane })
    }

    /// The edit is not wanted any more: the editor goes on in its pane, but the closure does not
    /// run. This does nothing if the editor has ended.
    pub fn cancel(self) {
        spawn_cancel_editor(self.pane);
    }

    /// While the editor is open, say so in the middle of the screen of the mode of a pane.
    pub fn draw_waiting(&self, pane: PaneId) {
        spawn_editor_draw_waiting(pane, self.pane);
    }
}
