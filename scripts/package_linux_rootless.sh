#!/bin/bash
# Builds the Linux packages in an Ubuntu 22.04 userland, with no root (ADR 0121).
#
#   scripts/package_linux_rootless.sh [--format deb|appimage|server|all]
#
# A program needs the glibc of the machine that built it, and `package_linux.py` refuses more than
# Ubuntu 22.04's. This script makes that machine: it unpacks the Ubuntu 22.04 base image into
# `$SOYEHT_PACKAGE_BASE` (default `~/.cache/soyeht-package-base`, one per architecture of the
# host), installs the build libraries in it with `apt` inside a user namespace (`bwrap`), copies
# the committed sources (`git archive HEAD`, never local changes) and runs `package_linux.py`
# there. The packages land in `dist/`. The first run downloads about 1.5 GB and builds from
# scratch; later runs reuse the toolchain and the build folder.
#
# Needs `bwrap` (bubblewrap), `curl`, `git`, `tar` and `sha256sum` on the host. Build on the
# architecture you want a package for. The build jobs are the smaller of the CPU count and half
# the memory in GB, at least one; set `SOYEHT_PACKAGE_JOBS` to override that.
set -euo pipefail

# The build jobs: the smaller of the CPU count and half the memory in GB, at least one. The
# arguments are for the tests, which pass the two numbers instead of reading the host.
default_jobs() {
    local cpus="${1:-$(nproc 2>/dev/null || getconf _NPROCESSORS_ONLN 2>/dev/null || echo 1)}"
    local memory_kb="${2:-$(awk '/^MemTotal:/ {print $2}' /proc/meminfo 2>/dev/null)}"
    local memory_jobs=$((${memory_kb:-0} / 1024 / 1024 / 2))
    local jobs=$cpus
    if ((memory_jobs < jobs)); then
        jobs=$memory_jobs
    fi
    if ((jobs < 1)); then
        jobs=1
    fi
    printf '%s\n' "$jobs"
}

# A test sources this file for `default_jobs`; the build does not run then.
if [[ "${BASH_SOURCE[0]}" != "$0" ]]; then
    return 0
fi

# Every download fails instead of hanging: a connect timeout, an abort when the transfer stays
# below 1 KiB/s for a minute, and three retries with a short pause.
curl_options=(
    --connect-timeout 15
    --speed-limit 1024
    --speed-time 60
    --retry 3
    --retry-delay 2
)
if curl --retry-connrefused --version >/dev/null 2>&1; then
    curl_options+=(--retry-connrefused)
fi
curl_options_text="${curl_options[*]}"

root="$(cd "$(dirname "$0")/.." && pwd)"
base="${SOYEHT_PACKAGE_BASE:-$HOME/.cache/soyeht-package-base}"
jobs="${SOYEHT_PACKAGE_JOBS:-$(default_jobs)}"
echo "package_linux_rootless: building with $jobs jobs"
case "$(uname -m)" in
x86_64) arch=amd64 ;;
aarch64 | arm64) arch=arm64 ;;
*) echo "package_linux_rootless: unsupported architecture $(uname -m)" >&2; exit 2 ;;
esac
release_url="https://cdimage.ubuntu.com/ubuntu-base/releases/22.04/release"
tarball="ubuntu-base-22.04.5-base-$arch.tar.gz"
rootfs="$base/$arch/root"
# The downloaded AppImage runtime lives beside the userland, not in the sources that are
# replaced on every run.
cache="$base/$arch/cache"
mkdir -p "$base/$arch" "$cache"

packages="build-essential curl ca-certificates git pkg-config cmake clang libclang-dev python3
 squashfs-tools binutils xz-utils libwayland-dev libx11-dev libxcb1-dev libxkbcommon-dev
 libxkbcommon-x11-dev libxcursor-dev libxrandr-dev libxi-dev libfontconfig-dev libfreetype-dev
 libssl-dev libasound2-dev"
packages="${packages//$'\n'/}"

# Runs a command as the user namespace's root inside the Ubuntu userland.
inside() {
    bwrap --unshare-user --uid 0 --gid 0 --bind "$rootfs" / --dev /dev --proc /proc --tmpfs /tmp \
        --bind "$cache" /cache --ro-bind /etc/resolv.conf /etc/resolv.conf \
        --setenv HOME /root --setenv TMPDIR /tmp \
        --setenv PATH /root/.cargo/bin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin \
        --chdir / "$@"
}

# Written last: a userland whose installation was interrupted is made again from the start.
ready="$rootfs/.soyeht-ready"
if [[ ! -f "$ready" ]]; then
    curl -fsSL "${curl_options[@]}" -o "$base/$arch/$tarball" "$release_url/$tarball"
    curl -fsSL "${curl_options[@]}" -o "$base/$arch/SHA256SUMS" "$release_url/SHA256SUMS"
    (cd "$base/$arch" && grep " \*\?$tarball\$" SHA256SUMS | sha256sum -c -)
    rm -rf "${rootfs:?}"
    mkdir -p "$rootfs"
    tar -xzf "$base/$arch/$tarball" -C "$rootfs"
    mkdir -p "$rootfs/root"
    # apt drops to a user the namespace does not have; one root is all it maps. Its own status is
    # not asked: some packages are configured only by the `dpkg` after it, and the last line
    # says whether all of them are there and none is half installed.
    inside /bin/sh -c "echo 'APT::Sandbox::User \"root\";' > /etc/apt/apt.conf.d/99sandbox
        apt-get update -qq
        DEBIAN_FRONTEND=noninteractive apt-get install -y -qq --no-install-recommends $packages
        dpkg --configure -a && dpkg -s $packages >/dev/null && test -z \"\$(dpkg --audit)\""
    touch "$ready"
fi

mkdir -p "$rootfs/cache"
# The committed sources, in a folder of their own for every run.
sources="$rootfs/src"
rm -rf "${sources:?}"
mkdir -p "$sources"
git -C "$root" archive HEAD | tar -x -C "$sources"
epoch="$(git -C "$root" log -1 --format=%ct)"
commit="$(git -C "$root" rev-parse --short=9 HEAD)"

cat >"$rootfs/package-in-root.sh" <<'INSIDE'
#!/bin/sh
set -eu
if [ ! -x /root/.cargo/bin/rustup ]; then
    curl -sSf $CURL_OPTIONS https://sh.rustup.rs | sh -s -- -y --profile minimal --default-toolchain none >/dev/null
fi
mkdir -p /build
cd /src
# The script is plain `python3`, not `uv run python`: it imports only the standard library, and
# the Ubuntu base has no `uv`.
exec python3 scripts/package_linux.py --engine-target /build/engine --desktop-target /build/desktop \
    --out /src/dist --cache /cache "$@"
INSIDE
inside --setenv SOURCE_DATE_EPOCH "$epoch" --setenv SOYEHT_BUILD_COMMIT "$commit" \
    --setenv CURL_OPTIONS "$curl_options_text" --setenv CARGO_BUILD_JOBS "$jobs" \
    /bin/sh /package-in-root.sh "$@"

mkdir -p "$root/dist"
cp -f "$sources"/dist/soyeht-* "$root/dist/"
ls -l "$root/dist"
