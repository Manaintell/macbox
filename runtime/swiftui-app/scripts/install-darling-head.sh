#!/bin/bash
# Replace the June Darling debs' files with a Darling HEAD build (DESTDIR install tarball), reset the prefix.
# usage: r-headinstall.sh <url of darling-head.tgz>
set -x
t0=$(date +%s)
timeout 60 darling shutdown </dev/null >/dev/null 2>&1; sudo pkill -9 darlingserver; sleep 1
curl -sSf -o /tmp/darling-head.tgz "$1" || exit 1
ls -la /tmp/darling-head.tgz
sudo tar xzf /tmp/darling-head.tgz -C / --no-same-owner --no-overwrite-dir && rm /tmp/darling-head.tgz
sudo chown root:root /usr/bin/darling && sudo chmod 4755 /usr/bin/darling   # setuid root, as the deb installs it
sudo rm -rf $HOME/.darling $HOME/.darling.workdir
timeout 180 darling shell true </dev/null >/dev/null 2>&1; echo boot=$?
darling shell sw_vers </dev/null 2>&1
ls /usr/libexec/darling/System/Library/Frameworks/SwiftUI.framework/Versions/A/ /usr/libexec/darling/usr/lib/swift | head -60 | tr '\n' ' '
file /usr/libexec/darling/usr/lib/swift/libswiftCore.dylib
echo took $(( $(date +%s)-t0 ))s
