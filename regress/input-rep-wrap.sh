#!/bin/sh
# Fails on tmux 3.8 on purpose: REP can go on to the next line.

# REP repeats up to the end of the next line when the pane wraps, and up to the
# end of the line when it does not, also for a very large count.

. ./input-common.inc

start_pane wrap 10 4 'a\033[100000000b'
check_capture wrap 'aaaaaaaaaa
aaaaaaaaaa'
check_cursor wrap 10,1

start_pane nowrap 10 4 '\033[?7la\033[100000000b'
check_capture nowrap 'aaaaaaaaaa'

exit $exit_status
