#!/bin/bash
set -euo pipefail

SRC_DIR=/src
REPO_DIR=/work/repo
BUILD_DIR=/work/build
STATE_DIR=/work/state
EXPORT_DIR=/work/repo-out
CARGO_TARGET_DIR=/tmp/gamereader-flatpak-cargo-target
OUT_DIR=/out

# flatpak-builder spawns these on the host rather than in the SDK sandbox.
# Fail before the multi-hour build instead of at the first patch/strip step.
for tool in patch eu-strip eu-elfcompress; do
  if ! command -v "$tool" >/dev/null; then
    echo "error: '$tool' is missing from the builder image (see flatpak/docker/Dockerfile)" >&2
    exit 1
  fi
done

# 1.4.4 is the first release that sets CMAKE_INSTALL_LIBDIR=lib itself; older
# builders let CMake modules install into /app/lib64 with the current SDK.
builder_version=$(flatpak-builder --version | awk '{ sub(/^flatpak-builder-/, "", $NF); print $NF }')
if [[ "$(printf '%s\n' 1.4.4 "$builder_version" | sort -V | head -n1)" != 1.4.4 ]]; then
  echo "error: flatpak-builder $builder_version is too old; 1.4.4 or newer is required" >&2
  exit 1
fi

echo '==> Ensuring the Flathub system remote'
flatpak remote-add --system --if-not-exists flathub \
  https://flathub.org/repo/flathub.flatpakrepo

if [[ -z "${GR_CARGO_JOBS:-}" ]]; then
  mem_kb=$(awk '/^MemTotal:/ { print $2 }' /proc/meminfo)
  cpus=$(nproc)
  if ((mem_kb >= 24 * 1024 * 1024)); then
    jobs=4
  elif ((mem_kb >= 16 * 1024 * 1024)); then
    jobs=3
  elif ((mem_kb >= 10 * 1024 * 1024)); then
    jobs=2
  else
    jobs=1
  fi
  if ((jobs > cpus)); then
    jobs=$cpus
  fi
  export GR_CARGO_JOBS=$jobs
fi

version=$(python3 -c 'import json; print(json.load(open("/src/package.json"))["version"])')
commit=$(git -c safe.directory='*' -C "$SRC_DIR" rev-parse --short HEAD)
# build.ps1 snapshots the local working tree (committed and uncommitted files)
# into a git tree object; the bundle is never built from HEAD alone.
source_ref=${GR_SOURCE_REF:?GR_SOURCE_REF must name the working-tree object from build.ps1}
source_label="working tree on top of commit ${commit} (tree ${source_ref:0:12})"

echo "==> Staging GameReader ${version} (${source_label})"
rm -rf "$REPO_DIR"
mkdir -p "$REPO_DIR"
git -c safe.directory='*' -C "$SRC_DIR" archive --format=tar "$source_ref" | tar -x -C "$REPO_DIR"
for sub in MNN libopus rapidfuzz-cpp; do
  mkdir -p "$REPO_DIR/modules/$sub"
  rsync -a --exclude='.git' "$SRC_DIR/modules/$sub/" "$REPO_DIR/modules/$sub/"
done
# Not needed for packaging; keeps the source copy small.
rm -rf "$REPO_DIR/tweaks" "$REPO_DIR/playground"

cd "$REPO_DIR"

echo '==> Checking the offline Flatpak source lists'
python3 bin/check-flatpak-sources.py
python3 bin/check-flatpak-cache.py

echo '==> Validating desktop and AppStream metadata'
desktop-file-validate flatpak/pl.gamereader.GameReader.desktop
appstreamcli validate --explain flatpak/pl.gamereader.GameReader.metainfo.xml

mkdir -p "$CARGO_TARGET_DIR"
rm -rf "$EXPORT_DIR"

echo "==> Building the Flatpak (LTO=${GR_CARGO_LTO:-thin}, Cargo jobs=${GR_CARGO_JOBS})"
# --install-deps-from installs the manifest's runtime, SDK and SDK extensions
# into the system installation (the persistent /var/lib/flatpak volume).
flatpak-builder --system --force-clean --disable-rofiles-fuse \
  --install-deps-from=flathub \
  --state-dir="$STATE_DIR" \
  --repo="$EXPORT_DIR" \
  "$BUILD_DIR" \
  flatpak/pl.gamereader.GameReader.yml

bundle="GameReader-${version}-x86_64.flatpak"
rm -f "$OUT_DIR/$bundle" "$OUT_DIR/$bundle.sha256" "$OUT_DIR/INSTALL.txt"

echo '==> Exporting the bundle'
flatpak build-bundle --arch=x86_64 \
  --runtime-repo=https://flathub.org/repo/flathub.flatpakrepo \
  "$EXPORT_DIR" "$OUT_DIR/$bundle" pl.gamereader.GameReader

echo '==> Verifying that the bundle is installable'
flatpak install --system -y --noninteractive --no-deps --reinstall "$OUT_DIR/$bundle" >/dev/null
flatpak info --system pl.gamereader.GameReader >/dev/null
flatpak uninstall --system -y pl.gamereader.GameReader >/dev/null

(cd "$OUT_DIR" && sha256sum "$bundle" > "$bundle.sha256")

cat > "$OUT_DIR/INSTALL.txt" <<EOF
GameReader ${version} - Linux test bundle (x86_64)
Built from ${source_label} with GR_CARGO_LTO=${GR_CARGO_LTO:-thin}.

This is an unsigned test build for one tester. It is OCR-only: game hooks,
capture cards, audio ducking and the external overlay are not available on Linux.

Install (per-user):
  flatpak remote-add --if-not-exists --user flathub https://flathub.org/repo/flathub.flatpakrepo
  flatpak install --user -y flathub org.gnome.Platform//51
  flatpak install --user -y ./${bundle}
  flatpak run pl.gamereader.GameReader

Pick a monitor/window in the system ScreenCast picker and start an OCR session.
A working xdg-desktop-portal with ScreenCast support (GNOME/KDE) is required.

If launch fails with "bwrap: Can't find source path /run/user/.../doc/by-app/...":
  GameReader has not started: the host document-portal mount is unavailable.
  Close apps using portal file pickers/screen sharing, then run these in your
  graphical login session as your normal user (without sudo):
    systemctl --user restart xdg-document-portal.service
    systemctl --user restart xdg-desktop-portal.service
    flatpak run pl.gamereader.GameReader
  If user services are unavailable, log out of the desktop and log back in.
  Do not create the missing directory manually or use a separate dbus-run-session.
  If it persists, collect:
    systemctl --user status xdg-document-portal.service xdg-desktop-portal.service
    journalctl --user -b -u xdg-document-portal.service -u xdg-desktop-portal.service --no-pager
  Rebuilding the bundle does not repair a missing host portal mount.

Uninstall:
  flatpak uninstall --user -y pl.gamereader.GameReader

SHA-256: $(cut -d' ' -f1 "$OUT_DIR/$bundle.sha256")
EOF

echo "==> Bundle ready: $OUT_DIR/$bundle"
ls -lh "$OUT_DIR/$bundle" "$OUT_DIR/$bundle.sha256" "$OUT_DIR/INSTALL.txt"
