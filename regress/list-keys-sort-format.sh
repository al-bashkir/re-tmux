#!/bin/sh

# list-keys sorts with -O (index or key, modifier, name) and -r, takes a format
# with -F (key_table, key_string, key_note, key_command, key_repeat,
# key_has_repeat, key_prefix, the widths and notes_only), and puts the widths
# of the columns of the default output from the keys which it lists.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
$TMUX kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; exit 1; }
# check expected command...: the command prints one item per line.
check() {
	want=$1; shift
	got=$("$@" | tr '\n' ' ')
	[ "$got" = "$want " ] || fail "$*: got '$got', want '$want'"
}
# checkall expected command...: only the lines of the tables tt and Tu.
checkall() {
	want=$1; shift
	got=$("$@" | grep -E '^(tt|Tu):' | tr '\n' ' ')
	[ "$got" = "$want " ] || fail "$*: got '$got', want '$want'"
}
# checktext expected command...: the whole output.
checktext() {
	want=$1; shift
	got=$("$@")
	[ "$got" = "$want" ] || fail "$*: got
$got
want
$want"
}

$TMUX new -d -x80 -y24 cat || exit 1
$TMUX bind -T tt b display b || exit 1
$TMUX bind -T tt C-a display ca || exit 1
$TMUX bind -T tt M-c display mc || exit 1
$TMUX bind -T tt a display a || exit 1
$TMUX bind -T tt -r C-M-d display cmd || exit 1
$TMUX bind -T Tu a display ua || exit 1
$TMUX bind -T Tu -N 'note for ub' b display ub || exit 1
$TMUX bind -T tt -N 'note ma' M-a display ma || exit 1
$TMUX bind -T Tu M-b display umb || exit 1

F='#{key_table}:#{key_string}'
# One table: the order of the keys (the key code) is the default.
check 'tt:a tt:b tt:M-a tt:M-c tt:C-a tt:C-M-d' $TMUX list-keys -T tt -F "$F"
check 'tt:a tt:b tt:M-a tt:M-c tt:C-a tt:C-M-d' $TMUX list-keys -T tt -O index -F "$F"
check 'tt:a tt:b tt:M-a tt:M-c tt:C-a tt:C-M-d' $TMUX list-keys -T tt -O key -F "$F"
check 'tt:C-M-d tt:C-a tt:M-c tt:M-a tt:b tt:a' $TMUX list-keys -T tt -O index -r -F "$F"
check 'tt:C-M-d tt:C-a tt:M-c tt:M-a tt:b tt:a' $TMUX list-keys -T tt -r -O modifier -F "$F"
# All the tables; by default in the order of the table names (T before t) and
# then of the keys, by name without case.
checkall 'Tu:a Tu:b Tu:M-b tt:a tt:b tt:M-a tt:M-c tt:C-a tt:C-M-d' $TMUX list-keys -F "$F"
checkall 'tt:a tt:b tt:M-a tt:M-c tt:C-a tt:C-M-d Tu:a Tu:b Tu:M-b' $TMUX list-keys -O name -F "$F"
checkall 'Tu:M-b Tu:b Tu:a tt:C-M-d tt:C-a tt:M-c tt:M-a tt:b tt:a' $TMUX list-keys -O name -r -F "$F"
checkall 'tt:a Tu:a tt:b Tu:b tt:M-a Tu:M-b tt:M-c tt:C-a tt:C-M-d' $TMUX list-keys -O index -F "$F"
checkall 'tt:C-M-d tt:C-a tt:M-c Tu:M-b tt:M-a Tu:b tt:b Tu:a tt:a' $TMUX list-keys -O key -r -F "$F"
# By the modifiers, then by the table name, then by the key.
checkall 'tt:a tt:b Tu:a Tu:b tt:M-a tt:M-c Tu:M-b tt:C-a tt:C-M-d' $TMUX list-keys -O modifier -F "$F"
checkall 'tt:C-M-d tt:C-a Tu:M-b tt:M-c tt:M-a Tu:b Tu:a tt:b tt:a' $TMUX list-keys -O modifier -r -F "$F"

# The default output: the table and key columns are as wide as the widest, and
# -r is a column if any key has it.
checktext 'bind-key    -T tt a     display-message a
bind-key    -T tt b     display-message b
bind-key    -T tt M-a   display-message ma
bind-key    -T tt M-c   display-message mc
bind-key    -T tt C-a   display-message ca
bind-key -r -T tt C-M-d display-message cmd' $TMUX list-keys -T tt
checktext 'bind-key  -T tt a display-message a' $TMUX list-keys -T tt a
checktext 'bind-key  -T Tu b display-message ub' $TMUX list-keys -T Tu b

# The format.
check '10 5 2 0 10 5 2 0 10 5 2 0 10 5 2 0 10 5 2 0 11 5 2 0' \
	$TMUX list-keys -T tt -F '#{key_has_repeat}#{key_repeat} #{key_string_width} #{key_table_width} #{notes_only}'
checktext 'C-b|note ma|display-message ma' $TMUX list-keys -T tt -F '#{key_prefix}|#{key_note}|#{key_command}' M-a
checktext 'PFX|' $TMUX list-keys -T tt -P PFX -F '#{key_prefix}|#{key_note}' a

# Notes: only the keys with a note, the prefix key in front, or all keys with -a.
checktext 'C-b M-a note ma' $TMUX list-keys -T tt -N
checktext 'PFX b note for ub' $TMUX list-keys -T Tu -N -P PFX
checktext 'C-b a     display-message a
C-b b     display-message b
C-b M-a   note ma
C-b M-c   display-message mc
C-b C-a   display-message ca
C-b C-M-d display-message cmd' $TMUX list-keys -T tt -N -a

# Errors.
got=$($TMUX list-keys -T tt z 2>&1)
[ "$got" = "unknown key: z" ] || fail "unknown key: $got"
got=$($TMUX list-keys -T zz 2>&1)
[ "$got" = "table zz doesn't exist" ] || fail "unknown table: $got"
got=$($TMUX list-keys '' 2>&1)
case "$got" in "invalid key"*) ;; *) fail "invalid key: $got" ;; esac

$TMUX kill-server 2>/dev/null
exit 0
