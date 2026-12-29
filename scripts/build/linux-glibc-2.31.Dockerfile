# Debian 11 provides the glibc 2.31 sysroot. Use the archive mirror so this
# build remains reproducible after bullseye leaves the normal mirror, while
# apt.llvm.org provides architecture-matched LLVM 23 development packages.
ARG OLD_GLIBC_IMAGE=debian:bullseye-slim@sha256:f313b4bd62667092a59b3a664d7d3ab8b5e65f41675f48e81455a15dc5abe792
FROM ${OLD_GLIBC_IMAGE}

# The archived slim image has no CA bundle. Debian Release signatures are still
# checked while bootstrapping ca-certificates; only TLS peer validation is
# disabled for this first signed archive fetch.
COPY .github/actions/setup-llvm23/apt.llvm.org.gpg.key /tmp/apt.llvm.org.gpg.key
COPY scripts/build/install_llvm23_bullseye.sh /tmp/install-llvm23-bullseye.sh
RUN printf '%s\n' \
      'deb [check-valid-until=no] https://archive.debian.org/debian bullseye main' \
      'deb https://archive.debian.org/debian-security bullseye-security main' \
      'deb [check-valid-until=no] https://archive.debian.org/debian bullseye-backports main' \
      > /etc/apt/sources.list \
    && apt-get -o Acquire::https::Verify-Peer=false update \
    && DEBIAN_FRONTEND=noninteractive apt-get \
      -o Acquire::https::Verify-Peer=false \
      install -y --no-install-recommends ca-certificates \
    && apt-get update \
    && DEBIAN_FRONTEND=noninteractive apt-get install -y --no-install-recommends \
      build-essential curl gnupg libssl-dev libzstd-dev \
      perl pkg-config xz-utils zlib1g-dev \
    # bullseye's CMake 3.18 finds no ar/ranlib behind mbx's compiler shim
    # (CMAKE_AR-NOTFOUND: libz-ng-sys's static archive step); 3.25 does.
    && DEBIAN_FRONTEND=noninteractive apt-get install -y --no-install-recommends \
      -t bullseye-backports cmake \
    && /tmp/install-llvm23-bullseye.sh /tmp/apt.llvm.org.gpg.key \
      clang-23 libpolly-23-dev llvm-23-dev liblld-23 liblld-23-dev \
    && llvm-config-23 --version | awk -F. '$1 == 23 && $2+0 >= 1 { ok=1 } END { exit !ok }' \
    && rm -rf /var/lib/apt/lists/*

ENV LLVM_SYS_231_PREFIX=/usr/lib/llvm-23
ENV PATH="/usr/lib/llvm-23/bin:${PATH}"
