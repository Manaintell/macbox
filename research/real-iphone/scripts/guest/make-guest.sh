#!/usr/bin/env bash
# make-guest.sh OUTDIR - build the arm64 test guest (initramfs with CoreMark + init) and fetch a
# Debian arm64 kernel. Needs gcc-aarch64-linux-gnu, git, curl, cpio. No Apple files.
set -euo pipefail
HERE=$(cd "$(dirname "$0")" && pwd)
OUT="${1:?OUTDIR}"; mkdir -p "$OUT"; OUT=$(realpath "$OUT"); cd "$OUT"
COREMARK_SHA=${COREMARK_SHA:-1f483d5b8316753a742cbf5590caf5bd0a4e4777}   # eembc/coremark main
KERNEL_URL=${KERNEL_URL:-https://deb.debian.org/debian/dists/trixie/main/installer-arm64/current/images/netboot/debian-installer/arm64/linux}
[ -d coremark ] || { git init -q coremark; git -C coremark remote add origin https://github.com/eembc/coremark.git; }
git -C coremark fetch -q --depth 1 origin "$COREMARK_SHA" && git -C coremark checkout -q FETCH_HEAD
CMSRC="coremark/core_list_join.c coremark/core_main.c coremark/core_matrix.c coremark/core_state.c coremark/core_util.c coremark/posix/core_portme.c"
CMF='-O2 -DPERFORMANCE_RUN=1 -DFLAGS_STR="\"-O2 -static\"" -Icoremark -Icoremark/posix'
eval aarch64-linux-gnu-gcc $CMF -static -o coremark-arm64 $CMSRC
eval gcc $CMF -static -o coremark-x86 $CMSRC
aarch64-linux-gnu-gcc -O2 -static -o init-arm64 "$HERE/init.c"
rm -rf root && mkdir -p root/proc root/sys root/dev root/tmp && cp init-arm64 root/init && cp coremark-arm64 root/coremark
(cd root && find . | cpio -o -H newc 2>/dev/null | gzip -1 > ../initramfs.cpio.gz)
[ -s linux ] || curl -fsSL -o linux "$KERNEL_URL"
sha256sum linux initramfs.cpio.gz coremark-arm64 coremark-x86
echo "coremark at $(git -C coremark rev-parse HEAD)"
