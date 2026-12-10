#!/usr/bin/env bash
# probe-vphone.sh - can this sandbox host the vphone iOS VM? Run it INSIDE a fresh sandbox.
#
#   probe-vphone.sh            human-readable report, exit 0 if every hard requirement passes
#   probe-vphone.sh --json     one JSON object on stdout (same exit status)
#
# The checks are the probe recommended in docs/research/sandbox-templates.md ("Recommendation"),
# against the requirements in docs/research/vphone-linux.md:23,59,63 and
# docs/research/vphone-ios-runner.md:9,11,21:
#   hard:  /dev/vhost-vsock read/write (or a vsock-uds QEMU, which this probe cannot see),
#          AF_VSOCK sockets allowed (seccomp), >= 8 CPUs, >= 16 GiB RAM, /dev/shm >= 8 GiB,
#          vm.max_map_count >= 1048576, >= 100 GiB free disk to create a VM (vphone-linux SETUP)
#   info:  /dev/kvm (useless for vphone on x86: its KVM path needs Apple Silicon + a patched
#          kernel), architecture, whether `modprobe vhost_vsock` works (needs root).
#
# It never starts QEMU or touches Apple files. Exit: 0 = all hard checks pass, 1 = at least one
# fails, 2 = usage error.

set -uo pipefail

JSON=0
case "${1:-}" in
  --json) JSON=1 ;;
  '') ;;
  -h|--help) sed -n '2,18p' "$0"; exit 0 ;;
  *) echo "usage: $0 [--json]" >&2; exit 2 ;;
esac

fail=0
declare -a keys=() vals=() oks=()
check() { # name value ok(1/0/-)
  keys+=("$1"); vals+=("$2"); oks+=("$3")
  [ "$3" = 0 ] && fail=1
  return 0
}

arch="$(uname -m)"
check arch "$arch" -

if [ -c /dev/vhost-vsock ] && [ -r /dev/vhost-vsock ] && [ -w /dev/vhost-vsock ]; then
  check vhost_vsock "rw" 1
else
  # Try to load it (works only as root on a kernel with CONFIG_VHOST_VSOCK=m).
  if [ "$(id -u)" = 0 ] && command -v modprobe >/dev/null 2>&1 && modprobe vhost_vsock 2>/dev/null \
     && [ -c /dev/vhost-vsock ]; then
    check vhost_vsock "loaded by modprobe" 1
  else
    check vhost_vsock "missing" 0
  fi
fi

# AF_VSOCK = 40; Docker's default seccomp profile blocks it (vphone-ios-runner.md:21).
if command -v python3 >/dev/null 2>&1; then
  if python3 -I -c 'import socket; socket.socket(40, socket.SOCK_STREAM).close()' 2>/dev/null; then
    check af_vsock "allowed" 1
  else
    check af_vsock "blocked" 0
  fi
else
  check af_vsock "unknown (no python3)" 0
fi

cpus="$(nproc 2>/dev/null || echo 0)"
check cpus "$cpus" "$([ "$cpus" -ge 8 ] && echo 1 || echo 0)"

mem_mib="$(awk '/MemTotal/ { printf "%d", $2 / 1024 }' /proc/meminfo 2>/dev/null || echo 0)"
check mem_mib "${mem_mib:-0}" "$([ "${mem_mib:-0}" -ge 16000 ] && echo 1 || echo 0)"

shm_mib="$(df -Pm /dev/shm 2>/dev/null | awk 'NR==2 { print $4 }')"
shm_mib="${shm_mib:-0}"
check shm_free_mib "$shm_mib" "$([ "$shm_mib" -ge 8192 ] && echo 1 || echo 0)"

mmc="$(cat /proc/sys/vm/max_map_count 2>/dev/null || echo 0)"
check max_map_count "$mmc" "$([ "$mmc" -ge 1048576 ] && echo 1 || echo 0)"

disk_gib="$(df -Pk "${HOME:-/}" 2>/dev/null | awk 'NR==2 { printf "%d", $4 / 1048576 }')"
disk_gib="${disk_gib:-0}"
check disk_free_gib "$disk_gib" "$([ "$disk_gib" -ge 100 ] && echo 1 || echo 0)"

if [ -e /dev/kvm ]; then check kvm "present (does not accelerate vphone unless Apple Silicon + linux-aurora-kvm)" -
else check kvm "absent (TCG only)" -; fi

if [ "$JSON" = 1 ]; then
  printf '{'
  for i in "${!keys[@]}"; do
    [ "$i" -gt 0 ] && printf ','
    v="${vals[$i]//\\/\\\\}"; v="${v//\"/\\\"}"
    printf '"%s":{"value":"%s","ok":"%s"}' "${keys[$i]}" "$v" "${oks[$i]}"
  done
  printf ',"vphone_fits":%s}\n' "$([ "$fail" = 0 ] && echo true || echo false)"
else
  for i in "${!keys[@]}"; do
    case "${oks[$i]}" in 1) s=" ok " ;; 0) s="FAIL" ;; *) s="info" ;; esac
    printf '[%s] %-14s %s\n' "$s" "${keys[$i]}" "${vals[$i]}"
  done
  if [ "$fail" = 0 ]; then
    echo "vphone: hard requirements met. Next: a TCG boot with SMP=8 MEM=6G (scripts/vphone-setup.sh)."
  else
    echo "vphone: does NOT fit this sandbox. Use it for builds/orchestration; run vphone on a dedicated host (docs/DEPLOY.md)."
  fi
fi
exit "$fail"
