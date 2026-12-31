#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-3.0-or-later
# Builds FFmpeg, the program that makes Orrastra's videos, for Linux and Windows: ffmpeg.sh FOLDER
# It lies beside Orrastra as a program of its own, with nothing in it but what crates/output/src/video.rs asks for: no other
# codecs, no network, and no library that a PC would have to bring. FOLDER gets linux/ and windows/, each with the program, its
# licences and where its source is. Needs make, pkg-config, nasm and gcc-mingw-w64-x86-64, and about three minutes.
# On Linux, for the tests: export ORRASTRA_FFMPEG=FOLDER/linux/ffmpeg
set -euo pipefail
ffmpeg=https://github.com/FFmpeg/FFmpeg/archive/refs/tags/n9.1.tar.gz
ffmpeg_sum=0ac7c9b9806b58eda00a528dcba316a2f33d291d949438900efa811d04b051bd
# The code of VideoLAN's own server (https://code.videolan.org/videolan/x264), which has no numbered releases
x264=https://github.com/mirror/x264/archive/31e19f92f00c7003fa115047ce50978bc98c3a0d.tar.gz
x264_sum=d053c9d86988d6bc78237ca5205865c5ddf99c98ef4cd9927eec8f6d388f6dd9

mkdir -p "$1"
out=$(realpath "$1")
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT

source_of() { # name, address, sum
    curl -sSfL --retry 3 -o "$work/$1.tar.gz" "$2"
    echo "$3  $work/$1.tar.gz" | sha256sum -c
    mkdir "$work/$1"
    tar -xzf "$work/$1.tar.gz" -C "$work/$1" --strip-components 1
}
source_of ffmpeg $ffmpeg $ffmpeg_sum
source_of x264 $x264 $x264_sum

build() (
    here=$work/$1; to=$out/$1; exe=ffmpeg
    x264_for=(); ffmpeg_for=()
    if [ "$1" = windows ]; then
        exe=ffmpeg.exe
        x264_for=(--host=x86_64-w64-mingw32 --cross-prefix=x86_64-w64-mingw32-)
        ffmpeg_for=(--arch=x86_64 --target-os=mingw32 --cross-prefix=x86_64-w64-mingw32- --enable-cross-compile --extra-ldflags=-static)
    fi
    mkdir -p "$here/x264" "$here/ffmpeg" "$to"
    cd "$here/x264"
    "$work/x264/configure" --prefix="$here/libraries" --enable-static --enable-pic --disable-cli --disable-opencl --bit-depth=8 "${x264_for[@]}"
    make -j"$(nproc)" install
    cd "$here/ffmpeg"
    PKG_CONFIG_LIBDIR=$here/libraries/lib/pkgconfig "$work/ffmpeg/configure" --prefix=/orrastra \
        --pkg-config=pkg-config --pkg-config-flags=--static --enable-gpl --enable-version3 --enable-libx264 \
        --disable-everything --disable-autodetect --disable-network --disable-doc --disable-debug --disable-ffplay --disable-ffprobe \
        --disable-avdevice --enable-protocol=file,pipe \
        --enable-demuxer=rawvideo,wav,w64,aiff,flac,mp3,ogg,mov,matroska,aac \
        --enable-muxer=mov,mp4,matroska,rawvideo,pcm_s16le \
        --enable-parser=h264,aac,flac,mpegaudio,vorbis,opus,dnxhd,prores,ffv1 \
        --enable-bsf=aac_adtstoasc,h264_mp4toannexb \
        --enable-encoder=libx264,prores_ks,dnxhd,ffv1,aac,pcm_s24le,pcm_s16le,rawvideo \
        --enable-decoder='rawvideo,h264,prores,dnxhd,ffv1,aac,mp3float,flac,vorbis,opus,alac,pcm_*' \
        --enable-filter=scale,format,setsar,setparams,null,anull,aformat,aresample,atrim,asetpts,adelay,apad,trim,setpts,select \
        "${ffmpeg_for[@]}"
    make -j"$(nproc)" $exe
    cp $exe "$to/"
    cp "$work/ffmpeg/COPYING.GPLv3" "$work/ffmpeg/COPYING.GPLv2" "$work/ffmpeg/COPYING.LGPLv2.1" "$work/ffmpeg/LICENSE.md" "$to/"
    if [ "$1" = windows ]; then cp /usr/share/doc/mingw-w64-common/copyright "$to/MINGW-W64.txt"; fi # its C library is inside
    cat > "$to/README.txt" <<END
FFmpeg 9.1 with x264. Orrastra starts it to make videos.
It is free software under the GNU General Public License, version 3 or later: COPYING.GPLv3.

Its source, unchanged:
  $ffmpeg
  sha256 $ffmpeg_sum
  $x264
  sha256 $x264_sum
How it was built: ci/ffmpeg.sh in https://github.com/ArcNyteCreations/orrastra
END
)
# side by side, and the log of one that fails is shown whole
build linux > "$work/linux.log" 2>&1 & linux=$!
build windows > "$work/windows.log" 2>&1 & windows=$!
wait $linux || { cat "$work/linux.log"; exit 1; }
wait $windows || { cat "$work/windows.log"; exit 1; }
"$out/linux/ffmpeg" -hide_banner -version
ls -l "$out"/*
