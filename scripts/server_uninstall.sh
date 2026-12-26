#!/bin/sh
# Removes what install.sh put on this machine.
#
#   ~/.local/lib/soyeht-next/uninstall.sh [--delete-data [--delete-projects] [--yes]] [--keep-linger]
#
# It runs `soyeht uninstall`, which stops and unregisters the engine and the supervisor (ending the
# terminals they hold), then removes the programs, the `soyeht` link and the folders install.sh made
# for them once they are empty, and turns lingering off again when install.sh turned it on. Your
# data stays unless --delete-data asks for it.
set -eu
# With CDPATH set, `cd` prints the folder it goes to, which would end up in the path below.
unset CDPATH

fail() {
    echo "soyeht uninstall: $*" >&2
    exit 1
}

data=""
linger=restore
while [ $# -gt 0 ]; do
    case "$1" in
    --delete-data | --delete-projects | --yes) data="$data $1" ;;
    --keep-linger) linger=keep ;;
    -h | --help)
        sed -n '2,9p' "$0" | sed 's/^# \{0,1\}//'
        exit 0
        ;;
    *) fail "unknown option $1 (see --help)" ;;
    esac
    shift
done

[ "$(id -u)" -ne 0 ] || fail "run this as the account that installed Soyeht, not as root"
# install.sh puts this script in PREFIX/lib/soyeht-next: from anywhere else, nothing is deleted.
programs=$(cd "$(dirname "$0")" && pwd)
case "$programs" in
*/lib/soyeht-next) ;;
*) fail "this script is not in an installed lib/soyeht-next folder; nothing was changed" ;;
esac
prefix=${programs%/lib/soyeht-next}

# A refused or cancelled --delete-data, or a hand-over from a Soyeht terminal, leaves the
# programs in place. $data holds only the flags accepted above, so it is split on purpose.
status=0
output=$("$programs/soyeht" --profile prod uninstall $data) || status=$?
if [ -n "$output" ]; then
    printf '%s\n' "$output"
fi
if [ "$status" -ne 0 ]; then
    fail "'soyeht uninstall' failed (see above); the programs were left in place"
fi
case "$output" in
*'"handedOver": true'*)
    echo "The programs stay for that run; run the same command again from a terminal outside Soyeht to remove them." >&2
    exit 0
    ;;
*'"dataDeleted":'*) ;;
*) fail "'soyeht uninstall' did not finish here; the programs were left in place" ;;
esac

if [ -f "$programs/.linger-turned-on" ] && [ "$linger" = restore ]; then
    user=$(id -un)
    if loginctl disable-linger --no-ask-password "$user" 2>/dev/null; then
        echo "Turned lingering off again, which this install had turned on. Lingering is the account's,"
        echo "not this folder's: if another install or service of this account must outlive its last"
        echo "session, turn it on again with: loginctl enable-linger"
    else
        echo "Lingering is still on, which the install had turned on. An administrator turns it off with:" >&2
        echo "    sudo loginctl disable-linger \"$user\"" >&2
    fi
fi

# Read before the folder that holds the markers goes.
made_bin=no made_lib=no made_prefix=no
[ ! -f "$programs/.made-bin" ] || made_bin=yes
[ ! -f "$programs/.made-lib" ] || made_lib=yes
[ ! -f "$programs/.made-prefix" ] || made_prefix=yes

link="$prefix/bin/soyeht"
if [ -L "$link" ] && [ "$(readlink "$link")" = "../lib/soyeht-next/soyeht" ]; then
    rm -f "$link"
fi
rm -rf "$programs"
# The folders install.sh made, when nothing else is in them by now (rmdir takes an empty one only).
[ "$made_bin" = no ] || rmdir "$prefix/bin" 2>/dev/null || :
[ "$made_lib" = no ] || rmdir "$prefix/lib" 2>/dev/null || :
[ "$made_prefix" = no ] || rmdir "$prefix" 2>/dev/null || :
echo "Removed Soyeht's programs from $programs."
case " $data " in
*" --delete-data "*) ;;
*) echo "Your data was kept; delete it by hand, or install again and uninstall with --delete-data." ;;
esac
