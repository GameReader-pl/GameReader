# Ubuntu 26.04 ships flatpak-builder 1.4.8. 24.04's 1.4.2 predates the 1.4.4
# fix that passes CMAKE_INSTALL_LIBDIR=lib to CMake modules; with the
# 26.08-based SDK its CMake modules then install into /app/lib64, outside the
# SDK's pkg-config path, and the shared modules fail to find each other.
FROM ubuntu:26.04

ENV DEBIAN_FRONTEND=noninteractive

# flatpak-builder runs these tools on the build host, not inside the SDK
# sandbox, and Ubuntu lists them only as Recommends of flatpak-builder, so
# --no-install-recommends drops them:
#   patch            applies `type: patch` sources (the shared modules)
#   elfutils         eu-strip / eu-elfcompress for stripping and the
#                    .Debug extension
#   binutils         objcopy/readelf used alongside elfutils
#   xz-utils, zstd, unzip  extract non-gzip `type: archive` sources
RUN apt-get update \
 && apt-get install -y --no-install-recommends \
      appstream \
      binutils \
      ca-certificates \
      desktop-file-utils \
      elfutils \
      flatpak \
      flatpak-builder \
      git \
      patch \
      python3 \
      rsync \
      tar \
      unzip \
      xz-utils \
      zstd \
 && rm -rf /var/lib/apt/lists/*

COPY build-flatpak.sh /usr/local/bin/gamereader-flatpak-build
RUN sed -i 's/\r$//' /usr/local/bin/gamereader-flatpak-build \
 && chmod 0755 /usr/local/bin/gamereader-flatpak-build

ENTRYPOINT ["/usr/local/bin/gamereader-flatpak-build"]
