#!/bin/sh
# Installs the engine programs of Soyeht on a machine with no screen (contract 22, ADR 0121).
#
#   ./install.sh [--prefix DIR] [--no-service]
#
# It needs no root and no window. It copies the programs into DIR/lib/soyeht-next (default DIR:
# ~/.local), links `soyeht` into DIR/bin, and registers the engine and the supervisor to start at
# login (`soyeht service install`, ADR 0114). On Linux it then asks for the account to linger, so
# that they keep running after the last logout; when the system wants an administrator for that, it
# prints the one command to run and goes on. Run it again to upgrade: the programs are replaced
# beside the old ones, and a running engine keeps the file it has until it is restarted.
set -eu
# With CDPATH set, `cd` prints the folder it goes to, which would end up in the path below.
unset CDPATH

here=$(cd "$(dirname "$0")" && pwd)
prefix="${HOME:?HOME is not set}/.local"
register=yes

fail() {
    echo "soyeht install: $*" >&2
    exit 1
}

while [ $# -gt 0 ]; do
    case "$1" in
    --prefix)
        [ $# -ge 2 ] || fail "--prefix needs a folder"
        prefix="$2"
        shift 2
        ;;
    --no-service)
        register=no
        shift
        ;;
    -h | --help)
        sed -n '2,11p' "$0" | sed 's/^# \{0,1\}//'
        exit 0
        ;;
    *) fail "unknown option $1 (see --help)" ;;
    esac
done

[ "$(id -u)" -ne 0 ] || fail "run this as the account that will use Soyeht, not as root: the programs and the login services belong to one account"
case "$prefix" in
/*) ;;
*) fail "--prefix must be an absolute folder" ;;
esac
[ -d "$here/programs" ] || fail "no programs folder beside this script: unpack the whole archive"

# The programs must start here before anything installed is touched: a build for another
# architecture, or one that needs a newer C library, must not replace a working install.
"$here/programs/soyeht" version >/dev/null || fail "the programs do not run on this machine; nothing was changed"

programs="$prefix/lib/soyeht-next"
upgrade=no
[ -e "$programs/soyeht-engine" ] && upgrade=yes
made_prefix=no made_lib=no made_bin=no
[ -d "$prefix" ] || made_prefix=yes
[ -d "$prefix/lib" ] || made_lib=yes
[ -d "$prefix/bin" ] || made_bin=yes
mkdir -p "$programs" "$prefix/bin"
# What uninstall.sh takes away again, if empty by then: only the folders made here.
[ "$made_prefix" = no ] || : >"$programs/.made-prefix"
[ "$made_lib" = no ] || : >"$programs/.made-lib"
[ "$made_bin" = no ] || : >"$programs/.made-bin"
for source in "$here"/programs/*; do
    name=$(basename "$source")
    # Written under a name of its own and renamed over the old one, so a program that runs is
    # never half replaced.
    cp "$source" "$programs/.$name.new"
    chmod 755 "$programs/.$name.new"
    mv -f "$programs/.$name.new" "$programs/$name"
done
# Linked under a name of its own and renamed over the old link. A folder in the way would take the
# link into itself (mv puts a file in a folder it is given), so it stops here instead.
[ ! -d "$prefix/bin/soyeht" ] || fail "$prefix/bin/soyeht is a folder; move it away and run this again"
rm -f "$prefix/bin/.soyeht.new"
ln -s "../lib/soyeht-next/soyeht" "$prefix/bin/.soyeht.new"
mv -f "$prefix/bin/.soyeht.new" "$prefix/bin/soyeht"

"$programs/soyeht" version >/dev/null || fail "the installed programs do not run on this machine"
echo "Installed the programs in $programs and linked $prefix/bin/soyeht"

if [ "$register" = yes ]; then
    "$programs/soyeht" service install --programs "$programs" >/dev/null ||
        fail "the login services were not registered; run '$prefix/bin/soyeht service install' in a login session of this account"
    echo "Registered the engine and the supervisor to start at login, and started them."
    if [ "$upgrade" = yes ]; then
        echo "Upgrade: a running engine keeps its old build until: soyeht service stop && soyeht service start"
    fi
    # Lingering keeps what was just registered running after the last logout.
    if [ "$(uname -s)" = Linux ] && command -v loginctl >/dev/null 2>&1; then
        user=$(id -un)
        if ! loginctl show-user "$user" --property=Linger 2>/dev/null | grep -qx 'Linger=yes'; then
            if loginctl enable-linger --no-ask-password "$user" 2>/dev/null; then
                # What uninstall.sh puts back: only the lingering this install turned on.
                : >"$programs/.linger-turned-on"
            else
                echo "The programs stop when this account's last session ends. To keep them running, an" >&2
                echo "administrator runs this once:" >&2
                echo '    sudo loginctl enable-linger "$USER"' >&2
            fi
        fi
    fi
fi

case ":$PATH:" in
*":$prefix/bin:"*) ;;
*)
    if [ "$prefix" = "$HOME/.local" ]; then
        echo "Note: $prefix/bin is not on this login's PATH; a client finds soyeht there anyway (soyeht connect)."
    else
        echo "Note: $prefix/bin is not on this login's PATH, and a client looks for soyeht in ~/.local/bin only:"
        echo "link it there (ln -s $prefix/bin/soyeht ~/.local/bin/soyeht) or put $prefix/bin on the PATH of a login."
    fi
    ;;
esac
echo "Done. From the computer you work on, add this machine in Soyeht:"
echo "https://github.com/soyeht/soyeht/blob/main/docs/server.md"
echo "To remove Soyeht from this machine later: $programs/uninstall.sh"
