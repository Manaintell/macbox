#!/bin/bash
# Shallow-clone Darling at the tag matching the installed debs, then init (shallow) only the
# submodules that the SDK header symlinks point into.
set -u
cd ~ && s=$(date +%s)
[ -d dt ] || git clone -q --depth 1 --branch v0.1.20260608 https://github.com/darlinghq/darling.git dt
cd dt; echo "tag clone secs $(( $(date +%s)-s )) $(git log -1 --format='%H %cd' --date=short)"
SDK=Developer/Platforms/MacOSX.platform/Developer/SDKs/MacOSX.sdk
mods=$( (find $SDK framework-include framework-private-include -type l -exec readlink {} \; 2>/dev/null) | grep -o 'src/external/[^/]*' | sort -u | grep -v -E 'WebKit|openjdk|python|ruby|perl' )
echo "MODS: $(echo $mods | wc -w)"; echo $mods
git submodule update --init --depth 1 --jobs 8 $mods 2>&1 | grep -v -E '^Cloning|^Submodule path' | tail -20
# nested submodules referenced by dangling links (corefoundation, IOKitUser, libxpc had nested ones)
for d in corefoundation IOKitUser libxpc; do [ -f src/external/$d/.gitmodules ] && (cd src/external/$d && git submodule update --init --depth 1 2>&1 | tail -1); done
echo "dangling links left: $(find -L $SDK framework-include -type l 2>/dev/null | wc -l)"
echo "SUBMODULES_DONE total secs $(( $(date +%s)-s ))"; du -sh ~/dt; df -h / | tail -1
