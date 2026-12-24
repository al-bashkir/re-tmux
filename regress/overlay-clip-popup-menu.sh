#!/bin/sh

# Fails on tmux 3.8 on purpose: display-popup is a pane after tmux 3.8, so it cannot cover the status line.
#
# A popup and a menu clip the panes, the pane borders and the pane status line
# under them. The screen of a client shows the popup or the menu on top and the
# rest around it. This is also so across the border between two panes and where
# the popup or menu cuts a wide character in two.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
TMUX2="${OUTER_TMUX:-$TEST_TMUX} -f/dev/null -Ltest2"
$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null

fail() { echo "$1"; $TMUX2 kill-server 2>/dev/null; $TMUX kill-server 2>/dev/null; exit 1; }
# screen_is NAME RANGE: the lines RANGE (for sed) of the screen of the client
# are the text on standard input.
screen_is() {
	want=$(cat)
	got=$($TMUX2 capture-pane -p | sed -n "$2")
	[ "$got" = "$want" ] || fail "$1: got
$got
want
$want"
}

# The left pane has digits on even lines and wide characters on odd lines. The
# right pane has letters. The terminal of the second server is a line taller
# than the window of the first one with the status line.
$TMUX new -d -x80 -y24 'sleep 100' || exit 1
$TMUX set -g status off
$TMUX splitw -h 'sleep 100'
$TMUX respawn-pane -k -t0 "sh -c 'i=0; while [ \$i -lt 22 ]; do
	if [ \$((i%2)) = 0 ]; then echo 0123456789012345678901234567890123456789
	else echo 全全全全全全全全全全全全全全全全全全全; fi; i=\$((i+1)); done; sleep 100'"
$TMUX respawn-pane -k -t1 "sh -c 'yes abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLM | head -n 22; sleep 100'"
$TMUX2 new -d -x80 -y25 "env TERM=xterm-256color $TMUX -u attach" || exit 1
sleep 1

screen_is "no popup" 1,4p <<'EOF'
0123456789012345678901234567890123456789│abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLM
全全全全全全全全全全全全全全全全全全全  │abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLM
0123456789012345678901234567890123456789│abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLM
全全全全全全全全全全全全全全全全全全全  │abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLM
EOF

# A popup without a border over the border between the panes.
$TMUX display-popup -B -x10 -y4 -w36 -h3 -E 'echo POPUP; sleep 100' >/dev/null 2>&1 &
sleep 1
screen_is "popup without border" 1,8p <<'EOF'
0123456789012345678901234567890123456789│abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLM
全全全全全POPUP                               fghijklmnopqrstuvwxyzABCDEFGHIJKLM
0123456789                                    fghijklmnopqrstuvwxyzABCDEFGHIJKLM
全全全全全                                    fghijklmnopqrstuvwxyzABCDEFGHIJKLM
0123456789012345678901234567890123456789│abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLM
全全全全全全全全全全全全全全全全全全全  │abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLM
0123456789012345678901234567890123456789│abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLM
全全全全全全全全全全全全全全全全全全全  │abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLM
EOF

# A popup with a border inside the left pane.
$TMUX display-popup -C
$TMUX display-popup -x10 -y4 -w20 -h5 -E 'echo POPUP; sleep 100' >/dev/null 2>&1 &
sleep 1
screen_is "popup with border" 1,8p <<'EOF'
0123456789┌──────────────────┐0123456789│abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLM
全全全全全│POPUP             │全全全全  │abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLM
0123456789│                  │0123456789│abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLM
全全全全全│                  │全全全全  │abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLM
0123456789└──────────────────┘0123456789│abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLM
全全全全全全全全全全全全全全全全全全全  │abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLM
0123456789012345678901234567890123456789│abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLM
全全全全全全全全全全全全全全全全全全全  │abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLM
EOF

# A menu at the border of the left pane. It cuts a wide character in two.
$TMUX display-popup -C
$TMUX display-menu -x31 -y3 'item one' a true 'item two' b true >/dev/null 2>&1 &
sleep 1
screen_is "menu" 1,8p <<'EOF'
0123456789012345678901234567890┌──────────────┐ghijklmnopqrstuvwxyzABCDEFGHIJKLM
全全全全全全全全全全全全全全全 │ item one (a) │ghijklmnopqrstuvwxyzABCDEFGHIJKLM
0123456789012345678901234567890│ item two (b) │ghijklmnopqrstuvwxyzABCDEFGHIJKLM
全全全全全全全全全全全全全全全 └──────────────┘ghijklmnopqrstuvwxyzABCDEFGHIJKLM
0123456789012345678901234567890123456789│abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLM
全全全全全全全全全全全全全全全全全全全  │abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLM
0123456789012345678901234567890123456789│abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLM
全全全全全全全全全全全全全全全全全全全  │abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLM
EOF

# A status line and a status line for each pane: a popup at the bottom of the
# client stays in the window, and one at the top covers a part of the pane
# status line.
$TMUX2 send-keys Escape
$TMUX set -g status-right ''
$TMUX set -g status-left-length 80
$TMUX set -g status-left 'ABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789abcdefghijklmnopqrstuvwxyz'
$TMUX set -g window-status-format ''
$TMUX set -g window-status-current-format ''
$TMUX set -g status on
$TMUX set -g pane-border-status top
$TMUX set -g pane-border-format 'PANE-#{pane_index}-BORDER-FORMAT-0123456789-abcdefghijklmn'
sleep 1
screen_is "status lines" '1,2p;25p' <<'EOF'
──PANE-0-BORDER-FORMAT-0123456789-abcdef┬──PANE-1-BORDER-FORMAT-0123456789-abcde
0123456789012345678901234567890123456789│abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLM
ABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789abcdefghijklmnopqrstuvwxyz
EOF
$TMUX display-popup -B -x10 -y25 -w20 -h3 -E 'echo POPUP; sleep 100' >/dev/null 2>&1 &
sleep 1
screen_is "popup above the status line" 25p <<'EOF'
ABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789abcdefghijklmnopqrstuvwxyz
EOF
$TMUX display-popup -C
$TMUX display-popup -B -x10 -y2 -w20 -h3 -E 'echo POPUP; sleep 100' >/dev/null 2>&1 &
sleep 1
screen_is "popup over the pane status line" 1,2p <<'EOF'
──PANE-0-BPOPUP               789-abcdef┬──PANE-1-BORDER-FORMAT-0123456789-abcde
0123456789                    0123456789│abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLM
EOF

$TMUX2 kill-server 2>/dev/null
$TMUX kill-server 2>/dev/null
exit 0
