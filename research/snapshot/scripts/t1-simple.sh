# T1: CRIU on a trivial process (counter loop), as root
set -x
criu check -v4 --log-file /tmp/check.log; echo check_rc=$?; grep -E "Error|Warn" /tmp/check.log | head -20
for f in mnt_id mem_dirty_track aio_remap timerfd tun userns fdinfo_lock seccomp_suspend seccomp_filters loginuid cgroupns autofs tcp_half_closed compat_cr sk_unix_file get_task_size pidfd_store ns_pid ns_get_userns ns_get_parent memfd_hugetlb network_lock_nftables sockopt_buf_lock move_mount_set_group openat2 ptrace_get_rseq_conf ipv6_freebind membarrier_registration_check; do printf "%-28s " $f; criu check --feature $f >/tmp/f.log 2>&1 && echo OK || (tail -1 /tmp/f.log); done
rm -rf /tmp/t1 && mkdir -p /tmp/t1
setsid sh -c 'i=0; while :; do i=$((i+1)); echo $i > /tmp/t1/count; sleep 0.2; done' </dev/null >/dev/null 2>&1 &
sleep 1; P=$(pgrep -f "while :; do i=" | head -1); echo pid=$P count=$(cat /tmp/t1/count)
mkdir -p /tmp/t1/img
t0=$(date +%s%N); criu dump -t $P -D /tmp/t1/img --shell-job -v4 -o dump.log; echo dump_rc=$? ms=$(( ($(date +%s%N)-t0)/1000000 ))
grep -E "Error|Warn" /tmp/t1/img/dump.log | head -20
ls -la /tmp/t1/img | head; du -sh /tmp/t1/img
t0=$(date +%s%N); criu restore -D /tmp/t1/img --shell-job -d -v4 -o restore.log; echo restore_rc=$? ms=$(( ($(date +%s%N)-t0)/1000000 ))
grep -E "Error|Warn" /tmp/t1/img/restore.log | head -20
sleep 1; cat /tmp/t1/count; sleep 1; cat /tmp/t1/count; pgrep -af "while :"
