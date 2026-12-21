# bash completion of retmux and tmux (`retmux completion bash` prints this file).
#
# The commands, their flags and the kinds of their arguments come from the usage texts of the
# program on the line, so they fit its version. It works with bash 3.2, the bash of macOS, and does
# not need the bash-completion package. The functions use these variables of _retmux:
#   prog    the program
#   server  the -L and -S of the line
#   cur     the word before the cursor, with no quotes
#   keep    the start of $cur that readline does not replace: it takes a : as the end of a word
#   quote   not empty if $cur is in an open quote
#   lead    the flag that has $cur as its value in the same word (-t of -twork)

# The commands that retmux runs in the client. `list-commands` does not have them.
_retmux_client_commands=(
  'completion shell'
  'list-saves '
  'restore-save number'
  'setup-agents [agent ...]'
)

# The usage lines of all commands, or of the command (an alias or a prefix is enough) $1.
# list-commands needs a server: it gets one of its own with no configuration, because a start of
# the server of the user would run the configuration and could restore sessions. The second try is
# for the server of the call before, which refuses a client while it exits.
_retmux_usage() {
  local line
  command "$prog" -L completion -f /dev/null list-commands "$@" 2>/dev/null ||
    command "$prog" -L completion -f /dev/null list-commands "$@" 2>/dev/null
  [[ $prog == retmux ]] || return
  for line in "${_retmux_client_commands[@]}"; do
    [[ $# == 0 || $line == "$1 "* ]] && printf '%s\n' "$line"
  done
}

# Offer the words $1 and more that start with $cur. `compgen -W` cannot do this: it runs a
# $(command) in a word, and the name of a session can have one.
_retmux_offer() {
  local word
  for word; do
    word=$lead$word
    [[ $word == "$cur"* && $word != "$keep" ]] || continue
    word=${word:${#keep}}
    if [[ -z $quote ]]; then
      printf -v word %q "$word"
    elif [[ $word == *[\"\'\\\$\`!]* ]]; then
      continue
    fi
    COMPREPLY+=("$word")
  done
}

# Offer the lines that a command prints on the server of the line; -N does not start one.
_retmux_ask() {
  local line
  while IFS= read -r line; do
    _retmux_offer "$line"
  done < <(command "$prog" -N "${server[@]}" "$@" 2>/dev/null)
}

# Offer the names (the text before the first space, = or [) that a show command prints.
_retmux_names() {
  local line
  while IFS= read -r line; do
    _retmux_offer "${line%%[ =[]*}"
  done < <(command "$prog" -N "${server[@]}" "$@" 2>/dev/null)
}

# Let bash offer the names of files (default) or directories (dirnames).
_retmux_files() {
  compopt -o "$1" 2>/dev/null
}

# Offer the values of an argument that a usage text calls $1.
_retmux_value() {
  local word
  case $1 in
    command) _retmux_commands ;;
    shell-command)
      while IFS= read -r word; do
        _retmux_offer "$word"
      done < <(compgen -c -- "$cur")
      _retmux_files default ;;
    *directory) _retmux_files dirnames ;;
    argument|file|path|socket-path) _retmux_files default ;;
    socket-name)
      for word in "${TMUX_TMPDIR:-/tmp}/$prog-$UID"/*; do
        [[ -S $word && $word != */completion ]] && _retmux_offer "${word##*/}"
      done ;;
    *-session) _retmux_ask list-sessions -F '#{session_name}' ;;
    target-window|src-window|dst-window|source-window)
      _retmux_ask list-windows -a -F '#{session_name}:#{window_index}' ;;
    *-pane) _retmux_ask list-panes -a -F '#{session_name}:#{window_index}.#{pane_index}' ;;
    target-client) _retmux_ask list-clients -F '#{client_name}' ;;
    buffer-name) _retmux_ask list-buffers -F '#{buffer_name}' ;;
    option)
      _retmux_names show-options -s
      _retmux_names show-options -g
      _retmux_names show-options -gw ;;
    hook)
      _retmux_names show-hooks -g
      _retmux_names show-hooks -gw ;;
    variable) _retmux_names show-environment -g ;;
    key-table) _retmux_offer root prefix copy-mode copy-mode-vi ;;
    prompt-type) _retmux_offer command search target window-target ;;
    layout-name)
      _retmux_offer even-horizontal even-vertical main-horizontal main-horizontal-mirrored \
        main-vertical main-vertical-mirrored tiled ;;
    shell) _retmux_offer bash zsh ;;
  esac
}

# Offer the commands, or the aliases if no command matches.
_retmux_commands() {
  local line re='^[^ ]+ \(([^)]+)\)' aliases=()
  while IFS= read -r line; do
    _retmux_offer "${line%% *}"
    [[ $line =~ $re ]] && aliases+=("${BASH_REMATCH[1]}")
  done < <(_retmux_usage)
  (( ${#COMPREPLY[@]} )) || _retmux_offer "${aliases[@]}"
}

# Complete the last word of a command $2 and more, by its usage text $1: flags ([-abc]), flags with
# a value ([-t target-pane]), then the other arguments.
_retmux_args() {
  local rest=$1 re='^[[:space:]]*\[-([^] ]+)( ([^]]+))?\](.*)$' flags='' values=' ' kinds kind word i
  shift 2
  while [[ $rest =~ $re ]]; do
    if [[ -n ${BASH_REMATCH[2]} ]]; then
      values+="${BASH_REMATCH[1]}:${BASH_REMATCH[3]} "
    else
      flags+=${BASH_REMATCH[1]}
    fi
    rest=${BASH_REMATCH[4]}
  done
  read -r -a kinds <<<"${rest//[\[\]]/}"

  while [[ $1 == -?* || ( $# == 1 && $1 == - ) ]]; do
    word=$1 kind=
    # The first flag of the word that has a value; the value starts at $i, or is the next word.
    for (( i = 1; i < ${#word}; i++ )); do
      if [[ $values == *" ${word:i:1}:"* ]]; then
        kind=${values#*" ${word:i:1}:"}
        kind=${kind%% *}
        break
      fi
    done
    (( i++ ))
    if (( $# == 1 )); then
      if (( i < ${#word} )); then
        lead=${word:0:i}
        _retmux_value "$kind"
        return
      fi
      for (( i = 0; i < ${#flags}; i++ )); do
        _retmux_offer "-${flags:i:1}"
      done
      for word in $values; do
        _retmux_offer "-${word%%:*}"
      done
      return
    fi
    shift
    [[ $word == -- ]] && break
    [[ -n $kind ]] || continue
    if (( i < ${#word} )); then
      word=${word:i}
    elif (( $# == 1 )); then
      _retmux_value "$kind"
      return
    else
      word=$1
      shift
    fi
    case $kind in
      socket-name) server+=(-L "$word") ;;
      socket-path)
        [[ $word == \~/* ]] && word=$HOME${word:1}
        server+=(-S "$word") ;;
    esac
  done

  # "command argument ..." is a command and its arguments as separate words.
  while (( $# > 1 )) && [[ "${kinds[0]} ${kinds[1]}" != 'command argument' ]]; do
    [[ ${kinds[1]} == ... ]] || kinds=("${kinds[@]:1}")
    shift
  done
  if [[ "${kinds[0]} ${kinds[1]}" == 'command argument' ]]; then
    _retmux_command "$@"
  else
    _retmux_value "${kinds[0]}"
  fi
}

# Complete the last word of a command and its arguments "$@".
_retmux_command() {
  local usage i
  # A new command starts after \;.
  for (( i = $# - 1; i > 0; i-- )); do
    if [[ ${!i} == *\; ]]; then
      shift "$i"
      break
    fi
  done
  if (( $# == 1 )); then
    _retmux_commands
    return
  fi
  IFS= read -r usage < <(_retmux_usage "$1")
  [[ -n $usage ]] || return
  usage=${usage#* }
  [[ $usage == \(* ]] && usage=${usage#*) }
  _retmux_args "$usage" "$@"
}

_retmux() {
  # Never a program that the line names by its path: Tab must not run ./tmux.
  local prog=retmux cur='' keep quote='' lead='' usage word rest start i words=() server=()
  local IFS=$' \t\n'
  COMPREPLY=()
  # The name of a file after > or <.
  if [[ ${COMP_WORDS[COMP_CWORD]} == *[\<\>] || ${COMP_WORDS[COMP_CWORD - 1]} == *[\<\>] ]]; then
    _retmux_files default
    return
  fi

  # bash splits a word at a : or =. Join the parts that have no space between them on the line.
  rest=${COMP_LINE:0:COMP_POINT}
  for (( i = 0; i <= COMP_CWORD; i++ )); do
    start=${rest#"${rest%%[![:space:]]*}"}
    word=${COMP_WORDS[i]}
    (( i == COMP_CWORD )) && word=$start
    if (( i > 0 )) && [[ $start != "$rest" ]]; then
      words+=("${cur//[\"\'\\]/}")
      cur=
    fi
    cur+=$word
    rest=${start:${#word}}
  done
  # $2 is the part that readline replaces.
  keep=${cur%"$2"}
  [[ $keep == *[\"\'] ]] && quote=1
  keep=${keep//[\"\'\\]/}
  cur=${cur//[\"\'\\]/}
  words+=("$cur")

  [[ ${words[0]##*/} == tmux ]] && prog=tmux
  usage=$(command "$prog" -h 2>&1)
  usage=${usage#*usage: * }
  _retmux_args "${usage%\[command *} command argument ..." "${words[@]}"
}

# bash 3.2 has no compopt: there each value with nothing to offer gets the names of files.
if type compopt >/dev/null 2>&1; then
  complete -F _retmux retmux tmux
else
  complete -o default -F _retmux retmux tmux
fi
