# Build from the repository root: docker build -f docker/Dockerfile -t sqfvm .
FROM ubuntu:24.04 AS build
RUN apt-get update \
    && apt-get install -y --no-install-recommends ca-certificates cmake clang g++ git make
COPY . /src
# Clang builds this code far faster than GCC
RUN CC=clang CXX=clang++ cmake -S /src -B /build -DCMAKE_BUILD_TYPE=Release \
    && cmake --build /build --target sqfvm --parallel "$(nproc)"

FROM ubuntu:24.04
LABEL org.opencontainers.image.source=https://github.com/risksoftwa-re/SQFvm
LABEL org.opencontainers.image.licenses=LGPL-3.0-only
COPY --from=build /build/sqfvm /usr/bin/sqfvm
COPY LICENSE FORK.md /usr/share/doc/sqfvm/
USER nobody
ENTRYPOINT ["/usr/bin/sqfvm", "--automated", "--suppress-welcome", "--no-execute-print"]
