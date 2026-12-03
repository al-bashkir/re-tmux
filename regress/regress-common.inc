# Helpers for the regress scripts: `. ./regress-common.inc`. stop_server is
# the one of regress-common.inc in tmux after 3.8 (91e62ea9).

# stop_server TMUX...: kill-server returns before the old server has exited,
# and until it has, the server refuses new clients on its socket ("server
# exited unexpectedly"). Stop the server and wait (at most 10 s) until its
# process has gone. Pass the tmux command and its flags: stop_server $TMUX.
# Stop an outer server (its pane runs a client of the other one) first: it
# also stops by itself when the inner server goes, before its pid is read.
stop_server()
(
	[ "$#" -ne 0 ] || return 0
	pid=$("$@" display-message -p '#{pid}' 2>/dev/null)
	"$@" kill-server >/dev/null 2>&1
	[ -n "$pid" ] || return 0
	n=0
	while kill -0 "$pid" 2>/dev/null; do
		[ $n -lt 200 ] || { echo "server $pid did not exit" >&2; return 1; }
		sleep 0.05
		n=$((n + 1))
	done
)
