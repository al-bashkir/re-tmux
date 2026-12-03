#!/bin/sh

# server-access takes -g to name a group instead of a user: the list shows
# "name (U,W)" for a user and "name (G,W)" for a group (R for read-only), the
# owner of the server cannot be changed, and the errors name user or group.
# The multi-user cases (who gets in, read-only, removal) need other users and
# are in a container script outside this repo.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
$TMUX kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; exit 1; }

# chk what want got
chk() { [ "$3" = "$2" ] || fail "$1: got '$3', want '$2'"; }

[ "$(id -u)" != 0 ] || exit 0	# root has no entry in the list
me=$(id -un)
grp=$(id -gn)

$TMUX new -d -x80 -y24 cat || exit 1

chk "list" "$me (U,W)" "$($TMUX server-access -l)"

# Add, list, read-only, writable, remove: for a group.
$TMUX server-access -a -g "$grp" || fail "-a -g failed"
chk "list group" "$me (U,W)
$grp (G,W)" "$($TMUX server-access -l)"
chk "added twice" "group $grp is already added" "$($TMUX server-access -a -g "$grp" 2>&1)"
$TMUX server-access -r -g "$grp" || fail "-r -g failed"
chk "list read-only" "$me (U,W)
$grp (G,R)" "$($TMUX server-access -l)"
$TMUX server-access -w -g "$grp" || fail "-w -g failed"
chk "list writable" "$me (U,W)
$grp (G,W)" "$($TMUX server-access -l)"
$TMUX server-access -d -g "$grp" || fail "-d -g failed"
chk "list removed" "$me (U,W)" "$($TMUX server-access -l)"
chk "removed twice" "group $grp not found" "$($TMUX server-access -d -g "$grp" 2>&1)"

# -r and -w add the entry if there is none.
$TMUX server-access -r -g "$grp" || fail "-r -g (new) failed"
chk "list -r adds" "$me (U,W)
$grp (G,R)" "$($TMUX server-access -l)"
$TMUX server-access -d -g "$grp" || fail "-d -g failed"
$TMUX server-access -w -g "$grp" || fail "-w -g (new) failed"
chk "list -w adds" "$me (U,W)
$grp (G,W)" "$($TMUX server-access -l)"

# A group is not a user: the entry of the group does not change the owner.
chk "owner -d" "$me owns the server, can't change access" "$($TMUX server-access -d "$me" 2>&1)"
chk "owner -r" "$me owns the server, can't change access" "$($TMUX server-access -r "$me" 2>&1)"
chk "owner after the group" "$me (U,W)
$grp (G,W)" "$($TMUX server-access -l)"
$TMUX server-access -d -g "$grp" || fail "-d -g failed"

# Errors.
chk "no argument" "missing user or group argument" "$($TMUX server-access 2>&1)"
chk "no argument -g" "missing user or group argument" "$($TMUX server-access -g 2>&1)"
chk "unknown group" "unknown group: nosuchgroup-x" "$($TMUX server-access -a -g nosuchgroup-x 2>&1)"
chk "unknown user" "unknown user: nosuchuser-x" "$($TMUX server-access -a nosuchuser-x 2>&1)"
chk "a user is not a group" "unknown group: $me-nosuch" "$($TMUX server-access -a -g "$me-nosuch" 2>&1)"
chk "-a -d" "-a and -d cannot be used together" "$($TMUX server-access -a -d -g "$grp" 2>&1)"
chk "-r -w" "-r and -w cannot be used together" "$($TMUX server-access -r -w -g "$grp" 2>&1)"
chk "list unchanged" "$me (U,W)" "$($TMUX server-access -l)"

# The usage names the user or group.
case "$($TMUX list-commands server-access)" in
*'[-adglrw]'*'[user|group]') ;;
*) fail "usage: $($TMUX list-commands server-access)" ;;
esac

$TMUX kill-server 2>/dev/null
exit 0
