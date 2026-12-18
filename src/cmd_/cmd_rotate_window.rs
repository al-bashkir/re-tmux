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

/// The place of a pane in a window: its layout cell, its offset and its size.
#[derive(Clone, Copy)]
struct Place {
    cell: Option<LayoutCellId>,
    xoff: i32,
    yoff: i32,
    sx: u32,
    sy: u32,
}

/// The place of a pane (none if the pane is gone).
fn pane_place(wp: PaneId) -> Option<Place> {
    with_state(|st| {
        st.panes.with_any(wp, |p| Place {
            cell: p.layout_cell,
            xoff: p.xoff,
            yoff: p.yoff,
            sx: p.sx,
            sy: p.sy,
        })
    })
}

/// Move a pane to a place: the cell names the pane, and the pane takes the size of the place.
fn set_pane_place(wp: PaneId, place: Place) {
    with_state(|st| {
        st.panes.with_mut_any(wp, |p| {
            p.layout_cell = place.cell;
            p.xoff = place.xoff;
            p.yoff = place.yoff;
        })
    });
    layout_pane_claim_cell(wp);
    window_pane_resize_id(wp, place.sx, place.sy);
}

/// Each pane of `order` takes the place of the next one, and the last takes `saved`.
fn rotate_places(order: &[PaneId], saved: Place) {
    for pair in order.windows(2) {
        if let Some(place) = pane_place(pair[1]) {
            set_pane_place(pair[0], place);
        }
    }
    if let Some(&last) = order.last() {
        set_pane_place(last, saved);
    }
}

fn cmd_rotate_window_exec(self_: &cmd, item: CmdqItemId) -> cmd_retval {
    let args = &self_.args;
    let target = cmdq_get_target_id(item);
    let (Some(wl), Some(w)) = (target.wl, target.wl.and_then(winlink_window)) else {
        return cmd_retval::CMD_RETURN_NORMAL;
    };

    window_push_zoom_id(w, false, args.has(b'Z'));

    let down = args.has(b'D');
    let moved = if down {
        pane_list_last(w, PaneList::Panes)
    } else {
        pane_list_first(w, PaneList::Panes)
    };
    let Some(moved) = moved else {
        return cmd_retval::CMD_RETURN_NORMAL;
    };
    // -D moves the last pane to the front and each pane to the place before it; the default moves
    // the first pane to the end and each pane to the place after it.
    pane_list_insert(
        w,
        PaneList::Panes,
        if down {
            PaneListPos::Head
        } else {
            PaneListPos::Tail
        },
        moved.id,
    );
    let saved = pane_place(moved.id);

    let mut order = window_pane_ids_of(w, PaneList::Panes);
    if !down {
        order.reverse();
    }
    if let Some(saved) = saved {
        rotate_places(&order, saved);
    }

    let active = with_state(|st| st.windows.with_any(w, |win| win.active_id)).flatten();
    let next = active
        .and_then(|active| pane_list_neighbour(w, PaneList::Panes, active, !down))
        .or_else(|| {
            if down {
                pane_list_last(w, PaneList::Panes)
            } else {
                pane_list_first(w, PaneList::Panes)
            }
        });
    if let Some(wp) = next.map(|i| i.id) {
        window_set_active_pane_id(w, wp, true);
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
