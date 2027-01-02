#!/usr/bin/env bash
# Stages and archives a release for the current platform.
#
#   package_release.sh [--dev]
#
# Builds `rcd` (the player: every machine, no debugging code), `rcdd` (the same with the `debug` feature) and the
# libretro core, and lays them out as
#
#   retroclawd-<version>-<target>/
#     rcd[.exe]  rcdd[.exe]
#     retroclawd_libretro.{dll,so,dylib}  retroclawd_libretro.info
#     LICENSE  CREDITS.md  README.md  retroclawd.example.toml
#     VERSION.txt     what `rcd --list-adapters` reports (the machines inside)
#     SHA256SUMS
#
# then archives it as dist/retroclawd-<version>-<target>.{zip (Windows), tar.gz}. No machine libraries: the machines
# are part of the executables. No ROMs or firmware. The single-kind programs (`tools/build_all.sh --variant`) are
# subsets of `rcd` and are not shipped.
set -euo pipefail
cd "$(dirname "$0")/../.."

PROFILE=release
FLAGS=()
while [[ $# -gt 0 ]]; do
  case "$1" in
    --dev) PROFILE=debug; FLAGS=(--dev); shift ;;
    *) echo "usage: $0 [--dev]" >&2; exit 2 ;;
  esac
done

TARGET="$(rustc -vV | sed -n 's/^host: //p')"
VERSION="$(sed -n 's/^version = "\(.*\)"/\1/p' apps/retroclawd/Cargo.toml | head -1)"
case "$TARGET" in
  # the C runtime is linked in: a clean Windows has no VCRUNTIME140.dll
  *windows*) EXE=.exe; ARCHIVE=zip; export RUSTFLAGS="${RUSTFLAGS:-} -C target-feature=+crt-static" ;;
  *)         EXE=;     ARCHIVE=tar ;;
esac

BINS=(rcd rcdd)
tools/build_all.sh ${FLAGS[@]+"${FLAGS[@]}"}

NAME="retroclawd-${VERSION}-${TARGET}"
STAGE="dist/${NAME}"
rm -rf "$STAGE"
mkdir -p "$STAGE"
for b in "${BINS[@]}"; do cp "target/${PROFILE}/${b}${EXE}" "$STAGE/"; done

case "$TARGET" in *windows*) DLL=dll ;; *apple*) DLL=dylib ;; *) DLL=so ;; esac
cp "target/${PROFILE}/retroclawd_libretro.${DLL}" "target/${PROFILE}/retroclawd_libretro.info" "$STAGE/"
cp "target/${PROFILE}/retroclawd - Arcade Games.rdb" "$STAGE/"
cp LICENSE CREDITS.md README.md retroclawd.example.toml "$STAGE/"

# The staged executables must work on their own.
( cd "$STAGE" && "./rcd${EXE}" --list-adapters ) > "$STAGE/VERSION.txt"
grep -q '^Host' "$STAGE/VERSION.txt"
for b in "${BINS[@]}"; do ( cd "$STAGE" && "./${b}${EXE}" --list-adapters >/dev/null ); done

( cd "$STAGE" && find . -type f ! -name SHA256SUMS | sort | xargs sha256sum > SHA256SUMS )

mkdir -p dist
if [[ $ARCHIVE == zip ]]; then
  OUT="dist/${NAME}.zip"
  rm -f "$OUT"
  if command -v zip >/dev/null 2>&1; then
    ( cd dist && zip -qr "${NAME}.zip" "${NAME}" )
  else
    powershell -NoProfile -Command "Compress-Archive -Path 'dist/${NAME}' -DestinationPath '${OUT}'"
  fi
else
  OUT="dist/${NAME}.tar.gz"
  tar -C dist -czf "$OUT" "${NAME}"
fi
echo "wrote $OUT"
