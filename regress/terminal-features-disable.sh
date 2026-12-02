#!/bin/sh

# A feature in terminal-features with an @ suffix is disabled: it is removed
# from the client features, also when the client or the terminal names it
# (tmux a18d4e0067 "Allow features to be disabled using @ suffix in
# terminal-features"). The client runs in a pane of a second server.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
TMUX2="$TEST_TMUX -f/dev/null -Ltest2"
$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; $TMUX2 kill-server 2>/dev/null; exit 1; }

# features TERMINAL-FEATURES CLIENT-FEATURES: print the features of a client
# that names CLIENT-FEATURES with -T when the server option has the value.
features() {
	$TMUX kill-server 2>/dev/null
	$TMUX2 kill-server 2>/dev/null
	$TMUX new -d 'sleep 100' || fail "new failed"
	$TMUX set -s terminal-features "$1" || fail "set failed"
	$TMUX2 new -d "$TEST_TMUX -f/dev/null -Ltest -T $2 attach" || fail "attach failed"
	n=0
	while [ -z "$($TMUX lsc -F '#{client_termfeatures}' 2>/dev/null)" ]; do
		n=$((n + 1))
		[ $n -gt 50 ] && fail "no client"
		sleep 0.2
	done
	$TMUX lsc -F '#{client_termfeatures}'
}

has() { case ",$1," in *",$2,"*) return 0;; esac; return 1; }

got=$(features '*:overline' 'mouse,sync')
has "$got" mouse || fail "no mouse without @: $got"
has "$got" sync || fail "no sync without @: $got"
has "$got" overline || fail "no overline from the option: $got"

got=$(features '*:sync@' 'mouse,sync')
has "$got" mouse || fail "mouse removed by sync@: $got"
has "$got" sync && fail "sync with sync@: $got"

# A disabled feature stays disabled when it is added after the @ entry.
got=$(features '*:sync@:sync' 'mouse,sync')
has "$got" sync && fail "sync after sync@:sync: $got"
has "$got" mouse || fail "mouse removed by sync@:sync: $got"

# The feature name is matched without the case.
got=$(features '*:MOUSE@' 'mouse,sync')
has "$got" mouse && fail "mouse with MOUSE@: $got"
has "$got" sync || fail "sync removed by MOUSE@: $got"

$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null
exit 0
