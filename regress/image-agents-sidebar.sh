#!/bin/sh

# Fails on tmux 3.8 on purpose: retmux feature, tmux 3.8 has no toggle-agents command.
# Images are drawn and erased in the pane's columns with the agents sidebar, also next to a side
# status line, and with the horizontal status off, above or below the window.

PATH=/bin:/usr/bin
TERM=screen
export TERM
[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)

python3 -B - "$TEST_TMUX" <<'PY'
import sys
from image_test import image_test, sixel
from image_terminal import Terminal

w, h = 16, 32
wire = sixel(w, h, [(100, 0, 0)], [0] * (w * h))

def placed(cx, cy):
    return {(cx * 8 + x, cy * 16 + y): (255, 0, 0)
        for y in range(h) for x in range(w)}

def left_cells(terminal, width, yoff, height):
    return {(x, y): terminal.cells.get((x, y))
        for y in range(yoff, yoff + height)
        for x in range(width)}

def check(side, status):
    with image_test(sys.argv[1]) as test:
        test.run("set-option", "-g", "@agents-width", "14")
        if side:
            test.run("set-option", "-g", "side-status", "left")
            test.run("set-option", "-g", "side-status-width", "6")
            # A fixed text: the window name changes with the mode of the pane.
            test.run("set-option", "-g", "side-status-format", "image")
        if status != "off":
            test.run("set-option", "-g", "status", "2")
            test.run("set-option", "-g", "status-position", status)
        yoff = 2 if status == "top" else 0
        height = 16 if status == "off" else 14
        client = test.attach()
        before = int(test.run("display-message", "-p", "#{window_width}"))
        test.run("toggle-agents", "-c", client.name)
        test.wait(lambda: int(test.run("display-message", "-p",
            "#{window_width}")) < before)
        left = 40 - int(test.run("display-message", "-p", "#{window_width}"))
        test.emit(b'\033[3;3H' + wire)

        # A full redraw.
        test.redraw()
        terminal = Terminal()
        terminal.feed(client.data)
        terminal.check(placed(left + 2, yoff + 2))
        cells = left_cells(terminal, left, yoff, height)
        assert any(c not in (None, ' ') for c in cells.values()), \
            (side, status, 'sidebar not drawn')

        # Inserting a line above the image redraws the damaged area.
        test.emit(b'\033[3;1H\033[L')
        terminal.feed(client.data)
        terminal.check(placed(left + 2, yoff + 3))
        assert left_cells(terminal, left, yoff, height) == cells, \
            (side, status, 'sidebar erased by damage')

        # Leaving copy mode redraws only the pane.
        client.clear()
        test.run("copy-mode")
        test.wait(lambda: test.run("display-message", "-p",
            "#{pane_in_mode}") == "1")
        test.run("send-keys", "-X", "cancel")
        test.wait(lambda: test.run("display-message", "-p",
            "#{pane_in_mode}") == "0")
        client.read(1.0)
        terminal.feed(client.data)
        terminal.check(placed(left + 2, yoff + 3))
        after = left_cells(terminal, left, yoff, height)
        assert after == cells, (side, status, 'sidebar erased by pane redraw',
            left, {k: (cells[k], after[k]) for k in cells if cells[k] != after[k]})

for side in (False, True):
    for status in ("off", "top", "bottom"):
        check(side, status)
PY
