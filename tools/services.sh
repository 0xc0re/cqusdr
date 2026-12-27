#!/usr/bin/env bash
# Keeps a station running as services of your own user, without root: the server, the
# program that has the radio, captions, and a look twice a minute whether they do their
# work. They start with the computer and stay when you log out.
#
#   tools/services.sh show    [options]   print them and change nothing
#   tools/services.sh try     [options]   run them until the computer restarts
#   tools/services.sh install [options]   run them now and from now on
#   tools/services.sh remove  [--name X]  the way back: stop them and take them away
#   tools/services.sh stop | start        for a while, all of them [--name X]
#
#   --program FILE         the server (this folder's target/release/cqusdr)
#   --data FOLDER          its settings (this folder's data)
#   --listen ADDRESS:PORT  where browsers and proxies come (127.0.0.1:8095)
#   --history-gb N         for going back in time (1.5)
#   --memory N             most memory for the server and its programs (6G)
#   --decoders FOLDER      programs that tools/programs.sh made
#   --radio ADDRESS        as cqusdr takes it (127.0.0.1:4590:4591), or "settings" when
#                          the server starts the radio's program itself
#   --radio-program "..."  what runs beside it (scripts/radio.sh run), or "none"
#   --speech-program "..." the same for captions (none), such as "scripts/speech.sh run"
#   --speech ADDRESS:PORT  where that answers (127.0.0.1:8178)
#   --instead-of "UNITS"   stop these services of yours first
#   --name NAME            what they are called: NAME-server and so on (cqusdr)
#
# Nothing else is touched: not your data, not the program, not containers with other names.
set -euo pipefail

fail() { echo "services.sh: $*" >&2; exit 1; }

root=$(realpath "$(dirname "$0")/..")
[[ $(id -u) != 0 ]] || fail "run it as the user the station belongs to, not as root"
command=${1:-}; [[ $# -eq 0 ]] || shift
name=cqusdr program=$root/target/release/cqusdr data=$root/data listen=127.0.0.1:8095 history=1.5 memory=6G decoders=
radio=127.0.0.1:4590:4591 radio_program="scripts/radio.sh run" speech_program=none speech=127.0.0.1:8178 instead=
while [[ $# -gt 0 ]]; do
    [[ $# -ge 2 ]] || fail "$1 needs a value"
    # They go into files that give some characters a meaning of their own.
    [[ $2 =~ ^[A-Za-z0-9\ _./:=,@+-]*$ ]] || fail "$1 may not have such characters in it: $2"
    case $1 in
        --program) program=$(realpath "$2") ;;
        --data) data=$(realpath "$2") ;;
        --decoders) decoders=$(realpath "$2") ;;
        --listen) listen=$2 ;;
        --history-gb) history=$2 ;;
        --memory) memory=$2 ;;
        --radio) radio=$2 ;;
        --radio-program) radio_program=$2 ;;
        --speech-program) speech_program=$2 ;;
        --speech) speech=$2 ;;
        --instead-of) instead=$2 ;;
        --name) name=$2 ;;
        *) fail "unknown option $1" ;;
    esac
    shift 2
done
[[ $name =~ ^[a-z][a-z0-9-]*$ ]] || fail "a name has small letters, digits and dashes"
for path in "$root" "$program" "$data" "$decoders"; do [[ $path != *' '* ]] || fail "a folder with a space in its name won't do: $path"; done
[[ $radio != settings ]] || radio_program=none
[[ $speech_program != none ]] || speech=none
lasting=${XDG_CONFIG_HOME:-$HOME/.config}/systemd/user passing=${XDG_RUNTIME_DIR:?log in properly first}/systemd/user
units=("$name"-{server,radio,speech,watch}.service "$name-watch.timer")

# A relative name means a file here, as when typed in this folder.
here() { if [[ $1 == /* || ! -e $root/${1%% *} ]]; then echo "$1"; else echo "$root/$1"; fi; }

parts() {
    echo server
    [[ $radio_program == none ]] || echo radio
    [[ $speech_program == none ]] || echo speech
}
unit() {
    local command=$radio_program
    [[ $1 != speech.service ]] || command=$speech_program
    sed -e "s|@SERVER@|$program --radio $radio --listen $listen --history-gb $history --data $data|" -e "s|@COMMAND@|$(here "$command")|" \
        -e "s|@NAME@|$name|g" -e "s|@ROOT@|$root|g" -e "s|@PATH@|${decoders:+$decoders:}/usr/local/bin:/usr/bin:/bin|" \
        -e "s|@MEMORY@|$memory|" -e "s|@LISTEN@|$listen|" -e "s|@SPEECH@|$speech|" "$root/tools/services/$1"
}
files() { parts | sed 's/$/.service/'; echo watch.service; echo watch.timer; }

show() { for file in $(files); do echo "# --- $name-$file"; unit "$file"; echo; done; }

there() { local file; for file in "${units[@]}"; do [[ ! -e $1/$file ]] || echo "$file"; done; }

remove() {
    local all file lasted=
    mapfile -t all < <(there "$lasting"; there "$passing")
    [[ -z $(there "$lasting") ]] || lasted=yes
    [[ ${#all[@]} -gt 0 ]] || { echo "there are no services called $name-..."; return; }
    # The one that starts the others again goes first.
    systemctl --user stop "$name-watch.timer" "$name-watch.service" 2>/dev/null || true
    systemctl --user stop "${all[@]}"
    systemctl --user clean --what=runtime "$name-watch.service" 2>/dev/null || true
    systemctl --user disable "${all[@]}" 2>/dev/null || true
    for file in "${units[@]}"; do rm -f -- "${lasting:?}/${file:?}" "${passing:?}/${file:?}"; done
    systemctl --user daemon-reload
    systemctl --user reset-failed "${all[@]}" 2>/dev/null || true
    echo "They are stopped and gone. The data in its folder is as it was."
    [[ -z $lasted ]] || echo "Your other services still run when you are logged out. If there are none: loginctl disable-linger"
}

install() {
    local into=$1 file enabled=() old
    read -ra old <<<"$instead"
    # What a timer starts goes with it.
    for file in "${old[@]}"; do [[ $file != *.timer ]] || instead+=" ${file%.timer}.service"; done
    [[ -x $program ]] || fail "there is no $program; build it first, or name it with --program"
    [[ -d $data ]] || fail "there is no folder $data"
    [[ -z $(there "$lasting"; there "$passing") ]] || fail "there are services called $name-... already; tools/services.sh remove takes them away"
    for file in "${units[@]}"; do
        # One made with systemd-run would hide ours.
        [[ $(systemctl --user show "$file" --property LoadState --value) == not-found || " $instead " == *" $file "* ]] ||
            fail "$file is there already, made in another way; add it to --instead-of to stop it first"
    done
    # Said before anything is stopped, so that a mistake costs nothing.
    [[ ${#old[@]} -gt 0 ]] || ! (exec 3<>"/dev/tcp/${listen%:*}/${listen##*:}") 2>/dev/null ||
        fail "something answers at $listen already; stop it first, or name its service with --instead-of"
    [[ ${#old[@]} -eq 0 ]] || systemctl --user stop "${old[@]}"
    for file in "${old[@]}"; do [[ $file != *.timer ]] || systemctl --user stop "${file%.timer}.service" 2>/dev/null || true; done
    mkdir -p "$into"
    for file in $(files); do unit "$file" >"$into/$name-$file"; done
    systemctl --user daemon-reload
    for file in $(parts); do enabled+=("$name-$file.service"); done
    if [[ $into == "$lasting" ]]; then
        systemctl --user enable --now "${enabled[@]}" "$name-watch.timer"
        # Or they would start when you log in and end when you log out.
        loginctl enable-linger || echo "They end when you log out. This keeps them: sudo loginctl enable-linger $USER" >&2
    else
        systemctl --user start "${enabled[@]}" "$name-watch.timer"
    fi
    echo "They run. How they are: systemctl --user status '$name-*'"
    echo "What they say:          journalctl --user --unit '$name-*' --follow"
    echo "The way back:           tools/services.sh remove$([[ $name == cqusdr ]] || echo " --name $name")"
}

case $command in
    show) show ;;
    try) install "$passing" ;;
    install) install "$lasting" ;;
    remove) remove ;;
    stop | start)
        mapfile -t all < <({ there "$lasting"; there "$passing"; } | grep -v -- '-watch.service$')
        [[ ${#all[@]} -gt 0 ]] || fail "there are no services called $name-..."
        systemctl --user "$command" "${all[@]}" ;;
    *) fail "use: show, try, install, remove, stop or start" ;;
esac
