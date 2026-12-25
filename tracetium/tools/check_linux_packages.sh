#!/usr/bin/env bash
# The Linux packages bring or name every shared library the program is linked to. A program with a missing one does not start,
# and the build machine does not show it, because the libraries are installed there.
# - .deb: the package that owns each library is in Depends
# - .AppImage: each library, and what it needs itself, lies in the image
# Libraries of every Linux system (glibc, libgcc_s) are left out. Those loaded at run time (X11, GL) are not seen here.
#
# usage: check_linux_packages.sh <folder with one .deb and one .AppImage>   (on the machine that built them)
set -euo pipefail
[ $# = 1 ] || { sed -n 's/^# usage: /usage: /p' "$0"; exit 2; }
shopt -s nullglob
debs=("$1"/*.deb); images=("$1"/*.AppImage)
[ "${#debs[@]}" = 1 ] && [ "${#images[@]}" = 1 ] || { echo "need one .deb and one .AppImage in $1"; exit 2; }
deb=$(realpath "${debs[0]}"); image=$(realpath "${images[0]}")
work=$(mktemp -d); trap 'rm -rf "$work"' EXIT
bad=0

needed() {   # the libraries a file is linked to, without those of every system
  readelf -d "$1" | sed -n 's/.*(NEEDED).*\[\(.*\)\]$/\1/p' |
    { grep -vE '^(ld-linux[^/]*|libc|libm|libdl|libpthread|librt|libgcc_s)\.so\.[0-9]+$' || true; }
}

dpkg-deb -x "$deb" "$work/deb"
depends=$(dpkg-deb -f "$deb" Depends | tr ',|' '\n\n' | sed -E 's/\(.*//; s/[[:space:]]//g')
libs=$(needed "$work/deb/usr/bin/tracetium")
for lib in $libs; do
  # the name without the suffix of the 64-bit time change: libssl3t64 provides libssl3
  owner=$(dpkg -S "*/$lib" 2> /dev/null | sed -n '1s/:.*//p' | sed 's/t64$//' || true)
  if [ -n "$owner" ] && grep -qxF "$owner" <<< "$depends"; then echo "deb: $lib from $owner"
  else echo "deb: $lib is in no package of Depends (owner here: ${owner:-unknown})"; bad=1; fi
done

cp "$image" "$work/image"; chmod +x "$work/image"
(cd "$work" && ./image --appimage-extract > /dev/null)
root="$work/squashfs-root"
todo=("$root/usr/bin/tracetium"); seen=" "
while [ "${#todo[@]}" -gt 0 ]; do
  file=${todo[0]}; todo=("${todo[@]:1}")
  libs=$(needed "$file")
  for lib in $libs; do
    case "$seen" in *" $lib "*) continue ;; esac
    seen+="$lib "
    found=$(find "$root/usr/lib" "$root/usr/lib64" -name "$lib" 2> /dev/null | head -n 1 || true)
    if [ -n "$found" ]; then echo "AppImage: $lib is in the image"; todo+=("$(realpath "$found")")
    else echo "AppImage: $lib, needed by $(basename "$file"), is not in the image"; bad=1; fi
  done
done
[ "$bad" = 0 ] && echo "Linux packages: every linked library is covered"
exit "$bad"
