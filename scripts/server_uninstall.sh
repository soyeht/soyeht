#!/bin/sh
# Removes what install.sh put on this machine.
#
#   ~/.local/lib/soyeht-next/uninstall.sh [--delete-data [--yes]] [--keep-linger]
#
# It runs `soyeht uninstall`, which stops and unregisters the engine and the supervisor (ending the
# terminals they hold), then removes the programs and the `soyeht` link, and turns lingering off
# again when install.sh turned it on. Your data stays unless --delete-data asks for it.
set -eu

fail() {
    echo "soyeht uninstall: $*" >&2
    exit 1
}

data=""
linger=restore
while [ $# -gt 0 ]; do
    case "$1" in
    --delete-data | --yes) data="$data $1" ;;
    --keep-linger) linger=keep ;;
    -h | --help)
        sed -n '2,8p' "$0" | sed 's/^# \{0,1\}//'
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

# A refused or cancelled --delete-data leaves the programs in place, so it can be run again.
# $data holds only the two flags accepted above, so it is split on purpose.
"$programs/soyeht" uninstall $data >/dev/null ||
    fail "'soyeht uninstall' failed (see above); the programs were left in place"

if [ -f "$programs/.linger-turned-on" ] && [ "$linger" = restore ]; then
    user=$(id -un)
    if loginctl disable-linger --no-ask-password "$user" 2>/dev/null; then
        echo "Turned lingering off again, which the install had turned on. If other services of this"
        echo "account must outlive its last session: loginctl enable-linger"
    else
        echo "Lingering is still on, which the install had turned on. An administrator turns it off with:" >&2
        echo "    sudo loginctl disable-linger \"$user\"" >&2
    fi
fi

link="$prefix/bin/soyeht"
if [ -L "$link" ] && [ "$(readlink "$link")" = "../lib/soyeht-next/soyeht" ]; then
    rm -f "$link"
fi
rm -rf "$programs"
echo "Removed Soyeht's programs from $programs."
case " $data " in
*" --delete-data "*) ;;
*) echo "Your data was kept; delete it by hand, or install again and uninstall with --delete-data." ;;
esac
