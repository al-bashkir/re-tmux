#!/bin/sh
# Fails on tmux 3.8 on purpose: a hyperlink ID has a limit, and a closed link repeats no codes.

# A hyperlink with an internal ID of more than 4096 bytes (as stored, so after
# escapes) is not kept. capture-pane -e closes a link at the end of a line
# without the codes of the last cell.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
. ./regress-common.inc
TMUX="$TEST_TMUX -Ltest"
TMP=$(mktemp -d) || exit 1
trap '$TMUX kill-server 2>/dev/null; rm -rf $TMP' 0

fail() {
	echo "$*"
	exit 1
}

# pane TEXT: a pane that writes the file TEXT, then waits.
pane() {
	stop_server $TMUX
	$TMUX -f/dev/null new -d -x80 -y24 \
	    "cat $1; printf '\033]2;ready\007'; exec sleep 100" ||
		fail "no session"
	wait_for_output ready $TMUX display -p '#{pane_title}' ||
		fail "pane not ready"
}

fill() {
	head -c $1 /dev/zero | tr '\0' "$2"
}

# The length of the ID that capture-pane -e gives, 0 if there is no link.
id_length() {
	$TMUX capture-pane -p -e -S0 -E0 |
	    sed -n 's/.*]8;id=\([^;]*\);.*/\1/p' | head -1 | tr -d '\n' | wc -c
}

# check BYTES CHARACTER WANT
check() {
	{
		printf '\033]8;id='
		fill $1 "$2"
		printf ';http://example.com\033\\ab\033]8;;\033\\'
	} >$TMP/text
	pane $TMP/text
	got=$(id_length)
	[ "$got" -eq $3 ] || fail "ID of $1 '$2': $got, not $3"
	$TMUX capture-pane -p -S0 -E0 | grep -qx ab || fail "ID of $1 '$2': no text"
}

check 4095 a 4095
check 4096 a 4096
check 4097 a 0
# A backslash is stored as two bytes.
check 2048 '\\' 4096
check 2049 '\\' 0

printf '\033[31m\033]8;;http://example.com\033\\a\033[32mb' >$TMP/text
pane $TMP/text
got=$($TMUX capture-pane -p -e -S0 -E0 | cat -v)
want='^[[31m^[]8;;http://example.com^[\a^[[32mb^[[39m^[]8;;^[\'
[ "$got" = "$want" ] || fail "end of line: $got"

exit 0
