#!/bin/sh
# Builds the sample tree used by assets/demo.tape. Usage: demo-fixture.sh DIR
set -e
d="$1"; rm -rf "$d"; mkdir -p "$d"; cd "$d"
mkdir -p Documents/Reports/2026 "Media/Old Clips" "Media/Archive Footage" Projects/scour/target "Empty Folder" Downloads
r() { head -c "$2" /dev/urandom > "$1"; }
r Documents/Reports/2026/q3-forecast.pdf 4100000
r Documents/Reports/2026/q2-forecast.pdf 3800000
r Documents/notes.md 92000
r "Media/Old Clips/clip-2011.mkv" 8900000
cp "Media/Old Clips/clip-2011.mkv" "Media/Old Clips/clip-2011 (copy).mkv"
r "Media/Archive Footage/raw.mov" 22000000
r Projects/scour/target/scour 14000000
r Downloads/ubuntu-24.04.iso 31000000
cp Downloads/ubuntu-24.04.iso Downloads/ubuntu-24.04\(1\).iso
r backup-2024-11-03.tar.gz 1200000
touch -d 2011-05-01 "Media/Old Clips/"*
touch -d 2024-11-03 backup-2024-11-03.tar.gz
