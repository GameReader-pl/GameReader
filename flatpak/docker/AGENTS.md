# flatpak/docker

Windows-host Docker wrapper for producing a shareable Flatpak test bundle.

- `build.ps1` is the only entry point. It requires Docker Desktop with Linux
  containers; the build container runs `--privileged` because `flatpak-builder`
  drives its sandbox through `bubblewrap`.
- The image is Ubuntu 26.04 for flatpak-builder 1.4.8. Releases before 1.4.4
  do not pass `CMAKE_INSTALL_LIBDIR=lib`, so with the 26.08-based SDK the
  shared modules' CMake builds install into `/app/lib64` and fail to find each
  other; `build-flatpak.sh` rejects such a builder. The Flatpak build workflow
  gets the same release from `ppa:flatpak/stable`.
- `Dockerfile` installs flatpak-builder's host tools explicitly (`patch`,
  `elfutils`, `binutils`, `xz-utils`, `zstd`, `unzip`). flatpak-builder runs
  them on the host, not in the SDK sandbox, and Ubuntu ships them only as
  Recommends, which `--no-install-recommends` drops. `build-flatpak.sh` checks
  for `patch`/`eu-strip`/`eu-elfcompress` before building. Never compensate for
  a missing host tool in the manifest (extra modules, `strip: false`,
  `no-debuginfo`) or by editing the vendored shared modules.
- `Dockerfile` intentionally does not install the GNOME runtime/SDK. They live
  in the `gamereader-flatpak-system` volume and are installed by
  `flatpak-builder --install-deps-from=flathub`.
- `build-flatpak.sh` stages the application with `git archive` plus copies of
  the `modules/{MNN,libopus,rapidfuzz-cpp}` worktrees (excluding `.git`).
  `GR_SOURCE_REF` is required: the tree object `build.ps1` writes from the
  local working tree through a throwaway index (committed plus uncommitted,
  non-ignored files; never HEAD alone). Never copy the Windows working tree directly:
  its CRLF desktop/metainfo files would be installed verbatim, and `target/`,
  `node_modules/` and `.svelte-kit/` must not enter the source copy.
- Volumes: `/var/lib/flatpak` (runtime/SDK/extensions), `/work` (staged source,
  build state, exported repo) and `/tmp/gamereader-flatpak-cargo-target` (the
  manifest's Cargo target bind mount). Only the bundle is written to the host,
  under `target/flatpak/`.
- Do not bake runtimes into the image, and do not commit generated `.flatpak`
  files. Changes to the application manifest are legitimate when they add a
  runtime dependency the app needs; keep Docker-only changes out of it.
- The first run needs network for Flathub and for the source archives listed in
  `flatpak/cargo-sources.json` and `flatpak/node-sources.json`. Later runs reuse the volumes.
- Generated `INSTALL.txt` includes host document-portal recovery for the
  pre-launch `bwrap` missing `doc/by-app` path error. Keep it aligned with
  `docs/linux.md`; recovery runs as the desktop user, never inside the bundle
  or build container. Do not add automatic service restarts to app startup.
