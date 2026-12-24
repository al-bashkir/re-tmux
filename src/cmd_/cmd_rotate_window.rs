// Copyright (c) 2009 Nicholas Marriott <nicholas.marriott@gmail.com>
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
#![forbid(unsafe_code)]

use crate::*;

pub static CMD_ROTATE_WINDOW_ENTRY: cmd_entry = cmd_entry {
    name: "rotate-window",
    alias: Some("rotatew"),

    args: args_parse::new("Dt:UZ", 0, 0, None),
    usage: "[-DUZ] [-t target-window]",

    target: cmd_entry_flag::new(
        b't',
        cmd_find_type::CMD_FIND_WINDOW,
        cmd_find_flags::empty(),
    ),

    flags: cmd_flag::empty(),
    exec: CmdExec::Safe(cmd_rotate_window_exec),
    source: cmd_entry_flag::zeroed(),
};

/// The new list of the panes: each tiled pane goes to the tiled place before it, or with `down`
/// to the one after it. A floating pane keeps its place.
fn rotate_tiled(panes: &[PaneId], tiled: &[usize], down: bool) -> Vec<PaneId> {
    let mut rotated = panes.to_vec();
    let n = tiled.len();
    for (k, &to) in tiled.iter().enumerate() {
        let from = tiled[(k + if down { n - 1 } else { 1 }) % n];
        rotated[to] = panes[from];
    }
    rotated
}

fn cmd_rotate_window_exec(self_: &cmd, item: CmdqItemId) -> cmd_retval {
    let args = &self_.args;
    let target = cmdq_get_target_id(item);
    let (Some(wl), Some(w)) = (target.wl, target.wl.and_then(winlink_window)) else {
        return cmd_retval::CMD_RETURN_NORMAL;
    };

    window_push_zoom_id(w, false, args.has(b'Z'));

    // The places of the panes: the cells stay where they are in the list and in the Z order, and
    // the tiled panes move through them.
    let (panes, cells): (Vec<PaneId>, Vec<Option<LayoutCellId>>) =
        layout_window_panes(w).into_iter().unzip();
    let tiled: Vec<usize> = (0..panes.len())
        .filter(|&i| layout_pane_is_tiled(panes[i]))
        .collect();
    let rotated = rotate_tiled(&panes, &tiled, args.has(b'D'));
    // The pane that takes the place of a pane.
    let successor = |wp: PaneId| {
        panes
            .iter()
            .position(|&p| p == wp)
            .map_or(wp, |i| rotated[i])
    };

    let z_order = window_pane_ids_of(w, PaneList::ZIndex);
    let active = window_active_id(w).map(successor);
    for wp in z_order {
        pane_list_insert(w, PaneList::ZIndex, PaneListPos::Tail, successor(wp));
    }
    for (&wp, &cell) in rotated.iter().zip(&cells) {
        pane_list_insert(w, PaneList::Panes, PaneListPos::Tail, wp);
        with_state(|st| st.panes.with_mut_any(wp, |p| p.layout_cell = cell));
        layout_pane_claim_cell(wp);
    }
    layout_fix_panes(w, None);

    // The active place stays active, not the pane.
    if let Some(wp) = active {
        window_set_active_pane_id(w, wp, true);
    }
    if let Some(wp) = window_active_id(w) {
        cmdq_set_current_id(
            item,
            cmd_find_state::from_winlink_pane(wl, wp, cmd_find_flags::empty()),
        );
    }
    window_pop_zoom_id(w);
    redraw_invalidate_scene_id(w);
    server_redraw_window_id(w);
    persist_dirty();

    cmd_retval::CMD_RETURN_NORMAL
}
