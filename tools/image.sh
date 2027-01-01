#!/usr/bin/env bash
# The image that is published, and the source that goes with it. .github/workflows/image.yml
# runs these steps for a tag; each can be tried here. Only the last sends anything.
#
#   tools/image.sh build VERSION           builds cq-images:ARCH for this computer
#   tools/image.sh check IMAGE VERSION     starts IMAGE and fails if it isn't fit to be published
#   tools/image.sh packages IMAGE          prints the source packages of all that is Debian's in it
#   tools/image.sh source VERSION FILE...  builds cq-images:source with the source of the packages
#                                          in these files, which "packages" has written
#   tools/image.sh publish REPOSITORY VERSION
#                                          sends cq-images:amd64, :arm64 and :source there, and
#                                          makes them REPOSITORY:VERSION, and :latest if it is the newest
set -euo pipefail
cd "$(dirname "$0")/.."
fail() { echo "image.sh: $*" >&2; exit 1; }
usage() { fail "say it as the top of this script does"; }
project=https://github.com/0xc0re/cqusdr

is_version() { [[ $1 =~ ^[0-9]+\.[0-9]+\.[0-9]+$ ]] || fail "$1 is no version such as 0.3.0"; }

build() {
    is_version "$1"
    local in_cargo arch
    in_cargo=$(sed -n '/^\[workspace\.package\]/,/^\[/s/^version = "\(.*\)"$/\1/p' Cargo.toml)
    [[ $in_cargo == "$1" ]] || fail "Cargo.toml has version ${in_cargo:-(none)}, not $1"
    arch=$(docker version --format '{{.Server.Arch}}')
    # Without what buildx would attach by itself, so that it is one plain image.
    docker build --provenance=false --build-arg DECODERS=few --build-arg READY_MADE=1 \
        --build-arg "CQ_BUILD=$(git rev-parse --short=9 HEAD)" \
        --label "org.opencontainers.image.title=cqusdr" \
        --label "org.opencontainers.image.version=$1" \
        --label "org.opencontainers.image.revision=$(git rev-parse HEAD)" \
        --label "org.opencontainers.image.source=$project" \
        --label "org.opencontainers.image.documentation=$project/blob/v$1/docs/install.md" \
        --label "org.opencontainers.image.description=A web radio for many listeners. The source of the programs of others in it is in the image with the tag $1-source." \
        --tag "cq-images:$arch" .
}

# Decoders of AMBE and AAC may be covered by patents, so no image with one is published. By the
# names of files and packages, and for those built into another program by their functions.
no_codecs() {
    docker run --rm --network none --user root --entrypoint sh "$1" -c '
        names="mbelib|mbe-neo|softmbe|codecserver|digiham|faad|fdk-aac|libaacs?[.-]|libavcodec|nrsc5|dablin|/dream$|satdump"
        find / -xdev \( -path /proc -o -path /sys \) -prune -o ! -type d -print | grep -iE "$names"
        dpkg-query -W -f "package \${Package}\n" | grep -iE "$names"
        LC_ALL=C grep -rlaE "mbe_(process|init|decode)[A-Z]|NeAACDec[A-Z]|aacDecoder_[A-Z]|aacDecodeFrame" \
            /bin /sbin /lib /usr /opt /home --exclude-dir=doc | sed "s/$/ (by a function in it)/"
        true' || fail "couldn't look into $1"
}

check() {
    local image=$1 version=$2 said found where name id at page health try
    is_version "$version"
    said=$(docker run --rm --network none "$image" --version)
    [[ $said == "cqusdr $version" || $said == "cqusdr $version ("* ]] || fail "it says it is \"$said\", not $version"
    echo "ok   $said"

    found=$(no_codecs "$image" | sort -u)
    [[ -z $found ]] || fail "these may not be published, for AMBE or AAC:
$found"
    echo "ok   no decoder of AMBE or AAC"

    docker run --rm --network none --entrypoint bash "$image" -c '
        for one in cqusdr jt9 wsprd rtl_433 rtl_tcp; do
            path=$(command -v "$one") || { echo "$one is missing"; exit 1; }
            ! ldd "$path" | grep "not found" || { echo "$one lacks these libraries"; exit 1; }
        done' || fail "a program isn't there or can't run"
    echo "ok   its programs"

    # A radio that is noise, so that all of it has to work. The container gets no more than in compose.yml.
    where=$(mktemp -d) name=cq-image-check-$$
    # shellcheck disable=SC2064
    trap "docker rm --force --volumes $name >/dev/null 2>&1; rm -rf '$where'" EXIT
    chmod 755 "$where"
    head -c 4000000 /dev/urandom >"$where/made-up-3750kHz-500k.cs16"
    chmod 644 "$where"/*
    docker run --detach --name "$name" --publish 127.0.0.1::8095 --volume "$where:/made-up:ro" --cap-drop ALL \
        --security-opt no-new-privileges:true --read-only --tmpfs /tmp --memory 3g --cpus 2 "$image" --history-gb 0.1 \
        --file /made-up/made-up-3750kHz-500k.cs16 >/dev/null
    at=http://$(docker port "$name" 8095/tcp | head -1)
    for try in {1..60}; do
        health=$(curl --silent --fail --max-time 5 "$at/healthz") && break
        [[ $try != 60 ]] || { docker logs --tail 20 "$name" >&2; fail "/healthz doesn't say that the radio works"; }
        sleep 1
    done
    [[ $health == *'"ok":true'* ]] || fail "/healthz says $health"
    echo "ok   /healthz"
    page=$(curl --silent --show-error --fail --compressed --max-time 10 "$at/") || fail "the page doesn't answer"
    [[ ${page,,} == *"<!doctype html"* && ${page,,} == *"</html>"* ]] || fail "what answers is not the page"
    echo "ok   the page"
    for id in {1..60}; do
        [[ $(docker inspect --format '{{.State.Health.Status}}' "$name") != healthy ]] || break
        [[ $id != 60 ]] || fail "Docker doesn't call it healthy"
        sleep 1
    done
    echo "ok   Docker calls it healthy"
}

# The version of the source, which differs from that of the package where Debian only built it anew. Some
# packages have parts of others built in whose license asks for their source, and name them as Built-Using.
packages() {
    docker run --rm --network none --entrypoint sh "$1" -c '
        dpkg-query -W -f "\${source:Package} \${source:Version}\n" || exit 1
        cat /usr/share/doc/cqusdr/taken-from || exit 1
        dpkg-query -W -f "\${Built-Using}\n" | tr "," "\n" | sed -nE "s/^ *([^ ]+) \(= ([^)]+)\).*/\1 \2/p"' |
        LC_ALL=C sort -u
}

# Whole source packages as Debian signs them, for everything and not only for what is under the
# GPL: nobody has to judge 100 licenses, and it stays right when Debian changes one.
source_image() {
    local version=$1 where base
    shift
    is_version "$version"
    where=$(mktemp -d)
    # shellcheck disable=SC2064
    trap "rm -rf '$where'" EXIT
    mkdir "$where/source"
    LC_ALL=C sort -u "$@" >"$where/source/PACKAGES"
    grep -q . "$where/source/PACKAGES" || fail "no packages are named"
    ! grep -vE '^[a-z0-9][a-z0-9+.-]+ [0-9A-Za-z.+:~-]+$' "$where/source/PACKAGES" || fail "these lines name no package and its version"
    base=$(grep -oE 'debian:trixie-slim@sha256:[0-9a-f]{64}' Dockerfile | sort -u)
    [[ $(wc -l <<<"$base") == 1 ]] || fail "Dockerfile names more than one Debian"
    # The base image can be older than what Debian has now, so its archive of that day is asked too.
    docker run --rm --interactive --memory 2g --volume "$where/source:/source" --workdir /source "$base" bash -s <<'INSIDE'
set -euo pipefail
list=/etc/apt/sources.list.d/debian.sources
awk 'BEGIN { RS = ""; ORS = "\n\n" }
    { now = $0; sub(/Types: deb/, "Types: deb-src", now); print now
      if (!match($0, /http:\/\/snapshot\.debian\.org[^\n]*/)) { print "no archive of a day is named" >"/dev/stderr"; exit 1 }
      day = substr($0, RSTART, RLENGTH); sub(/URIs: [^\n]*/, "URIs: " day "\nCheck-Valid-Until: no", now); print now }' $list >/tmp/all
mv /tmp/all $list
apt-get -qq -o Acquire::Retries=5 update
sed 's/ /=/' PACKAGES | xargs apt-get -qq -o Acquire::Retries=5 -o APT::Sandbox::User=root source --download-only --only-source
# apt-get only warns when it takes another version than the one it was asked for.
missing=0
while read -r name version; do
    file=${name}_${version#*:}.dsc
    grep -qxF "Version: $version" "$file" 2>/dev/null || { echo "no source of $name $version" >&2; missing=1; }
done <PACKAGES
[[ $missing == 0 ]]
# What each of them names, by its checksum.
for one in *.dsc; do awk '/^Checksums-Sha256:/ { on = 1; next } /^[^ ]/ { on = 0 } on { print $1 "  " $3 }' "$one"; done | sort -u >/tmp/sums
sha256sum --check --strict --quiet /tmp/sums
sha256sum -- * >/tmp/SHA256SUMS && mv /tmp/SHA256SUMS .
chmod -R a+rX .
INSIDE
    cat >"$where/source/README" <<END
The source of the programs and libraries of Debian that are in the image cqusdr $version,
for amd64 and arm64: whole source packages, as Debian signed them, in exactly the versions
that PACKAGES lists. "dpkg-source --extract NAME.dsc" unpacks one, and its folder debian
has how it is built and, in copyright, its license.

The source of cqusdr itself, and the Dockerfile the image is made with:
$project/tree/v$version
END
    printf 'FROM scratch\nCOPY source /\n' >"$where/Dockerfile"
    docker build --quiet --provenance=false --label "org.opencontainers.image.title=Source for cqusdr $version" \
        --label "org.opencontainers.image.version=$version" --label "org.opencontainers.image.source=$project" \
        --tag cq-images:source "$where" >/dev/null
    echo "ok   source of $(wc -l <"$where/source/PACKAGES") packages, $(du -sh "$where/source" | cut -f1)"
}

publish() {
    local to=${1,,} version=$2 arch newest digest tags there
    is_version "$version"
    for arch in amd64 arm64; do
        [[ $(docker image inspect --format '{{.Architecture}} {{index .Config.Labels "org.opencontainers.image.version"}}' "cq-images:$arch") == "$arch $version" ]] ||
            fail "cq-images:$arch is not $version for $arch"
    done
    [[ $(docker image inspect --format '{{index .Config.Labels "org.opencontainers.image.version"}}' cq-images:source) == "$version" ]] ||
        fail "cq-images:source is not that of $version"
    # Only a clear answer that it isn't there counts, or a hitch on the way would let it be replaced.
    ! there=$(docker buildx imagetools inspect "$to:$version" 2>&1) || fail "$to:$version is published already. A version is published once"
    grep -qiE 'not found|denied|unauthorized|forbidden' <<<"$there" || fail "can't find out whether $to:$version is published already: $there"
    # Of the tags of the repository, so that an older version made later doesn't become the latest.
    newest=$(git ls-remote --tags --refs "${CQ_TAGS_FROM:-origin}" 'v*' | sed -nE 's,.*refs/tags/v([0-9]+\.[0-9]+\.[0-9]+)$,\1,p' | sort -V | tail -1)
    [[ -n $newest ]] || fail "the repository has no tag of a version"
    tags=(--tag "$to:$version")
    [[ $newest != "$version" ]] || tags+=(--tag "$to:latest")
    # The source first: no image is there without it.
    for arch in source amd64 arm64; do
        docker tag "cq-images:$arch" "$to:$version-$arch"
        docker push --quiet "$to:$version-$arch"
    done
    docker buildx imagetools create "${tags[@]}" "$to:$version-amd64" "$to:$version-arm64"
    digest=$(docker buildx imagetools inspect "$to:$version" --format '{{.Manifest.Digest}}')
    [[ $digest =~ ^sha256:[0-9a-f]{64}$ ]] || fail "the registry doesn't say what it has now"
    echo "ok   $to:$version is $digest"
    [[ $newest == "$version" ]] || echo "     latest stays as it is: $newest is newer"
    [[ -z ${GITHUB_OUTPUT-} ]] || printf 'name=%s\ndigest=%s\n' "$to" "$digest" >>"$GITHUB_OUTPUT"
}

case "${1-} $#" in
    "build 2") build "$2" ;;
    "check 3") check "$2" "$3" ;;
    "packages 2") packages "$2" ;;
    "source "[3-9]) source_image "${@:2}" ;;
    "publish 3") publish "$2" "$3" ;;
    *) usage ;;
esac
