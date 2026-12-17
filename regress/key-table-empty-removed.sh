#!/bin/sh

# A key table with no binding is removed from the list of tables, and a client
# that uses it keeps it. Unbind of the last key of a table (that has no default
# bindings) and unbind -a both remove the table: `list-keys -T` says that the
# table does not exist, and a bind makes a new table of the same name. Only
# unbind -a sets the clients that use the table back to the default table; a
# client that uses an older table of the same name is not changed. A table with
# default bindings stays when all its keys are unbound. The expected results
# are the ones of tmux 3.8.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -LtestKTER$$ -f/dev/null"
$TMUX kill-server 2>/dev/null

TMP=$(mktemp -d)
IN=$TMP/in
PID=
cleanup()
{
	exec 3>&- 2>/dev/null
	[ -n "$PID" ] && kill "$PID" 2>/dev/null
	$TMUX kill-server 2>/dev/null
	rm -rf "$TMP"
}
trap cleanup 0 1 15

fail() { echo "$1" >&2; exit 1; }

# chk WHAT WANT GOT
chk() { [ "$3" = "$2" ] || fail "$1: got '$3', want '$2'"; }

# table: the key table of the control client.
table() { $TMUX list-clients -F '#{client_key_table}' 2>&1; }

$TMUX new -d -x80 -y24 -s ctl 'sleep 1000' || exit 1

mkfifo "$IN" || exit 1
$TMUX -C attach -t ctl <"$IN" >/dev/null 2>&1 &
PID=$!
exec 3>"$IN"
i=0
until [ "$($TMUX list-clients -F '#{client_control_mode}')" = 1 ]; do
	i=$((i + 1))
	[ $i -lt 100 ] || fail "control client did not attach"
	sleep 0.1
done
chk "first table" "root" "$(table)"
CLIENT=$($TMUX list-clients -F '#{client_name}') || fail "list-clients"

# The last key of a table is unbound: the table goes, the client keeps it.
$TMUX bind -T x a display hi || fail "bind a"
chk "list a" "bind-key  -T x a display-message hi" "$($TMUX list-keys -T x 2>&1)"
$TMUX switch-client -c "$CLIENT" -T x || fail "switch-client -T x"
chk "client in x" "x" "$(table)"
$TMUX unbind -T x a || fail "unbind a"
chk "table removed" "table x doesn't exist" "$($TMUX list-keys -T x 2>&1)"
if $TMUX list-keys -T x >/dev/null 2>&1; then fail "list-keys -T x succeeded"; fi
chk "client keeps x" "x" "$(table)"
chk "unbind in a removed table" "table x doesn't exist" "$($TMUX unbind -T x a 2>&1)"
if $TMUX switch-client -c "$CLIENT" -T x 2>/dev/null; then fail "switch-client -T x succeeded"; fi
chk "client keeps x after the error" "x" "$(table)"

# A bind makes a new table, and the client still has the old one.
$TMUX bind -T x b display hi || fail "bind b"
chk "list b" "bind-key  -T x b display-message hi" "$($TMUX list-keys -T x 2>&1)"
chk "client keeps the old x" "x" "$(table)"
$TMUX unbind -T x b || fail "unbind b"
chk "table removed again" "table x doesn't exist" "$($TMUX list-keys -T x 2>&1)"

# unbind -a removes the table and sets the clients that use it to the root
# table; a client that holds an older table of the same name is not changed.
$TMUX bind -T x c display hi || fail "bind c"
$TMUX bind -T x d display hi || fail "bind d"
chk "list c d" "bind-key  -T x c display-message hi
bind-key  -T x d display-message hi" "$($TMUX list-keys -T x 2>&1)"
$TMUX unbind -a -T x || fail "unbind -a"
chk "unbind -a removed" "table x doesn't exist" "$($TMUX list-keys -T x 2>&1)"
chk "unbind -a leaves the old table" "x" "$(table)"
chk "unbind -a twice" "table x doesn't exist" "$($TMUX unbind -a -T x 2>&1)"
$TMUX bind -T x e display hi || fail "bind e"
$TMUX switch-client -c "$CLIENT" -T x || fail "switch-client -T x (new)"
chk "client in the new x" "x" "$(table)"
$TMUX unbind -a -T x || fail "unbind -a (new)"
chk "client back to root" "root" "$(table)"
chk "unbind -a removed (new)" "table x doesn't exist" "$($TMUX list-keys -T x 2>&1)"

# The root table is the default table of the client: unbind -a removes it, and
# the client makes an empty one at once, so the table still exists.
$TMUX switch-client -c "$CLIENT" -T root || fail "switch-client -T root"
$TMUX unbind -a -T root || fail "unbind -a root"
chk "client in root" "root" "$(table)"
chk "root is empty" "" "$($TMUX list-keys -T root 2>&1)"
$TMUX list-keys -T root >/dev/null 2>&1 || fail "list-keys -T root failed"
$TMUX bind -n z display hi || fail "bind -n z"
chk "root has z" "bind-key  -T root z display-message hi" "$($TMUX list-keys -T root 2>&1)"

# A table with default bindings stays when all its keys are unbound, and
# gets bindings again.
for k in 1 2 3 4 M-1 M-2 M-3 M-4 Up Down Left Right M-Up M-Down M-Left M-Right 0 , .; do
	$TMUX unbind -T move "$k" || fail "unbind -T move $k"
done
chk "move is empty" "" "$($TMUX list-keys -T move 2>&1)"
$TMUX list-keys -T move >/dev/null 2>&1 || fail "list-keys -T move failed (the table is gone)"
$TMUX bind -T move z display hi || fail "bind -T move z"
chk "move has z" "bind-key  -T move z display-message hi" "$($TMUX list-keys -T move 2>&1)"
$TMUX unbind -T move z || fail "unbind -T move z"
$TMUX list-keys -T move >/dev/null 2>&1 || fail "list-keys -T move failed after z (the table is gone)"
$TMUX unbind -a -T move || fail "unbind -a move"
chk "move removed" "table move doesn't exist" "$($TMUX list-keys -T move 2>&1)"

$TMUX has-session -t ctl || fail "the server lost the session"
exit 0
